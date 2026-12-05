use super::{
    config::{Profile, ScopeMode},
    err,
};
use crate::materials::library;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::{BTreeMap, HashMap, HashSet};
use tauri::{AppHandle, Emitter};

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS auto_reply_profile (
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 0, dry_run INTEGER NOT NULL DEFAULT 1,
            platforms TEXT NOT NULL, scope_json TEXT NOT NULL, config_json TEXT NOT NULL,
            create_time INTEGER NOT NULL, update_time INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE IF NOT EXISTS auto_reply_settings (id INTEGER PRIMARY KEY CHECK(id=1), paused INTEGER NOT NULL DEFAULT 0);
         INSERT OR IGNORE INTO auto_reply_settings(id) VALUES(1);
         CREATE TABLE IF NOT EXISTS auto_reply_conversation (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            profile_id INTEGER REFERENCES auto_reply_profile(id) ON DELETE SET NULL,
            platform TEXT NOT NULL, account_username TEXT NOT NULL, serial TEXT NOT NULL, package TEXT NOT NULL,
            channel TEXT NOT NULL, thread_key TEXT NOT NULL, peer_username TEXT NOT NULL DEFAULT '',
            peer_name TEXT NOT NULL DEFAULT '', context_title TEXT NOT NULL DEFAULT '', target_json TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'auto', handoff_reason TEXT NOT NULL DEFAULT '',
            auto_rounds INTEGER NOT NULL DEFAULT 0, note TEXT NOT NULL DEFAULT '', last_incoming_time INTEGER,
            create_time INTEGER NOT NULL, update_time INTEGER NOT NULL,
            UNIQUE(platform, account_username, channel, thread_key)
         );
         CREATE INDEX IF NOT EXISTS auto_reply_conversation_status ON auto_reply_conversation(status, update_time);
         CREATE INDEX IF NOT EXISTS auto_reply_conversation_profile ON auto_reply_conversation(profile_id);
         CREATE TABLE IF NOT EXISTS auto_reply_message (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            conversation_id INTEGER NOT NULL REFERENCES auto_reply_conversation(id) ON DELETE CASCADE,
            direction TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', template TEXT NOT NULL DEFAULT '',
            source TEXT NOT NULL DEFAULT '', state TEXT NOT NULL DEFAULT 'sent', fingerprint TEXT,
            task_id INTEGER, task_session TEXT, permit TEXT, target_json TEXT,
            error TEXT NOT NULL DEFAULT '', create_time INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS auto_reply_message_conversation ON auto_reply_message(conversation_id, id);
         CREATE UNIQUE INDEX IF NOT EXISTS auto_reply_message_fingerprint ON auto_reply_message(conversation_id,fingerprint) WHERE fingerprint IS NOT NULL;
         CREATE INDEX IF NOT EXISTS auto_reply_message_outbox ON auto_reply_message(conversation_id,state) WHERE direction='out';
         CREATE TABLE IF NOT EXISTS auto_reply_seen (
            platform TEXT NOT NULL, account_username TEXT NOT NULL, channel TEXT NOT NULL, thread_key TEXT NOT NULL, fingerprint TEXT NOT NULL,
            PRIMARY KEY(platform,account_username,channel,thread_key,fingerprint)
         );
         CREATE TABLE IF NOT EXISTS auto_reply_run (
            id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER, profile_id INTEGER REFERENCES auto_reply_profile(id) ON DELETE CASCADE,
            serial TEXT NOT NULL, platform TEXT NOT NULL, account_username TEXT NOT NULL DEFAULT '',
            dm_new INTEGER NOT NULL DEFAULT 0, dm_replied INTEGER NOT NULL DEFAULT 0, dm_handoff INTEGER NOT NULL DEFAULT 0,
            cm_new INTEGER NOT NULL DEFAULT 0, cm_replied INTEGER NOT NULL DEFAULT 0, cm_handoff INTEGER NOT NULL DEFAULT 0,
            result TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, finished_at INTEGER
         );
         CREATE INDEX IF NOT EXISTS auto_reply_run_profile ON auto_reply_run(profile_id,started_at);
         CREATE TABLE IF NOT EXISTS auto_reply_account_state (
            platform TEXT NOT NULL, account_username TEXT NOT NULL, comment_baseline_at INTEGER,
            PRIMARY KEY(platform,account_username)
         );
         CREATE TABLE IF NOT EXISTS auto_reply_device_state (
            profile INTEGER NOT NULL REFERENCES auto_reply_profile(id) ON DELETE CASCADE,
            platform TEXT NOT NULL, serial TEXT NOT NULL, consecutive_failures INTEGER NOT NULL DEFAULT 0,
            paused INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(profile,platform,serial)
         );
         CREATE TABLE IF NOT EXISTS auto_reply_schedule (
            profile INTEGER NOT NULL REFERENCES auto_reply_profile(id) ON DELETE CASCADE,
            platform TEXT NOT NULL, serial TEXT NOT NULL, scheduled_at INTEGER NOT NULL,
            PRIMARY KEY(profile, platform, serial)
         );"
    ).map_err(err)
}

