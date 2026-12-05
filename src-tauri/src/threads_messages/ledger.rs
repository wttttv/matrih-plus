use crate::{activity, materials::library};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

fn error(value: impl std::fmt::Display) -> String {
    value.to_string()
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS threads_dm_scope(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            owner TEXT NOT NULL, package TEXT NOT NULL, android_user TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS threads_dm_delivery(
            batch TEXT NOT NULL, delivery_owner TEXT NOT NULL, recipient TEXT NOT NULL, task INTEGER NOT NULL,
            session TEXT NOT NULL, permit TEXT NOT NULL UNIQUE, state TEXT NOT NULL
                CHECK(state IN ('armed','confirmed','not_tapped','operator_confirmed','unresolved')),
            PRIMARY KEY(batch,delivery_owner,recipient)
         );
         CREATE INDEX IF NOT EXISTS threads_dm_task_delivery ON threads_dm_delivery(task);
         CREATE UNIQUE INDEX IF NOT EXISTS threads_dm_one_open ON threads_dm_delivery(task) WHERE state='armed';
         CREATE TABLE IF NOT EXISTS threads_dm_clone(
            parent INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            package TEXT NOT NULL, child INTEGER NOT NULL, PRIMARY KEY(parent,package)
         );
         CREATE TRIGGER IF NOT EXISTS threads_dm_retry_guard BEFORE UPDATE OF state ON warmup_tasks
            WHEN NEW.state='pending' AND EXISTS(SELECT 1 FROM threads_dm_delivery
                WHERE task=OLD.id AND (state IN ('armed','operator_confirmed','unresolved')
                        OR (OLD.state NOT IN ('failed','cancelled','pending') AND state='confirmed')))
            BEGIN SELECT RAISE(ABORT,'First, disassemble the result of a personal message'); END;
         CREATE TRIGGER IF NOT EXISTS threads_dm_delete_guard BEFORE DELETE ON warmup_tasks
            WHEN EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=OLD.id AND state='armed')
            BEGIN SELECT RAISE(ABORT,'First, disassemble the result of a personal message'); END;
         CREATE TRIGGER IF NOT EXISTS threads_dm_cleanup AFTER DELETE ON warmup_tasks
            WHEN json_valid(OLD.config) AND json_extract(OLD.config,'$.script')='message'
            BEGIN DELETE FROM threads_dm_delivery WHERE batch=coalesce(json_extract(OLD.config,'$.dm_batch'),'legacy:' || OLD.id)
               AND NOT EXISTS(SELECT 1 FROM warmup_tasks t WHERE
                  coalesce(json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.dm_batch'),'legacy:' || t.id)
                    =threads_dm_delivery.batch); END;"
    ).map_err(error)
}

