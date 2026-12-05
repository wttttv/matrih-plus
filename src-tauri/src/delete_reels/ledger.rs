use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

use crate::{activity, materials::library};

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS reel_deletion(
            task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            session TEXT NOT NULL, permit TEXT NOT NULL UNIQUE, target TEXT NOT NULL,
            views INTEGER NOT NULL, final_allowed INTEGER NOT NULL DEFAULT 0, outcome TEXT NOT NULL
                CHECK(outcome IN ('armed','deleted','operator_confirmed','unresolved')),
            PRIMARY KEY(task,target)
         );
         CREATE UNIQUE INDEX IF NOT EXISTS reel_deletion_single_permit
            ON reel_deletion(task) WHERE outcome='armed';
         CREATE TABLE IF NOT EXISTS reel_delete_clone(
            parent INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            parent_session TEXT NOT NULL, package TEXT NOT NULL, child INTEGER NOT NULL,
            PRIMARY KEY(parent_session,package)
         );
         CREATE TRIGGER IF NOT EXISTS reel_deletion_no_retry BEFORE UPDATE OF state ON warmup_tasks
            WHEN NEW.state='pending' AND EXISTS(SELECT 1 FROM reel_deletion WHERE task=OLD.id)
            BEGIN SELECT RAISE(ABORT, 'Reels removal permission has already been issued for this task'); END;
         CREATE TRIGGER IF NOT EXISTS reel_deletion_no_delete BEFORE DELETE ON warmup_tasks
            WHEN EXISTS(SELECT 1 FROM reel_deletion WHERE task=OLD.id AND outcome='armed')
            BEGIN SELECT RAISE(ABORT, 'First, disassemble unconfirmed Reels removal'); END;",
    )
    .map_err(error)
}

pub(super) fn expand(
    db: &mut Connection,
    id: i64,
    session: &str,
    config: &Value,
    packages: &[String],
    stop: &CancellationToken,
) -> Result<(), String> {
    let mut failures = Vec::new();
    let mut child = config.clone();
    for package in packages {
        if stop.is_cancelled() {
            break;
        }
        child["package"] = json!(package);
        let added = (|| -> rusqlite::Result<()> {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let inserted = tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due,message)
                 SELECT t.serial,?1,t.due,'child task'
                 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                 WHERE t.id=?2 AND s.token=?3 AND t.state='running'
                   AND NOT EXISTS(SELECT 1 FROM reel_delete_clone WHERE parent_session=?3 AND package=?4)",
                params![child.to_string(),id,session,package],
            )?;
            if inserted == 1 {
                let child_id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO reel_delete_clone VALUES(?1,?2,?3,?4)",
                    params![id, session, package, child_id],
                )?;
            }
            tx.commit()
        })();
        if let Err(e) = added {
            failures.push(format!("{package}: {e}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Not created for packages: {}",
            failures.join(", ")
        ))
    }
}

fn cancel_children(db: &Connection, id: i64) -> Result<(), String> {
    db.execute(
        "UPDATE warmup_tasks SET state='cancelled',message='Parental task stopped',finished=unixepoch()
         WHERE state='pending' AND id IN (
            SELECT c.child FROM reel_delete_clone c JOIN activity_session s ON s.task=c.parent AND s.token=c.parent_session
            WHERE c.parent=?1)
           AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id)",
        [id],
    ).map(|_|()).map_err(error)
}

pub(super) fn arm(
    db: &mut Connection,
    id: i64,
    session: &str,
    target: &str,
    views: i64,
) -> Result<String, String> {
    if target.is_empty() || target.len() > 256 || !(0..=i64::from(i32::MAX)).contains(&views) {
        return Err("The agent did not prove the purpose of the removal".into());
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let permit = uuid::Uuid::new_v4().to_string();
    let inserted = tx
        .execute(
            "INSERT OR IGNORE INTO reel_deletion(task,session,permit,target,views,outcome)
             SELECT t.id,s.token,?3,?4,?5,'armed'
             FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
             WHERE t.id=?1 AND s.token=?2 AND t.state='running'
               AND json_valid(t.config) AND json_extract(t.config,'$.script')='delete_reel'
               AND json_extract(t.config,'$.platform')='instagram'
               AND json_type(t.config,'$.max_views')='integer'
               AND ?5 <= json_extract(t.config,'$.max_views')",
            params![id, session, permit, target, views],
        )
        .map_err(error)?;
    if inserted != 1 {
        return Err("Removal of the roller is not allowed or has already begun".into());
    }
    activity::task_message(
        &tx,
        id,
        session,
        &format!("Admission to remove Reels with {views} views recorded"),
    )?;
    tx.commit().map_err(error)?;
    Ok(permit)
}

pub(super) fn acknowledge(
    db: &mut Connection,
    id: i64,
    session: &str,
    permit: &str,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let changed = tx
        .execute(
            "UPDATE reel_deletion SET outcome='deleted'
             WHERE task=?1 AND session=?2 AND permit=?3 AND outcome='armed'
               AND EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                          WHERE t.id=?1 AND s.token=?2 AND t.state IN ('running','cancelling'))",
            params![id, session, permit],
        )
        .map_err(error)?;
    if changed != 1 {
        return Err("Confirmation refers to another or closed attempt".into());
    }
    activity::task_message(&tx, id, session, "Removal of roller confirmed")?;
    tx.commit().map_err(error)
}

