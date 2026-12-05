use super::{err, json, params, Connection, OptionalExtension, StepAction, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS super_marketing_step (
        parent INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        step_key TEXT NOT NULL,
        task INTEGER NOT NULL UNIQUE REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        parent_session TEXT NOT NULL,
        PRIMARY KEY(parent,step_key)
    );",
    )
    .map_err(err)
}

#[derive(Clone, Serialize)]
pub(super) struct Key {
    pub target_index: usize,
    pub repeat: usize,
    pub post: Option<String>,
    pub action: StepAction,
}

pub(super) enum Work {
    Recorded {
        status: String,
        detail: String,
    },
    Run {
        task: i64,
        session: String,
        config: Value,
    },
}

pub(super) fn snapshot(db: &Connection, parent: i64, key: &Key) -> Result<Option<Value>, String> {
    let key = serde_json::to_string(key).map_err(err)?;
    let raw = db
        .query_row(
            "SELECT t.config FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task
        WHERE s.parent=? AND s.step_key=?",
            params![parent, key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    raw.map(|raw| serde_json::from_str(&raw).map_err(err))
        .transpose()
}

pub(super) fn parent_active(db: &Connection, parent: i64, session: &str) -> Result<(), String> {
    let active = db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks p JOIN activity_session s ON s.task=p.id
        WHERE p.id=? AND s.token=? AND p.state='running' AND json_extract(p.config,'$.script')='super_marketing')",
        params![parent, session], |row| row.get::<_, bool>(0)).map_err(err)?;
    if active {
        Ok(())
    } else {
        Err("Campaign halted or session changed".into())
    }
}

pub(super) fn guard_parent(db: &Connection, task: i64) -> Result<(), String> {
    let parent = db
        .query_row(
            "SELECT parent,parent_session FROM super_marketing_step WHERE task=?",
            [task],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(err)?;
    let (parent, session) = parent.ok_or("Campaign parent not found")?;
    parent_active(db, parent, &session)
}

pub(super) fn begin(
    db: &mut Connection,
    parent: i64,
    session: &str,
    key: &Key,
    serial: &str,
    mut config: Value,
    verify: bool,
) -> Result<Work, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    parent_active(&tx, parent, session)?;
    let key = serde_json::to_string(key).map_err(err)?;
    let existing = tx
        .query_row(
            "SELECT s.task,t.state,t.message,t.config FROM super_marketing_step s
        JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=? AND s.step_key=?",
            params![parent, key],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let task = if let Some((task, status, detail, stored)) = existing {
        if status == "completed"
            || (verify && status != "uncertain")
            || (!verify && status == "uncertain")
        {
            return Ok(Work::Recorded { status, detail });
        }
        if !matches!(status.as_str(), "uncertain" | "failed" | "cancelled") {
            return Err("This step is already under way".into());
        }
        config = serde_json::from_str(&stored).map_err(err)?;
        tx.execute("UPDATE warmup_tasks SET state='running',message='running',started=unixepoch(),finished=NULL WHERE id=?",
            [task]).map_err(err)?;
        tx.execute(
            "UPDATE super_marketing_step SET parent_session=? WHERE task=?",
            params![session, task],
        )
        .map_err(err)?;
        task
    } else {
        if verify {
            return Ok(Work::Recorded {
                status: "pending".into(),
                detail: "The step hasn't started yet".into(),
            });
        }
        config["super_marketing_parent"] = json!(parent);
        tx.execute(
            "INSERT INTO warmup_tasks(serial,config,due,state,message,started)
            VALUES(?,?,unixepoch(),'running','running',unixepoch())",
            params![serial, config.to_string()],
        )
        .map_err(err)?;
        let task = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO super_marketing_step(parent,step_key,task,parent_session) VALUES(?,?,?,?)",
            params![parent, key, task, session],
        )
        .map_err(err)?;
        task
    };
    let token = tx.query_row("UPDATE activity_session SET token=lower(hex(randomblob(16))) WHERE task=? RETURNING token",
        [task], |row| row.get::<_, String>(0)).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Work::Run {
        task,
        session: token,
        config,
    })
}

pub(super) fn finish(
    db: &mut Connection,
    parent: i64,
    task: i64,
    session: &str,
    settle: impl FnOnce(&Connection, i64) -> Result<(String, String), String>,
) -> Result<(String, String), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let current = tx.query_row("SELECT EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks w ON w.id=s.task
        JOIN activity_session a ON a.task=s.task WHERE s.parent=? AND s.task=? AND a.token=? AND w.state='running')",
        params![parent, task, session], |row| row.get::<_, bool>(0)).map_err(err)?;
    if !current {
        return Err("Step session changed".into());
    }
    let (state, note) = settle(&tx, task)?;
    tx.execute(
        "UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",
        params![state, note, task],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok((state, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_step_keeps_snapshot_and_requires_a_new_verification_session() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute(
            "INSERT INTO warmup_tasks(serial,config,due,state) VALUES('A',?,1,'running')",
            [json!({"script":"super_marketing"}).to_string()],
        )
        .unwrap();
        let parent = db.last_insert_rowid();
        let first = db
            .query_row(
                "SELECT token FROM activity_session WHERE task=?",
                [parent],
                |row| row.get::<_, String>(0),
            )
            .unwrap();
        let key = Key {
            target_index: 0,
            repeat: 0,
            post: None,
            action: StepAction::Follow,
        };
        let original = json!({"script":"follow","snapshot":"original"});
        let Work::Run { task, session, .. } =
            begin(&mut db, parent, &first, &key, "A", original.clone(), false).unwrap()
        else {
            panic!("initial step not started");
        };
        assert!(guard_parent(&db, task).is_ok());
        finish(&mut db, parent, task, &session, |_, _| {
            Ok(("uncertain".into(), "held".into()))
        })
        .unwrap();
        assert!(
            matches!(begin(&mut db, parent, &first, &key, "A", original, false).unwrap(), Work::Recorded { status, .. } if status == "uncertain")
        );
        db.execute(
            "UPDATE warmup_tasks SET state='cancelling' WHERE id=?",
            [parent],
        )
        .unwrap();
        assert!(guard_parent(&db, task).is_err());
        db.execute(
            "UPDATE warmup_tasks SET state='running' WHERE id=?",
            [parent],
        )
        .unwrap();
        db.execute(
            "UPDATE activity_session SET token='new-parent-session' WHERE task=?",
            [parent],
        )
        .unwrap();
        assert!(guard_parent(&db, task).is_err());
        let Work::Run {
            task: resumed,
            session: second,
            config,
        } = begin(
            &mut db,
            parent,
            "new-parent-session",
            &key,
            "B",
            json!({"script":"unfollow","snapshot":"modified"}),
            true,
        )
        .unwrap()
        else {
            panic!("verification step not started");
        };
        assert_eq!(resumed, task);
        assert_ne!(second, session);
        assert_eq!(config["snapshot"], "original");
        assert!(finish(&mut db, parent, task, &session, |_, _| unreachable!()).is_err());
        finish(&mut db, parent, task, &second, |_, _| {
            Ok(("completed".into(), "verified".into()))
        })
        .unwrap();
        assert!(
            matches!(begin(&mut db, parent, "new-parent-session", &key, "A", json!({}), false).unwrap(),
            Work::Recorded { status, detail } if status == "completed" && detail == "verified")
        );
    }
}