pub(super) fn bind(
    db: &Connection,
    id: i64,
    session: &str,
    owner: &str,
    package: &str,
    user: Option<&str>,
) -> Result<(), String> {
    let count=db.execute(
        "INSERT INTO threads_dm_scope(task,owner,package,android_user)
         SELECT t.id,?3,?4,?5 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
         WHERE t.id=?1 AND s.token=?2 AND t.state='running' AND json_extract(t.config,'$.script')='message'
         ON CONFLICT(task) DO UPDATE SET owner=excluded.owner WHERE threads_dm_scope.owner=excluded.owner
            AND threads_dm_scope.package=excluded.package AND threads_dm_scope.android_user=excluded.android_user",
        params![id,session,owner,package,user.unwrap_or("")],
    ).map_err(error)?;
    if count == 1 {
        Ok(())
    } else {
        Err("Your Android account, package, or profile has changed since a previous attempt".into())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Admission {
    Granted(String),
    Sent,
    Held,
    Skipped,
}
impl Admission {
    pub(super) fn wire(self) -> String {
        match self {
            Self::Granted(value) => value,
            Self::Sent => "already_sent".into(),
            Self::Held => "held".into(),
            Self::Skipped => "not_tapped".into(),
        }
    }
}

pub(super) fn prior(
    db: &Connection,
    batch: &str,
    delivery_owner: &str,
    recipient: &str,
) -> Result<Option<Admission>, String> {
    let old:Option<String>=db.query_row("SELECT state FROM threads_dm_delivery WHERE batch=? AND delivery_owner=? AND recipient=?",
        params![batch,delivery_owner,recipient],|row|row.get(0)).optional().map_err(error)?;
    Ok(match old.as_deref() {
        Some("confirmed" | "operator_confirmed") => Some(Admission::Sent),
        Some("armed" | "unresolved") => Some(Admission::Held),
        _ => None,
    })
}

pub(super) fn arm(
    db: &mut Connection,
    id: i64,
    session: &str,
    batch: &str,
    owner: &str,
    delivery_owner: &str,
    recipient: &str,
) -> Result<Admission, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let active:bool=tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
            JOIN threads_dm_scope d ON d.task=t.id
            WHERE t.id=?1 AND s.token=?2 AND t.state='running' AND d.owner=?3
              AND json_extract(t.config,'$.script')='message'
              AND coalesce(json_extract(t.config,'$.dm_batch'), 'legacy:' || t.id)=?4
              AND CASE WHEN json_extract(t.config,'$.dm_per_sender')=1 THEN d.owner ELSE '' END=?5)",
        params![id,session,owner,batch,delivery_owner],|row|row.get(0)).map_err(error)?;
    if !active {
        return Err("The task is closed or the sender has changed".into());
    }
    if let Some(outcome) = prior(&tx, batch, delivery_owner, recipient)? {
        return Ok(outcome);
    }
    let permit = uuid::Uuid::new_v4().to_string();
    let count=tx.execute(
        "INSERT INTO threads_dm_delivery(batch,delivery_owner,recipient,task,session,permit,state)
         VALUES(?,?,?,?,?,?,'armed')
         ON CONFLICT(batch,delivery_owner,recipient) DO UPDATE SET task=excluded.task,session=excluded.session,
            permit=excluded.permit,state='armed'
         WHERE threads_dm_delivery.state='not_tapped' AND
            (threads_dm_delivery.task<>excluded.task OR threads_dm_delivery.session<>excluded.session)",
         params![batch,delivery_owner,recipient,id,session,permit]).map_err(error)?;
    if count == 0 {
        return Ok(Admission::Skipped);
    }
    activity::task_message(
        &tx,
        id,
        session,
        &format!("@{recipient} • Admission to delivery retained"),
    )?;
    tx.commit().map_err(error)?;
    Ok(Admission::Granted(permit))
}

fn activity_success(db: &Connection, id: i64, recipient: &str) -> Result<(), String> {
    db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
        SELECT coalesce((SELECT physical FROM profile_task_devices WHERE task=t.id),t.serial),
            'threads','message',?2,t.id,'message','success' FROM warmup_tasks t WHERE t.id=?1",
        params![id,json!({"target_username":recipient}).to_string()]).map_err(error)?;
    Ok(())
}

pub(super) fn finish(
    db: &mut Connection,
    id: i64,
    session: &str,
    permit: &str,
    outcome: &str,
) -> Result<(), String> {
    let (next, label) = match outcome {
        "confirmed" => ("confirmed", "Delivery confirmed"),
        "not_tapped" => ("not_tapped", "Sending cancelled before pressing"),
        "uncertain" => ("armed", "Sending result unconfirmed"),
        _ => return Err("Unknown outcome of sending Threads".into()),
    };
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let recipient:String=tx.query_row(
        "UPDATE threads_dm_delivery SET state=?4 WHERE task=?1 AND session=?2 AND permit=?3 AND state='armed'
          AND EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                      WHERE t.id=?1 AND s.token=?2 AND t.state IN ('running','cancelling')) RETURNING recipient",
        params![id,session,permit,next],|row|row.get(0)).optional().map_err(error)?.ok_or("This attempt has already been closed")?;
    activity::task_message(&tx, id, session, &format!("@{recipient} · {label}"))?;
    if next == "confirmed" {
        activity_success(&tx, id, &recipient)?;
    }
    tx.commit().map_err(error)
}

pub(super) fn expand(
    db: &mut Connection,
    id: i64,
    session: &str,
    config: &Value,
    packages: &[String],
    stop: &CancellationToken,
) -> Result<(), String> {
    let mut failed = Vec::new();
    for package in packages {
        if stop.is_cancelled() {
            break;
        }
        let mut child = config.clone();
        child["package"] = json!(package);
        let mut insert = || -> rusqlite::Result<()> {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let n=tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due,message)
                 SELECT t.serial,?1,t.due,'child task' FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                 WHERE t.id=?2 AND s.token=?3 AND t.state='running'
                   AND NOT EXISTS(SELECT 1 FROM threads_dm_clone WHERE parent=?2 AND package=?4)",
                 params![child.to_string(),id,session,package])?;
            if n == 1 {
                tx.execute(
                    "INSERT INTO threads_dm_clone VALUES(?,?,?)",
                    params![id, package, tx.last_insert_rowid()],
                )?;
            }
            tx.commit()
        };
        if let Err(detail) = insert() {
            failed.push(format!("{package}: {detail}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Not created for packages: {}",
            failed.join(", ")
        ))
    }
}