pub(super) fn authorize_final(
    db: &Connection,
    id: i64,
    session: &str,
    permit: &str,
) -> Result<(), String> {
    let changed = db
        .execute(
            "UPDATE reel_deletion SET final_allowed=1
         WHERE task=?1 AND session=?2 AND permit=?3 AND outcome='armed' AND final_allowed=0
           AND EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                      WHERE t.id=?1 AND t.state='running' AND s.token=?2)",
            params![id, session, permit],
        )
        .map_err(error)?;
    if changed == 1 {
        Ok(())
    } else {
        Err("Confirmation revoked or already authorized".into())
    }
}

fn progress(db: &Connection, id: i64) -> Result<(i64, bool), String> {
    db.query_row(
        "SELECT count(*) FILTER(WHERE outcome IN ('deleted','operator_confirmed')),
                coalesce(max(outcome='armed'),0) FROM reel_deletion WHERE task=?",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .map_err(error)
}

pub(crate) fn settle(
    db: &Connection,
    id: i64,
    state: &str,
    detail: &str,
) -> Result<(String, String), String> {
    let (count, armed) = progress(db, id)?;
    if state == "cancelled" {
        cancel_children(db, id)?;
    }
    if armed {
        return Ok((
            "uncertain".into(),
            format!("Removal not confirmed. Videos confirmed: {count}. {detail}Z"),
        ));
    }
    Ok((
        state.into(),
        format!("Confirmed removals Reels: {count} . {detail}Z"),
    ))
}

pub(crate) fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let active = serde_json::to_string(active).map_err(error)?;
    let ids = {
        let mut statement = tx
            .prepare(
                "SELECT t.id,t.state FROM warmup_tasks t
                 WHERE t.id NOT IN (SELECT value FROM json_each(?1))
                   AND ((t.state IN ('running','cancelling') AND EXISTS(SELECT 1 FROM reel_deletion WHERE task=t.id))
                     OR (t.state IN ('failed','cancelled','completed','pending') AND EXISTS(
                       SELECT 1 FROM reel_deletion WHERE task=t.id AND outcome='armed'))
                     OR (t.state='cancelling' AND EXISTS(
                       SELECT 1 FROM reel_delete_clone c JOIN activity_session s ON s.task=c.parent AND s.token=c.parent_session
                       WHERE c.parent=t.id)))",
            )
            .map_err(error)?;
        let rows = statement
            .query_map([active], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(error)?
    };
    for (id, previous) in ids {
        let state = if previous == "cancelling" {
            "cancelled"
        } else {
            "failed"
        };
        let (state, detail) = settle(
            &tx,
            id,
            state,
            "The previous session ended without a final response.",
        )?;
        tx.execute(
            "UPDATE warmup_tasks SET state=?2,message=?3,finished=unixepoch() WHERE id=?1",
            params![id, state, detail],
        )
        .map_err(error)?;
        tx.execute(
            "INSERT INTO warmup_task_log(task_id,message) VALUES(?1,?2)",
            params![id, detail],
        )
        .map_err(error)?;
    }
    tx.commit().map_err(error)
}

#[tauri::command]
pub async fn resolve_reel_deletion(
    app: AppHandle,
    id: i64,
    token: String,
    deleted: bool,
) -> Result<(), String> {
    library(app.clone(), move |lib| {
        resolve(&mut lib.db, id, &token, deleted)
    })
    .await?;
    let _ = app.emit("tasks_changed", ());
    Ok(())
}

fn resolve(db: &mut Connection, id: i64, permit: &str, deleted: bool) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let session = tx
        .query_row(
            "SELECT d.session FROM reel_deletion d JOIN warmup_tasks t ON t.id=d.task
         JOIN activity_session s ON s.task=t.id AND s.token=d.session
         WHERE d.task=?1 AND d.permit=?2 AND d.outcome='armed' AND t.state='uncertain'",
            params![id, permit],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(error)?
        .ok_or("The result is already disassembled or the task has changed")?;
    let outcome = if deleted {
        "operator_confirmed"
    } else {
        "unresolved"
    };
    tx.execute(
        "UPDATE reel_deletion SET outcome=?3 WHERE task=?1 AND permit=?2",
        params![id, permit, outcome],
    )
    .map_err(error)?;
    let state = if deleted { "completed" } else { "cancelled" };
    let result = if deleted {
        "Operator confirms deletion, checks on remaining rollers stopped."
    } else {
        "The operator completed the task without confirming the last deletion."
    };
    let (state, detail) = settle(&tx, id, state, result)?;
    tx.execute(
        "UPDATE warmup_tasks SET state=?2,message=?3,finished=unixepoch() WHERE id=?1",
        params![id, state, detail],
    )
    .map_err(error)?;
    activity::task_message(&tx, id, &session, &detail)?;
    tx.commit().map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state)
            VALUES(1,'fixture','{\"script\":\"delete_reel\",\"platform\":\"instagram\",\"max_views\":12}',0,'running')",
            []).unwrap();
        db
    }

    fn session(db: &Connection) -> String {
        db.query_row("SELECT token FROM activity_session WHERE task=1", [], |r| {
            r.get(0)
        })
        .unwrap()
    }

    #[test]
    fn lost_confirmation_keeps_partial_work_and_rejects_retry() {
        let mut db = database();
        let session = session(&db);
        assert!(arm(&mut db, 1, &session, "over", 13).is_err());
        let first = arm(&mut db, 1, &session, "first", 12).unwrap();
        assert!(arm(&mut db, 1, &session, "second", 0).is_err());
        acknowledge(&mut db, 1, &session, &first).unwrap();
        assert!(arm(&mut db, 1, &session, "first", 12).is_err());
        let second = arm(&mut db, 1, &session, "second", 0).unwrap();
        recover(&mut db, &[1]).unwrap();
        assert_eq!(progress(&db, 1).unwrap(), (1, true));
        recover(&mut db, &[]).unwrap();
        assert_eq!(
            settle(&db, 1, "cancelled", "cancel").unwrap().0,
            "uncertain"
        );
        assert!(acknowledge(&mut db, 1, &session, &second).is_err());
        assert!(db
            .execute("DELETE FROM warmup_tasks WHERE id=1", [])
            .is_err());
        assert!(db
            .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .is_err());
        assert!(resolve(&mut db, 1, &first, true).is_err());
        resolve(&mut db, 1, &second, true).unwrap();
        assert_eq!(progress(&db, 1).unwrap(), (2, false));
        assert!(resolve(&mut db, 1, &second, false).is_err());
        assert!(db
            .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .is_err());
    }

    #[test]
    fn cancelling_before_permit_leaves_no_effect() {
        let mut db = database();
        let key = session(&db);
        db.execute("UPDATE warmup_tasks SET state='cancelling' WHERE id=1", [])
            .unwrap();
        assert!(arm(&mut db, 1, &key, "first", 0).is_err());
        assert_eq!(progress(&db, 1).unwrap(), (0, false));
        assert_eq!(
            settle(&db, 1, "cancelled", "cancel").unwrap().0,
            "cancelled"
        );
    }

    #[test]
    fn retry_of_clone_parent_preserves_its_existing_child() {
        let mut db = database();
        let parent = session(&db);
        let config = json!({"script":"delete_reel","platform":"instagram","max_views":0});
        let packages = vec!["fixture.clone".into()];
        let stop = CancellationToken::new();
        expand(&mut db, 1, &parent, &config, &packages, &stop).unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=2", [])
            .unwrap();
        let key: String = db
            .query_row("SELECT token FROM activity_session WHERE task=2", [], |r| {
                r.get(0)
            })
            .unwrap();
        arm(&mut db, 2, &key, "reel-a", 0).unwrap();
        recover(&mut db, &[1]).unwrap();
        db.execute_batch(
            "UPDATE warmup_tasks SET state='failed' WHERE id=1;
            UPDATE warmup_tasks SET state='pending' WHERE id=1;
            UPDATE warmup_tasks SET state='running' WHERE id=1;",
        )
        .unwrap();
        expand(&mut db, 1, &parent, &config, &packages, &stop).unwrap();
        let count: i64 = db
            .query_row("SELECT count(*) FROM warmup_tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
        let state: String = db
            .query_row("SELECT state FROM warmup_tasks WHERE id=2", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(state, "uncertain");
    }
}