pub(crate) fn paused(db: &Connection) -> Result<bool, String> {
    db.query_row(
        "SELECT paused FROM auto_reply_settings WHERE id=1",
        [],
        |row| row.get(0),
    )
    .map_err(err)
}

fn decode_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Profile> {
    fn json_field<T: serde::de::DeserializeOwned>(
        row: &rusqlite::Row<'_>,
        col: usize,
    ) -> rusqlite::Result<T> {
        let raw: String = row.get(col)?;
        serde_json::from_str(&raw).map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(
                col,
                rusqlite::types::Type::Text,
                Box::new(err),
            )
        })
    }
    Ok(Profile {
        id: Some(row.get(0)?),
        name: row.get(1)?,
        enabled: row.get(2)?,
        dry_run: row.get(3)?,
        platforms: json_field(row, 4)?,
        scope: json_field(row, 5)?,
        config: json_field(row, 6)?,
    })
}

const PROFILE_COLUMNS: &str = "id,name,enabled,dry_run,platforms,scope_json,config_json";

pub(crate) fn list(db: &Connection) -> Result<Vec<Profile>, String> {
    let mut stmt = db
        .prepare(&format!(
            "SELECT {PROFILE_COLUMNS} FROM auto_reply_profile ORDER BY id"
        ))
        .map_err(err)?;
    let rows = stmt.query_map([], decode_row).map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

pub(crate) fn get(db: &Connection, id: i64) -> Result<Profile, String> {
    db.query_row(
        &format!("SELECT {PROFILE_COLUMNS} FROM auto_reply_profile WHERE id=?"),
        [id],
        decode_row,
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "Auto-response profile deleted".into())
}

pub(crate) fn serials(
    profile: &Profile,
    groups: &BTreeMap<String, i64>,
    aliases: &HashMap<String, String>,
) -> Vec<String> {
    let physical = |s: &String| aliases.get(s).unwrap_or(s).clone();
    let mut result: Vec<_> = match profile.scope.mode {
        ScopeMode::Groups => groups
            .iter()
            .filter(|(_, id)| profile.scope.group_ids.contains(id))
            .map(|(s, _)| physical(s))
            .collect(),
        ScopeMode::Devices => profile.scope.serials.iter().map(physical).collect(),
    };
    result.sort_unstable();
    result.dedup();
    result
}

pub(crate) fn conflicts(
    db: &Connection,
    profile: &Profile,
    aliases: &HashMap<String, String>,
) -> Result<Vec<String>, String> {
    let groups = crate::warmup::plans::primary_groups(db)?;
    let requested: HashSet<_> = serials(profile, &groups, aliases).into_iter().collect();
    Ok(list(db)?
        .into_iter()
        .filter(|other| {
            other.id != profile.id
                && other.enabled
                && other
                    .platforms
                    .iter()
                    .any(|p| profile.platforms.contains(p))
                && (serials(other, &groups, aliases)
                    .iter()
                    .any(|s| requested.contains(s))
                    || (profile.scope.mode == ScopeMode::Groups
                        && other.scope.mode == ScopeMode::Groups
                        && profile
                            .scope
                            .group_ids
                            .iter()
                            .any(|id| other.scope.group_ids.contains(id))))
        })
        .map(|other| other.name)
        .collect())
}

fn save(
    db: &mut Connection,
    mut profile: Profile,
    aliases: &HashMap<String, String>,
) -> Result<Profile, String> {
    profile.validate()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if profile.enabled {
        let collisions = conflicts(&tx, &profile, aliases)?;
        if !collisions.is_empty() {
            return Err(format!(
                "Devices are already serviced by profiles: {}",
                collisions.join(", ")
            ));
        }
    }
    let platforms = serde_json::to_string(&profile.platforms).map_err(err)?;
    let scope = serde_json::to_string(&profile.scope).map_err(err)?;
    let config = serde_json::to_string(&profile.config).map_err(err)?;
    if let Some(id) = profile.id {
        let previous = get(&tx, id)?;
        super::config::Config::decode(previous.config)?;
        profile.dry_run = previous.dry_run;
        tx.execute("UPDATE auto_reply_profile SET name=?,enabled=?,platforms=?,scope_json=?,config_json=?,update_time=unixepoch(),revision=revision+1 WHERE id=?",
            params![profile.name,profile.enabled,platforms,scope,config,id]).map_err(err)?;
    } else {
        profile.dry_run = true;
        tx.execute("INSERT INTO auto_reply_profile(name,enabled,dry_run,platforms,scope_json,config_json,create_time,update_time) VALUES(?,?,?,?,?,?,unixepoch(),unixepoch())",
            params![profile.name,profile.enabled,profile.dry_run,platforms,scope,config]).map_err(err)?;
        profile.id = Some(tx.last_insert_rowid());
    }
    tx.commit().map_err(err)?;
    Ok(profile)
}

pub(crate) fn changed(app: &AppHandle) {
    let _ = app.emit("auto_reply_changed", ());
}

#[tauri::command]
pub(crate) async fn ar_list_profiles(app: AppHandle) -> Result<Vec<Profile>, String> {
    library(app, |lib| {
        initialize(&lib.db)?;
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub(crate) async fn ar_conflicts(app: AppHandle, profile: Profile) -> Result<Vec<String>, String> {
    let aliases = crate::warmup::assignment::device_aliases(&app).await;
    library(app, move |lib| {
        initialize(&lib.db)?;
        conflicts(&lib.db, &profile, &aliases)
    })
    .await
}

#[tauri::command]
pub(crate) async fn ar_save_profile(app: AppHandle, profile: Profile) -> Result<Profile, String> {
    let aliases = crate::warmup::assignment::device_aliases(&app).await;
    let result = library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        save(&mut lib.db, profile, &aliases)
    })
    .await?;
    changed(&app);
    Ok(result)
}

#[tauri::command]
pub(crate) async fn ar_update_profile(
    app: AppHandle,
    id: i64,
    enabled: Option<bool>,
    dry_run: Option<bool>,
) -> Result<(), String> {
    let aliases = crate::warmup::assignment::device_aliases(&app).await;
    library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        let tx = lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        let mut profile = get(&tx, id)?;
        if let Some(enabled) = enabled {
            profile.enabled = enabled;
            if enabled {
                profile.validate()?;
                let collisions = conflicts(&tx, &profile, &aliases)?;
                if !collisions.is_empty() { return Err(format!("There is an intersection of profiles: {}", collisions.join(", "))); }
            }
        }
        if let Some(dry_run) = dry_run { profile.validate()?; profile.dry_run = dry_run; }
        tx.execute("UPDATE auto_reply_profile SET enabled=?,dry_run=?,update_time=unixepoch(),revision=revision+1 WHERE id=?",
            params![profile.enabled,profile.dry_run,id]).map_err(err)?;
        tx.commit().map_err(err)
    }).await?;
    changed(&app);
    Ok(())
}

#[tauri::command]
pub(crate) async fn ar_delete_profile(
    app: AppHandle,
    id: i64,
    with_conversations: bool,
) -> Result<(), String> {
    library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        let tx = lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        if with_conversations {
            tx.execute("DELETE FROM auto_reply_conversation WHERE profile_id=? AND NOT EXISTS (SELECT 1 FROM auto_reply_message WHERE conversation_id=auto_reply_conversation.id AND state IN ('sending','uncertain'))", [id]).map_err(err)?;
        }
        tx.execute("DELETE FROM auto_reply_profile WHERE id=?", [id]).map_err(err)?;
        tx.commit().map_err(err)
    }).await?;
    changed(&app);
    Ok(())
}

#[tauri::command]
pub(crate) async fn ar_set_paused(app: AppHandle, paused: bool) -> Result<(), String> {
    library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        lib.db
            .execute(
                "UPDATE auto_reply_settings SET paused=? WHERE id=1",
                [paused],
            )
            .map_err(err)?;
        Ok(())
    })
    .await?;
    changed(&app);
    Ok(())
}
