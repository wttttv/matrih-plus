use super::{
    config::{BusyPolicy, Config, Profile},
    desk, err, profiles,
};
use crate::{materials::library, warmup::Platform};
use chrono::{Datelike, Local, Timelike};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tauri::{AppHandle, Manager};

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub username: Option<String>,
    pub package: String,
}

#[derive(Clone, Deserialize)]
pub struct Round {
    pub platform: Platform,
    pub physical: String,
    pub profile_id: Option<i64>,
    pub profile_revision: Option<i64>,
    pub accounts: Vec<Account>,
    pub manual_conversation: Option<i64>,
}

fn work_time(config: &Config, now: chrono::DateTime<Local>) -> bool {
    let pacing = &config.pacing;
    if !pacing
        .weekdays
        .contains(&(now.weekday().number_from_monday() as u8))
    {
        return false;
    }
    let Some(work) = &pacing.work_hours else {
        return true;
    };
    let at = format!("{:02}:{:02}", now.hour(), now.minute());
    if work.start < work.end {
        at >= work.start && at < work.end
    } else {
        at >= work.start || at < work.end
    }
}

fn targets(
    db: &Connection,
    profile: &Profile,
    platform: Platform,
    serial: &str,
) -> Result<Vec<Account>, String> {
    if !profile.scope.all_accounts {
        return Ok(vec![Account {
            username: None,
            package: platform.package().into(),
        }]);
    }
    let mut query = db.prepare("SELECT username,email,packagename FROM account WHERE device=? AND platform=? AND status=0 ORDER BY id DESC").map_err(err)?;
    let rows = query
        .query_map(params![serial, platform.name()], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(err)?;
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for row in rows {
        let (username, email, package) = row.map_err(err)?;
        let Some(username) = username
            .as_deref()
            .filter(|name| name.trim() != email.trim())
            .and_then(desk::normalize_handle)
        else {
            continue;
        };
        let package = package
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(platform.package())
            .to_owned();
        if seen.insert((username.clone(), package.clone())) {
            targets.push(Account {
                username: Some(username),
                package,
            });
        }
    }
    if targets.is_empty() {
        targets.push(Account {
            username: None,
            package: platform.package().into(),
        });
    }
    Ok(targets)
}

pub(crate) fn insert(
    db: &Connection,
    serial: &str,
    config: Value,
    due: i64,
) -> Result<i64, String> {
    db.execute(
        "INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,?)",
        params![serial, config.to_string(), due, "Auto-reply round queued"],
    )
    .map_err(err)?;
    Ok(db.last_insert_rowid())
}

fn round_exists(
    db: &Connection,
    serial: &str,
    platform: Platform,
    profile: i64,
) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks WHERE serial=?1 AND state IN ('pending','running','cancelling') AND json_valid(config)
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='auto_reply' AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.platform')=?2 AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.profile_id')=?3
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.manual_conversation') IS NULL)",params![serial,platform.name(),profile],|r|r.get(0)).map_err(err)
}

fn busy(db: &Connection, serial: &str, aliases: &HashMap<String, String>) -> Result<bool, String> {
    let alias_names: Vec<_> = aliases
        .iter()
        .filter(|(_, physical)| *physical == serial)
        .map(|(s, _)| s)
        .collect();
    let names = serde_json::to_string(&alias_names).map_err(err)?;
    db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t WHERE (t.state IN ('running','cancelling')
        OR (t.state='pending' AND CASE WHEN typeof(t.due)='text' THEN t.due<=datetime('now','localtime') ELSE t.due<=unixepoch() END))
        AND (t.serial=?1 OR t.serial IN (SELECT value FROM json_each(?2)) OR t.id IN (SELECT task FROM profile_task_devices WHERE physical=?1)))
        OR EXISTS(SELECT 1 FROM profile_leases WHERE serial=?1 OR serial IN (SELECT value FROM json_each(?2)))",
        params![serial,names],|r|r.get(0)).map_err(err)
}

