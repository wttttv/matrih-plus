use super::{
    err, json, message, params, steps, Connection, DataType, OptionalExtension, TransactionBehavior,
};
use crate::device_ops::switch_account::{post_actions, profile_actions};

const LEGACY_REVIEW_NOTE: &str =
    "The old target was already being processed. Confirm the assignment or cancel the task.";

pub(super) fn released(
    db: &Connection,
    campaign: &str,
) -> Result<std::collections::HashSet<i64>, String> {
    let mut statement = db
        .prepare("SELECT original_entry FROM super_marketing_released WHERE campaign=?")
        .map_err(err)?;
    let rows = statement
        .query_map([campaign], |row| row.get(0))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub(super) fn verification_targets(db: &Connection, parent: i64) -> Result<Vec<i64>, String> {
    let mut statement = db
        .prepare(
            "SELECT DISTINCT json_extract(s.step_key,'$.target_index')
        FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task
        WHERE s.parent=? AND t.state='uncertain'",
        )
        .map_err(err)?;
    let rows = statement
        .query_map([parent], |row| row.get(0))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    let retryable = "CREATE VIEW IF NOT EXISTS super_marketing_retryable AS
      SELECT w.id AS task FROM warmup_tasks w
      WHERE json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.script')='super_marketing'
      AND json_type(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign_review') IS NULL
      AND NOT EXISTS(SELECT 1 FROM super_marketing_progress p WHERE p.task=w.id AND p.finished_message IS NOT NULL)
      AND EXISTS(SELECT 1 FROM json_each(json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign.entries')) e
        WHERE json_type(CASE WHEN e.type='object' THEN e.value ELSE '{}' END,'$.id')='integer'
        AND NOT EXISTS(SELECT 1 FROM super_marketing_released r WHERE r.campaign=json_extract(w.config,'$.campaign.campaign_id')
          AND r.original_entry=json_extract(CASE WHEN e.type='object' THEN e.value ELSE '{}' END,'$.id')));";
    db.execute_batch("CREATE TABLE IF NOT EXISTS super_marketing_progress (
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        prepared INTEGER NOT NULL DEFAULT 0,
        finished_message TEXT
    );
    CREATE TRIGGER IF NOT EXISTS super_marketing_parent_delete BEFORE DELETE ON warmup_tasks
    WHEN EXISTS(SELECT 1 FROM super_marketing_step WHERE parent=OLD.id)
    BEGIN DELETE FROM warmup_tasks WHERE id IN (SELECT task FROM super_marketing_step WHERE parent=OLD.id); END;
    CREATE TABLE IF NOT EXISTS super_marketing_migrations (name TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS super_marketing_legacy_hold (
        dataset_id INTEGER NOT NULL REFERENCES super_marketing_dataset(id) ON DELETE CASCADE,
        identity TEXT NOT NULL, task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        PRIMARY KEY(dataset_id,identity,task)
    );
    CREATE TABLE IF NOT EXISTS super_marketing_reconstructed_reservation (
        dataset_id INTEGER NOT NULL, identity TEXT NOT NULL, campaign TEXT NOT NULL, original_entry INTEGER NOT NULL,
        PRIMARY KEY(dataset_id,identity),
        FOREIGN KEY(dataset_id,identity) REFERENCES super_marketing_reservation(dataset_id,identity) ON DELETE CASCADE
    );").map_err(err)?;
    db.execute_batch(retryable).map_err(err)?;
    let finished = |db: &Connection| {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM super_marketing_migrations
        WHERE name='legacy_reservation_review_v5')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)
    };
    if finished(db)? {
        return Ok(());
    }
    let upgrade = if db.is_autocommit() {
        Some(
            rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)
                .map_err(err)?,
        )
    } else {
        None
    };
    let db = upgrade.as_deref().unwrap_or(db);
    if !finished(db)? {
        db.execute_batch("DROP VIEW IF EXISTS super_marketing_retryable")
            .map_err(err)?;
        db.execute_batch(retryable).map_err(err)?;
        reconcile_legacy_reservations(db)?;
        db.execute(
            "INSERT INTO super_marketing_migrations VALUES('legacy_reservation_review_v5')",
            [],
        )
        .map_err(err)?;
    }
    if let Some(upgrade) = upgrade {
        upgrade.commit().map_err(err)?;
    }
    Ok(())
}

struct LegacyAssignment {
    task: i64,
    dataset: i64,
    kind: DataType,
    campaign: String,
    entry: i64,
    value: String,
    index: i64,
    completed: bool,
    cancelled_by_migration: bool,
}

fn reconcile_legacy_reservations(db: &Connection) -> Result<(), String> {
    let previous_migration = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM super_marketing_migrations
        WHERE name='legacy_reservation_ownership')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)?;
    let rows = {
        let mut query = db.prepare("WITH candidates AS (
            SELECT w.*,CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END AS cfg FROM warmup_tasks w
            WHERE w.state IN ('pending','running','cancelling','failed','cancelled','uncertain','completed')
        ) SELECT w.id,d.id,d.data_type,json_extract(w.cfg,'$.campaign.campaign_id'),
            json_extract(e.value,'$.id'),json_extract(e.value,'$.value'),e.key,w.state='completed',
            w.state='cancelled' AND coalesce(w.message,'')='The old assignment no longer owns the recruitment reserve'
          FROM candidates w JOIN super_marketing_dataset d ON d.id=json_extract(w.cfg,'$.campaign.dataset_id')
          JOIN json_each(json_extract(w.cfg,'$.campaign.entries')) e
          WHERE json_extract(w.cfg,'$.script')='super_marketing' AND d.strategy='consume_once'
            AND json_type(w.cfg,'$.campaign.strategy') IS NULL
            AND json_type(w.cfg,'$.campaign.campaign_id')='text'
            AND typeof(e.key)='integer'
            AND json_type(CASE WHEN e.type='object' THEN e.value ELSE '{}' END,'$.id')='integer'
            AND json_type(CASE WHEN e.type='object' THEN e.value ELSE '{}' END,'$.value')='text'
            AND coalesce(json_extract(CASE WHEN e.type='object' THEN e.value ELSE '{}' END,'$.consumed'),0)=0").map_err(err)?;
        let rows = query
            .query_map([], |row| {
                Ok(LegacyAssignment {
                    task: row.get(0)?,
                    dataset: row.get(1)?,
                    kind: DataType::read(row.get(2)?)?,
                    campaign: row.get(3)?,
                    entry: row.get(4)?,
                    value: row.get(5)?,
                    index: row.get(6)?,
                    completed: row.get(7)?,
                    cancelled_by_migration: row.get(8)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    let mut rows = rows
        .into_iter()
        .map(|assignment| {
            Ok((
                held_at(db, assignment.task, Some(assignment.index))?,
                assignment,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    rows.sort_unstable_by_key(|(held, assignment)| (!held, assignment.task, assignment.index));
    let mut unbacked = std::collections::BTreeMap::<i64, (String, Vec<i64>)>::new();
    for (
        held,
        LegacyAssignment {
            task,
            dataset,
            kind,
            campaign,
            entry,
            value,
            index,
            completed,
            cancelled_by_migration,
        },
    ) in rows
    {
        let Some((identity, _)) = kind.normalize(&value) else {
            continue;
        };
        let owner = db.query_row("SELECT r.campaign,r.original_entry,EXISTS(SELECT 1 FROM super_marketing_reconstructed_reservation p
            WHERE p.dataset_id=r.dataset_id AND p.identity=r.identity AND p.campaign=r.campaign AND p.original_entry=r.original_entry)
            FROM super_marketing_reservation r WHERE r.dataset_id=? AND r.identity=?",
            params![dataset, identity], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_,bool>(2)?)))
            .optional().map_err(err)?;
        let returned = db.query_row("SELECT EXISTS(SELECT 1 FROM super_marketing_released WHERE campaign=? AND original_entry=?)",
            params![campaign,entry], |row| row.get::<_,bool>(0)).map_err(err)?;
        let Some((key, id, reconstructed)) = owner else {
            let original_exists = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM super_marketing_entry
                WHERE dataset_id=? AND identity=? AND id=? AND consumed_by IS NULL)",
                    params![dataset, identity, entry],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(err)?;
            if held
                || (!original_exists && !returned && legacy_step_recorded(db, task, index, true)?)
            {
                restore_reservation(db, dataset, &identity, &campaign, entry)?;
                if held {
                    db.execute("UPDATE warmup_tasks SET state='uncertain',finished=unixepoch(),message='The old action awaits verification'
                        WHERE id=? AND state IN ('pending','failed','cancelled')", [task]).map_err(err)?;
                }
            } else if previous_migration && cancelled_by_migration && original_exists {
                unbacked
                    .entry(task)
                    .or_insert_with(|| (campaign, Vec::new()))
                    .1
                    .push(entry);
            }
            continue;
        };
        if key == campaign && id == entry {
            continue;
        }
        // A reconstructed reservation protects later planning. An intact shared
        // assignment on the same original entry already existed before that lock.
        if reconstructed && id == entry {
            if held {
                record_legacy_hold(db, dataset, &identity, task)?;
            } else if previous_migration && cancelled_by_migration {
                unbacked
                    .entry(task)
                    .or_insert_with(|| (campaign, Vec::new()))
                    .1
                    .push(entry);
            }
            continue;
        }
        if completed && id == entry {
            continue;
        }
        if !completed {
            db.execute(
                "INSERT OR IGNORE INTO super_marketing_released(campaign,original_entry) VALUES(?,?)",
                params![campaign, entry],
            )
            .map_err(err)?;
        }
        // An older conflicting task may have reached Android before the upgrade.
        if held {
            record_legacy_hold(db, dataset, &identity, task)?;
        }
        if !held
            && !returned
            && legacy_step_recorded(db, task, index, true)?
            && !db
                .query_row(
                    "SELECT EXISTS(
            SELECT 1 FROM super_marketing_legacy_hold WHERE dataset_id=? AND identity=?)",
                    params![dataset, identity],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(err)?
        {
            require_legacy_review(db, &key, id)?;
        } else if held || (!returned && legacy_step_recorded(db, task, index, false)?) {
            db.execute("INSERT OR IGNORE INTO super_marketing_released(campaign,original_entry) VALUES(?,?)", params![key,id]).map_err(err)?;
        }
    }
    for (task, (campaign, entries)) in unbacked {
        let total: i64 = db.query_row("SELECT json_array_length(config,'$.campaign.entries') FROM warmup_tasks WHERE id=?",
            [task], |row| row.get(0)).map_err(err)?;
        if total != entries.len() as i64 || held(db, task)? {
            continue;
        }
        for entry in entries {
            db.execute(
                "DELETE FROM super_marketing_released WHERE campaign=? AND original_entry=?",
                params![campaign, entry],
            )
            .map_err(err)?;
        }
        db.execute(
            "UPDATE warmup_tasks SET state='pending',finished=NULL,message='' WHERE id=?",
            [task],
        )
        .map_err(err)?;
    }
    let cancelled = {
        let mut query = db.prepare("SELECT w.id FROM warmup_tasks w WHERE w.state='pending'
            AND json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.script')='super_marketing'
            AND EXISTS(SELECT 1 FROM super_marketing_released r
                WHERE r.campaign=json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign.campaign_id'))
            AND NOT EXISTS(SELECT 1 FROM super_marketing_retryable a WHERE a.task=w.id)").map_err(err)?;
        let rows = query
            .query_map([], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    for task in cancelled {
        let (state, note) = if held(db, task)? {
            (
                "uncertain",
                "Old assignment conflicts with reserve and awaits verification",
            )
        } else {
            (
                "cancelled",
                "Old assignment excluded due to recruitment reserve conflict",
            )
        };
        db.execute(
            "UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",
            params![state, note, task],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn require_legacy_review(db: &Connection, campaign: &str, entry: i64) -> Result<(), String> {
    let tasks = {
        let mut query = db.prepare("SELECT w.id FROM warmup_tasks w JOIN json_each(CASE WHEN json_valid(w.config) THEN json_extract(w.config,'$.campaign.entries') ELSE '[]' END) j
           WHERE (w.state IN ('pending','failed','running','cancelling','uncertain')
              OR (w.state='cancelled' AND w.message IN (
                'The old assignment no longer owns the recruitment reserve','Old assignment excluded due to recruitment reserve conflict')))
           AND json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.script')='super_marketing'
           AND coalesce(json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign_review'),'open')='open'
           AND coalesce(json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign_review_approved'),0)=0
           AND coalesce(w.message,'')<>'Assignment confirmed by operator'
           AND NOT EXISTS(SELECT 1 FROM super_marketing_progress p WHERE p.task=w.id AND p.finished_message IS NOT NULL)
           AND json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign.campaign_id')=?
           AND json_extract(CASE WHEN j.type='object' THEN j.value ELSE '{}' END,'$.id')=?").map_err(err)?;
        let rows = query
            .query_map(params![campaign, entry], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    for task in tasks {
        if held(db, task)? {
            db.execute("UPDATE warmup_tasks SET config=json_set(config,'$.campaign_review_after_readback',
                CASE WHEN state='cancelling' THEN 'cancel' ELSE 'review' END),
                state=CASE WHEN state IN ('pending','failed') THEN 'uncertain' ELSE state END WHERE id=?", [task]).map_err(err)?;
            continue;
        }
        db.execute("UPDATE warmup_tasks SET state=CASE WHEN state='cancelling' THEN state ELSE 'uncertain' END,
            finished=CASE WHEN state='cancelling' THEN finished ELSE unixepoch() END,
            config=json_set(config,'$.campaign_review',CASE WHEN state='cancelling' THEN 'cancelled' ELSE 'open' END),
            message=CASE WHEN state='cancelling' THEN message ELSE ? END
            WHERE id=?", params![LEGACY_REVIEW_NOTE,task]).map_err(err)?;
        db.execute(
            "DELETE FROM super_marketing_released WHERE campaign=? AND original_entry=?",
            params![campaign, entry],
        )
        .map_err(err)?;
    }
    Ok(())
}

pub(super) fn resolve_legacy_review(
    db: &mut Connection,
    task: i64,
    keep: bool,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if held(&tx, task)? {
        return Err("First, check the retained actions".into());
    }
    let changed = tx.execute("UPDATE warmup_tasks SET config=CASE WHEN ?1 THEN json_set(json_remove(config,'$.campaign_review'),'$.campaign_review_approved',json('true'))
        ELSE json_set(config,'$.campaign_review','cancelled') END,
        state=CASE WHEN ?1 THEN 'pending' ELSE 'cancelled' END,
        finished=CASE WHEN ?1 THEN NULL ELSE unixepoch() END,
        message=CASE WHEN ?1 THEN 'Assignment confirmed by operator' ELSE 'Assignment cancelled by operator' END
        WHERE id=?2 AND state='uncertain' AND json_extract(config,'$.script')='super_marketing'
           AND json_extract(config,'$.campaign_review')='open'", params![keep,task]).map_err(err)?;
    if changed != 1 {
        return Err("The assignment has already changed".into());
    }
    tx.commit().map_err(err)
}

fn legacy_step_recorded(
    db: &Connection,
    task: i64,
    index: i64,
    completed_only: bool,
) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks w ON w.id=s.task
        WHERE s.parent=? AND (w.state='completed' OR (?=0 AND w.state IN ('running','cancelling')))
          AND json_extract(CASE WHEN json_valid(s.step_key) THEN s.step_key ELSE '{}' END,'$.target_index')=?)",
        params![task,completed_only,index], |row| row.get(0)).map_err(err)
}

fn record_legacy_hold(
    db: &Connection,
    dataset: i64,
    identity: &str,
    task: i64,
) -> Result<(), String> {
    db.execute(
        "INSERT OR IGNORE INTO super_marketing_legacy_hold(dataset_id,identity,task) VALUES(?,?,?)",
        params![dataset, identity, task],
    )
    .map_err(err)?;
    Ok(())
}

fn restore_reservation(
    db: &Connection,
    dataset: i64,
    identity: &str,
    campaign: &str,
    entry: i64,
) -> Result<(), String> {
    db.execute(
        "UPDATE super_marketing_entry SET consumed_by=?1,consumed_at=unixepoch('subsec')
        WHERE dataset_id=?2 AND identity=?3 AND consumed_by IS NULL",
        params![campaign, dataset, identity],
    )
    .map_err(err)?;
    db.execute("INSERT INTO super_marketing_reservation(dataset_id,identity,original_entry,campaign,consumed_at)
        VALUES(?,?,?,?,unixepoch('subsec')) ON CONFLICT(dataset_id,identity) DO UPDATE SET original_entry=excluded.original_entry",
        params![dataset,identity,entry,campaign]).map_err(err)?;
    db.execute("INSERT INTO super_marketing_reconstructed_reservation(dataset_id,identity,campaign,original_entry)
        VALUES(?,?,?,?) ON CONFLICT(dataset_id,identity) DO UPDATE SET campaign=excluded.campaign,original_entry=excluded.original_entry",
        params![dataset,identity,campaign,entry]).map_err(err)?;
    Ok(())
}

pub(crate) fn stop_batch(db: &mut Connection, task: i64) -> Result<Option<Vec<i64>>, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let group=tx.query_row("SELECT json_extract(config,'$.campaign.campaign_id') FROM warmup_tasks WHERE id=?
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='super_marketing'",[task],
        |row|row.get::<_,Option<String>>(0)).optional().map_err(err)?.flatten();
    let Some(group) = group else {
        return Ok(None);
    };
    let running = {
        let mut stmt=tx.prepare("SELECT id FROM warmup_tasks WHERE state IN ('running','cancelling')
            AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign.campaign_id')=?").map_err(err)?;
        let rows = stmt
            .query_map([&group], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    tx.execute("UPDATE warmup_tasks SET state=CASE WHEN state='running' THEN 'cancelling' ELSE 'cancelled' END,
        finished=unixepoch(),message='cancel' WHERE state IN ('running','pending')
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign.campaign_id')=?",[&group]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Some(running))
}

pub(super) fn held(db: &Connection, parent: i64) -> Result<bool, String> {
    held_at(db, parent, None)
}

fn held_at(db: &Connection, parent: i64, target_index: Option<i64>) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task
        WHERE s.parent=?1 AND (?2 IS NULL OR json_extract(CASE WHEN json_valid(s.step_key) THEN s.step_key ELSE '{}' END,'$.target_index')=?2)
          AND (t.state='uncertain'
          OR EXISTS(SELECT 1 FROM post_action_attempt a WHERE a.task=s.task AND a.outcome='armed')
          OR EXISTS(SELECT 1 FROM profile_action_attempt a WHERE a.task=s.task AND a.outcome='armed')
          OR EXISTS(SELECT 1 FROM super_marketing_message_attempt a WHERE a.task=s.task AND a.outcome='armed')))",
        params![parent,target_index], |row| row.get::<_, bool>(0)).map_err(err)
}

pub(super) fn prepared(db: &Connection, parent: i64) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM super_marketing_progress WHERE task=? AND prepared=1)",
        [parent],
        |row| row.get::<_, bool>(0),
    )
    .map_err(err)
}

pub(super) fn save_progress(
    db: &mut Connection,
    task: i64,
    session: &str,
    finished: Option<&str>,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    steps::parent_active(&tx, task, session)?;
    tx.execute(
        "INSERT INTO super_marketing_progress(task,prepared,finished_message) VALUES(?,1,?)
        ON CONFLICT(task) DO UPDATE SET prepared=1,finished_message=excluded.finished_message",
        params![task, finished],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}

pub(crate) fn settle(
    db: &Connection,
    task: i64,
    state: &str,
    detail: &str,
) -> Result<(String, String), String> {
    let complete = db
        .query_row(
            "SELECT finished_message FROM super_marketing_progress WHERE task=?",
            [task],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(err)?
        .flatten();
    if let Some(message) = complete {
        return Ok(("completed".into(), message));
    }
    if held(db, task)? {
        return Ok((
            "uncertain".into(),
            "There are held steps. Check the result without repeating.".into(),
        ));
    }
    let after_readback = db.query_row("SELECT json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign_review_after_readback')
        FROM warmup_tasks WHERE id=?",[task],|row|row.get::<_,Option<String>>(0)).optional().map_err(err)?.flatten();
    if let Some(after_readback) = after_readback {
        let cancelled = after_readback == "cancel" || state == "cancelled";
        db.execute("UPDATE warmup_tasks SET config=json_set(json_remove(config,'$.campaign_review_after_readback'),
            '$.campaign_review',?) WHERE id=?", params![if cancelled {"cancelled"} else {"open"},task]).map_err(err)?;
        if cancelled {
            return Ok(("cancelled".into(), detail.into()));
        }
        return Ok(("uncertain".into(), LEGACY_REVIEW_NOTE.into()));
    }
    Ok((
        if state == "completed" {
            "failed"
        } else {
            state
        }
        .into(),
        detail.into(),
    ))
}

pub(crate) fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let active = json!(active).to_string();
    let children = {
        let mut statements = tx
            .prepare(
                "SELECT t.id,json_extract(t.config,'$.script') FROM super_marketing_step s
            JOIN warmup_tasks t ON t.id=s.task WHERE t.state IN ('running','cancelling')
            AND s.parent NOT IN (SELECT value FROM json_each(?))",
            )
            .map_err(err)?;
        let rows = statements
            .query_map([&active], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    for (task, script) in children {
        let detail = "Implementation interrupted";
        let (state, note) = if script == "super_marketing_message" {
            message::settle(&tx, task, "failed", detail)?
        } else if profile_actions::matches(&script) {
            profile_actions::settle(&tx, task, "failed", detail)?
        } else {
            post_actions::settle(&tx, task, "failed", detail)?
        };
        tx.execute(
            "UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",
            params![state, note, task],
        )
        .map_err(err)?;
    }
    let parents = {
        let mut statements = tx.prepare("SELECT id,state FROM warmup_tasks WHERE state IN ('running','cancelling')
            AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='super_marketing'
            AND id NOT IN (SELECT value FROM json_each(?))").map_err(err)?;
        let rows = statements
            .query_map([&active], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    for (task, previous) in parents {
        let (state, note) = settle(
            &tx,
            task,
            if previous == "cancelling" {
                "cancelled"
            } else {
                "failed"
            },
            "The campaign broke down",
        )?;
        tx.execute(
            "UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",
            params![state, note, task],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}