fn all_sent(db: &Connection, id: i64) -> Result<bool, String> {
    let task=db.query_row(
        "SELECT t.config,s.owner,p.script_config FROM warmup_tasks t
         JOIN threads_dm_scope s ON s.task=t.id LEFT JOIN api_task_params p ON p.task_id=t.id WHERE t.id=?",
        [id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).optional().map_err(error)?;
    let Some((config, owner, snapshot)) = task else {
        return Ok(false);
    };
    let Ok(mut config) = serde_json::from_str::<Value>(&config) else {
        return Ok(false);
    };
    if let Some(snapshot)=snapshot.and_then(|raw|serde_json::from_str(&raw).ok()) {
        super::restore_snapshot(&mut config,snapshot);
    }
    let Ok(input) = super::Input::read(&config) else {
        return Ok(false);
    };
    let legacy = format!("legacy:{id}");
    let batch = config["dm_batch"].as_str().unwrap_or(&legacy);
    let key = if config["dm_per_sender"] == true {
        owner.as_str()
    } else {
        ""
    };
    for recipient in &input.recipients {
        if prior(db, batch, key, recipient)? != Some(Admission::Sent) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn settle(
    db: &Connection,
    id: i64,
    state: &str,
    detail: &str,
) -> Result<(String, String), String> {
    if state == "cancelled" {
        db.execute("UPDATE warmup_tasks SET state='cancelled',finished=unixepoch(),message='Parental task stopped'
            WHERE state='pending' AND id IN (SELECT child FROM threads_dm_clone WHERE parent=?)",[id]).map_err(error)?;
    }
    let (sent,held): (i64,bool)=db.query_row(
        "SELECT count(*) FILTER(WHERE state IN ('confirmed','operator_confirmed')),coalesce(max(state='armed'),0)
         FROM threads_dm_delivery WHERE task=?",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
    Ok(if held {
        (
            "uncertain".into(),
            format!("Confirmed reports: {sent} .{detail}"),
        )
    } else if matches!(state, "failed" | "cancelled" | "running") && all_sent(db, id)? {
        (
            "completed".into(),
            format!("Confirmed reports: {sent}. Confirmed."),
        )
    } else if detail == "expanded to child tasks" {
        (state.into(), detail.into())
    } else {
        (
            state.into(),
            format!("Confirmed reports: {sent} .{detail}"),
        )
    })
}

pub(crate) fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let stale = {
        let mut query=tx.prepare(
            "SELECT id,state FROM warmup_tasks t WHERE id NOT IN (SELECT value FROM json_each(?1))
             AND ((state<>'uncertain' AND EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=t.id AND state='armed'))
               OR (state IN ('running','cancelling') AND (EXISTS(SELECT 1 FROM threads_dm_scope WHERE task=t.id)
                    OR EXISTS(SELECT 1 FROM threads_dm_clone WHERE parent=t.id))))"
        ).map_err(error)?;
        let rows = query
            .query_map([json!(active).to_string()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(error)?
    };
    for (id, previous) in stale {
        let base = if previous == "cancelling" {
            "cancelled"
        } else {
            "failed"
        };
        let (state, detail) = settle(
            &tx,
            id,
            base,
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
pub async fn resolve_threads_message(
    app: AppHandle,
    id: i64,
    token: String,
    confirmed: bool,
) -> Result<(), String> {
    library(app.clone(),move |lib|{
        let tx=lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        let next=if confirmed {"operator_confirmed"} else {"unresolved"};
        let recipient:String=tx.query_row(
            "UPDATE threads_dm_delivery SET state=?3 WHERE task=?1 AND permit=?2 AND state='armed'
               AND EXISTS(SELECT 1 FROM warmup_tasks WHERE id=?1 AND state='uncertain') RETURNING recipient",
            params![id,token,next],|row|row.get(0)).optional().map_err(error)?.ok_or("The result is already taken apart")?;
        if confirmed { activity_success(&tx,id,&recipient)?; }
        let detail=if confirmed {"Delivery confirmed manually"} else {"Task closed without sending confirmation"};
        let (state,summary)=settle(&tx,id,"failed",detail)?;
        tx.execute("UPDATE warmup_tasks SET state=?2,message=?3 WHERE id=?1",params![id,state,summary]).map_err(error)?;
        tx.execute("INSERT INTO warmup_task_log(task_id,message) VALUES(?,?)",
            params![id,format!("@{recipient} · {detail}")]).map_err(error)?;
        tx.commit().map_err(error)
    }).await?;
    let _ = app.emit("reload_tasks", ());
    Ok(())
}