fn automatic(
    db: &Connection,
    online: &HashSet<String>,
    aliases: &HashMap<String, String>,
    force: Option<i64>,
    now: chrono::DateTime<Local>,
) -> Result<usize, String> {
    if profiles::paused(db)? {
        return Ok(0);
    }
    let selected = match force {
        Some(id) => vec![profiles::get(db, id)?],
        None => profiles::list(db)?,
    };
    let groups = crate::warmup::plans::primary_groups(db)?;
    let mut claimed = HashSet::new();
    let mut queued = 0;
    for profile in selected.into_iter().filter(|profile| profile.enabled) {
        let id = profile.id.ok_or("Profile has no number")?;
        let config = match Config::decode(profile.config.clone()) {
            Ok(config) => config,
            Err(error) if force.is_some() => return Err(error),
            Err(_) => continue,
        };
        if force.is_none() && !work_time(&config, now) {
            continue;
        }
        let revision: i64 = db
            .query_row(
                "SELECT revision FROM auto_reply_profile WHERE id=?",
                [id],
                |r| r.get(0),
            )
            .map_err(err)?;
        for serial in profiles::serials(&profile, &groups, aliases)
            .into_iter()
            .filter(|serial| online.contains(serial))
        {
            for platform in profile.platforms.iter().copied() {
                // A changed group can bring two enabled scopes together after they were saved.
                if !claimed.insert((serial.clone(), platform.name())) {
                    continue;
                }
                let blocked: bool = db.query_row("SELECT coalesce((SELECT paused FROM auto_reply_device_state WHERE profile=? AND platform=? AND serial=?),0)",
                    params![id,platform.name(),serial],|r|r.get(0)).map_err(err)?;
                if blocked || round_exists(db, &serial, platform, id)? {
                    continue;
                }
                let last: Option<i64> = db.query_row("SELECT scheduled_at FROM auto_reply_schedule WHERE profile=? AND platform=? AND serial=?",
                    params![id,platform.name(),serial],|r|r.get(0)).optional().map_err(err)?;
                let started: Option<i64> = db.query_row(
                    "SELECT max(started) FROM warmup_tasks WHERE serial=?1 AND started IS NOT NULL
                     AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='auto_reply'
                     AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.manual_conversation') IS NULL
                     AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.platform')=?2
                     AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.profile_id')=?3",
                    params![serial,platform.name(),id],|r|r.get(0)).map_err(err)?;
                let last = last.max(started);
                let at = now.timestamp();
                if force.is_none()
                    && last.is_some_and(|last| {
                        at < last + i64::from(config.pacing.interval_minutes) * 60 - 30
                    })
                {
                    continue;
                }
                if force.is_none()
                    && config.pacing.busy_policy == BusyPolicy::Skip
                    && busy(db, &serial, aliases)?
                {
                    db.execute("INSERT INTO auto_reply_run(profile_id,platform,serial,result,note,started_at,finished_at)
                        SELECT ?1,?2,?3,'skipped_busy','Device occupied',?4,?4
                        WHERE coalesce((SELECT result FROM auto_reply_run WHERE profile_id=?1 AND platform=?2 AND serial=?3 ORDER BY id DESC LIMIT 1),'')<>'skipped_busy'",
                        params![id,platform.name(),serial,at]).map_err(err)?;
                    continue;
                }
                let accounts = targets(db, &profile, platform, &serial)?;
                let priority =
                    if force.is_some() || config.pacing.busy_policy == BusyPolicy::Priority {
                        10
                    } else {
                        -10
                    };
                insert(
                    db,
                    &serial,
                    json!({"script":"auto_reply","platform":platform,"physical":serial,"profile_id":id,
                        "profile_revision":revision,"priority":priority,"accounts":accounts,"source":"auto_reply","remark":"Auto-reply round"}),
                    at - 1,
                )?;
                queued += 1;
                db.execute("INSERT INTO auto_reply_schedule VALUES(?,?,?,?) ON CONFLICT(profile,platform,serial) DO UPDATE SET scheduled_at=excluded.scheduled_at",
                    params![id,platform.name(),serial,at]).map_err(err)?;
            }
        }
    }
    Ok(queued)
}

fn queue_manual(
    db: &Connection,
    online: &HashSet<String>,
    aliases: &HashMap<String, String>,
    now: i64,
) -> Result<(), String> {
    let aliases = serde_json::to_string(aliases).map_err(err)?;
    desk::canonicalize_devices(db, &aliases)?;
    let mut stmt = db.prepare("WITH active AS (
        SELECT CASE WHEN json_valid(config) THEN config ELSE '{}' END AS config
        FROM warmup_tasks WHERE state IN ('pending','running','cancelling')
           OR (state='failed' AND finished>=unixepoch()-60)
      ), pending AS (
        SELECT c.id,c.platform,c.serial,c.package,c.account_username,c.profile_id,m.id AS message,
            row_number() OVER (PARTITION BY c.platform,c.account_username,c.serial,c.package ORDER BY m.id) AS position
        FROM auto_reply_conversation c JOIN auto_reply_message m ON m.conversation_id=c.id
        WHERE c.channel='dm' AND m.direction='out' AND m.source='human' AND m.state='pending'
      )
      SELECT c.id,c.platform,c.serial,c.package,c.account_username,c.profile_id FROM pending c WHERE c.position=1
      AND NOT EXISTS (
          SELECT 1 FROM active t WHERE json_extract(t.config,'$.script')='auto_reply'
          AND json_extract(t.config,'$.manual_conversation') IS NOT NULL
          AND json_extract(t.config,'$.platform')=c.platform
          AND coalesce((SELECT value FROM json_each(?1) WHERE key=json_extract(t.config,'$.physical')),
              json_extract(t.config,'$.physical'))=c.serial
          AND json_extract(t.config,'$.accounts[0].package')=c.package
          AND json_extract(t.config,'$.accounts[0].username')=c.account_username
      ) ORDER BY c.message").map_err(err)?;
    let rows = stmt
        .query_map([aliases], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<i64>>(5)?,
            ))
        })
        .map_err(err)?;
    for row in rows {
        let (id, platform, serial, package, username, profile) = row.map_err(err)?;
        if !online.contains(&serial) {
            continue;
        }
        insert(
            db,
            &serial,
            json!({"script":"auto_reply","platform":platform,"physical":serial,"profile_id":profile,
            "manual_conversation":id,"accounts":[{"username":username,"package":package}],"priority":20,"source":"auto_reply","remark":"Manual reply outbox"}),
            now - 1,
        )?;
    }
    Ok(())
}

pub(crate) fn tick(
    db: &mut Connection,
    online: &[String],
    aliases: &HashMap<String, String>,
) -> Result<(), String> {
    let online: HashSet<_> = online
        .iter()
        .map(|serial| aliases.get(serial).unwrap_or(serial).clone())
        .collect();
    let now = Local::now();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute("UPDATE warmup_tasks AS t SET state='cancelled',message='Auto-response profile has changed',finished=unixepoch()
        WHERE t.state='pending' AND json_valid(t.config) AND json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.script')='auto_reply' AND json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.manual_conversation') IS NULL
        AND NOT EXISTS(SELECT 1 FROM auto_reply_profile p WHERE p.id=json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.profile_id') AND p.revision=json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.profile_revision') AND p.enabled=1)",[]).map_err(err)?;
    queue_manual(&tx, &online, aliases, now.timestamp())?;
    tx.commit().map_err(err)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    automatic(&tx, &online, aliases, None, now)?;
    tx.commit().map_err(err)
}

#[tauri::command]
pub(crate) async fn ar_run_now(app: AppHandle, id: i64) -> Result<usize, String> {
    let aliases = crate::warmup::assignment::device_aliases(&app).await;
    let online = app
        .state::<crate::adb::OnlineDevices>()
        .0
        .lock()
        .await
        .clone();
    library(app, move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        let online = online
            .iter()
            .map(|s| aliases.get(s).unwrap_or(s).clone())
            .collect();
        let tx = lib
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let count = automatic(&tx, &online, &aliases, Some(id), Local::now())?;
        tx.commit().map_err(err)?;
        Ok(count)
    })
    .await
}

#[tauri::command]
pub(crate) async fn ar_runs(app: AppHandle, id: Option<i64>) -> Result<Vec<Value>, String> {
    library(app,move|lib| {
        profiles::initialize(&lib.db)?;
        let mut stmt = lib.db.prepare("SELECT r.id,r.task_id,r.profile_id,p.name,r.serial,r.platform,r.account_username,
            r.dm_new,r.dm_replied,r.dm_handoff,r.cm_new,r.cm_replied,r.cm_handoff,r.result,r.note,r.started_at,r.finished_at,
            coalesce(d.paused,0) FROM auto_reply_run r LEFT JOIN auto_reply_profile p ON p.id=r.profile_id
            LEFT JOIN auto_reply_device_state d ON d.profile=r.profile_id AND d.platform=r.platform AND d.serial=r.serial
            WHERE (?1 IS NULL OR r.profile_id=?1) ORDER BY r.id DESC LIMIT 100").map_err(err)?;
        let rows=stmt.query_map([id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"task_id":r.get::<_,Option<i64>>(1)?,"profile_id":r.get::<_,Option<i64>>(2)?,"profile_name":r.get::<_,Option<String>>(3)?,
            "serial":r.get::<_,String>(4)?,"platform":r.get::<_,String>(5)?,"account_username":r.get::<_,String>(6)?,"dm":[r.get::<_,i64>(7)?,r.get::<_,i64>(8)?,r.get::<_,i64>(9)?],
            "comments":[r.get::<_,i64>(10)?,r.get::<_,i64>(11)?,r.get::<_,i64>(12)?],"result":r.get::<_,String>(13)?,"note":r.get::<_,String>(14)?,"started_at":r.get::<_,i64>(15)?,"finished_at":r.get::<_,Option<i64>>(16)?,"paused":r.get::<_,bool>(17)?}))).map_err(err)?;
        rows.collect::<Result<_,_>>().map_err(err)
    }).await
}

#[tauri::command]
pub(crate) async fn ar_resume(
    app: AppHandle,
    id: i64,
    platform: Platform,
    serial: String,
) -> Result<(), String> {
    library(app.clone(),move|lib| {
        profiles::initialize(&lib.db)?;
        let tx=lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        if tx.execute("UPDATE auto_reply_device_state SET paused=0,consecutive_failures=0 WHERE profile=? AND platform=? AND serial=? AND paused=1",
            params![id,platform.name(),serial]).map_err(err)? != 0 {
            tx.execute("INSERT INTO auto_reply_run(profile_id,platform,serial,result,started_at,finished_at) VALUES(?,?,?,'resumed',unixepoch(),unixepoch())",params![id,platform.name(),serial]).map_err(err)?;
        }
        tx.commit().map_err(err)
    }).await?;
    profiles::changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learning_physical_serial_keeps_one_manual_worker() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        let target = serde_json::to_string(&desk::dm_target("reader", "Reader").unwrap()).unwrap();
        db.execute("INSERT INTO auto_reply_conversation(id,platform,account_username,serial,package,channel,thread_key,target_json,create_time,update_time)
            VALUES(1,'threads','owner','tcp:5555','com.instagram.barcelona','dm','reader',?,0,0)",[target]).unwrap();
        db.execute("INSERT INTO auto_reply_message(conversation_id,direction,text,source,state,create_time)
            VALUES(1,'out','hello','human','pending',0)",[]).unwrap();
        let online = ["tcp:5555".to_owned()];
        tick(&mut db, &online, &HashMap::new()).unwrap();
        for _ in 0..2 {
            tick(
                &mut db,
                &online,
                &HashMap::from([("tcp:5555".into(), "REAL".into())]),
            )
            .unwrap();
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let (owner, rows) = desk::manual(&db, 1).unwrap();
        assert_eq!(owner.serial, "REAL");
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn manual_outbox_is_fifo_across_conversations() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        for (id, peer) in [(1, "alice"), (2, "bob")] {
            let target = serde_json::to_string(&desk::dm_target(peer, peer).unwrap()).unwrap();
            db.execute("INSERT INTO auto_reply_conversation(id,platform,account_username,serial,package,channel,thread_key,target_json,create_time,update_time)
                VALUES(?,'threads','owner','fixture','com.instagram.barcelona','dm',?,?,0,0)",params![id,peer,target]).unwrap();
        }
        db.execute("INSERT INTO auto_reply_message(id,conversation_id,direction,text,source,state,create_time) VALUES
            (31,1,'out','A1','human','pending',0),(32,2,'out','B2','human','pending',0),(33,1,'out','A3','human','pending',0)",[]).unwrap();
        for _ in 0..2 {
            tick(&mut db, &["fixture".into()], &HashMap::new()).unwrap();
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let task: i64 = db
            .query_row("SELECT id FROM warmup_tasks", [], |row| row.get(0))
            .unwrap();
        let session: String = db
            .query_row(
                "SELECT token FROM activity_session WHERE task=?",
                [task],
                |row| row.get(0),
            )
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [task])
            .unwrap();
        let (owner, rows) = desk::manual(&db, 1).unwrap();
        assert_eq!(owner.account_username, "owner");
        assert_eq!(
            rows.iter()
                .map(|r| (r.id, r.target.peer_username.as_str()))
                .collect::<Vec<_>>(),
            [(31, "alice"), (32, "bob"), (33, "alice")]
        );
        assert!(desk::arm(&mut db, 32, task, &session, None, Some(1))
            .unwrap()
            .is_none());
        for id in [31, 32, 33] {
            let permit = desk::arm(&mut db, id, task, &session, None, Some(1))
                .unwrap()
                .unwrap();
            assert!(desk::acknowledge(&mut db, id, &permit, desk::SendState::Sent, "").unwrap());
        }
        assert!(desk::manual(&db, 1).unwrap().1.is_empty());
    }

    #[test]
    fn busy_checks_work_that_can_run_now() {
        let db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute(
            "INSERT INTO warmup_tasks(serial,config,due,state)
            VALUES('fixture','{}',unixepoch()+3600,'pending')",
            [],
        )
        .unwrap();
        assert!(!busy(&db, "fixture", &HashMap::new()).unwrap());
        db.execute("UPDATE warmup_tasks SET due=unixepoch()-1", [])
            .unwrap();
        assert!(busy(&db, "fixture", &HashMap::new()).unwrap());
        db.execute(
            "UPDATE warmup_tasks SET state='running',due=unixepoch()+3600",
            [],
        )
        .unwrap();
        assert!(busy(&db, "fixture", &HashMap::new()).unwrap());
    }

    #[test]
    fn skipped_busy_does_not_advance_round_interval() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute(r#"INSERT INTO auto_reply_profile(id,name,enabled,platforms,scope_json,config_json,create_time,update_time)
            VALUES (1,'fixture',1,'["threads"]','{"mode":"devices","serials":["fixture"],"all_accounts":false}',
                    '{"pacing":{"work_hours":null,"busy_policy":"skip"}}',0,0)"#,[]).unwrap();
        db.execute("INSERT INTO warmup_tasks(serial,config,due,state) VALUES('fixture','{}',unixepoch()-1,'running')",[]).unwrap();
        let online = ["fixture".to_owned()];
        for _ in 0..2 {
            tick(&mut db, &online, &HashMap::new()).unwrap();
        }
        let count = |db: &Connection, table: &str| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(count(&db, "auto_reply_run"), 1);
        assert_eq!(count(&db, "auto_reply_schedule"), 0);
        db.execute("UPDATE warmup_tasks SET state='completed'", [])
            .unwrap();
        tick(&mut db, &online, &HashMap::new()).unwrap();
        assert_eq!(count(&db, "auto_reply_schedule"), 1);
        assert_eq!(count(&db, "warmup_tasks"), 2);
    }

    #[test]
    fn pause_holds_automatic_rounds_and_keeps_manual_outbox() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO auto_reply_profile(id,name,enabled,platforms,scope_json,config_json,create_time,update_time) VALUES
            (1,'fixture',1,'[\"threads\"]','{\"mode\":\"devices\",\"serials\":[\"fixture\"],\"all_accounts\":false}','{\"pacing\":{\"work_hours\":null}}',0,0)",[]).unwrap();
        db.execute("INSERT INTO auto_reply_conversation(id,profile_id,platform,account_username,serial,package,channel,thread_key,create_time,update_time)
            VALUES(1,1,'threads','owner','fixture','com.instagram.barcelona','dm','peer',0,0)",[]).unwrap();
        db.execute("INSERT INTO auto_reply_message(conversation_id,direction,text,source,state,create_time)
            VALUES(1,'out','manual','human','pending',0)",[]).unwrap();
        db.execute("UPDATE auto_reply_settings SET paused=1", [])
            .unwrap();
        tick(
            &mut db,
            &["wireless:5555".into()],
            &HashMap::from([("wireless:5555".into(), "fixture".into())]),
        )
        .unwrap();
        let tasks = |db: &Connection| {
            db.query_row("SELECT count(*),sum(json_extract(config,'$.manual_conversation') IS NULL) FROM warmup_tasks",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap()
        };
        assert_eq!(tasks(&db), (1, 0));
        db.execute("UPDATE auto_reply_settings SET paused=0", [])
            .unwrap();
        for _ in 0..2 {
            tick(&mut db, &["fixture".into()], &HashMap::new()).unwrap();
        }
        assert_eq!(tasks(&db), (2, 1));
    }
}
