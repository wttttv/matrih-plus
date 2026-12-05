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
        "CREATE TABLE IF NOT EXISTS comment_action(
            task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            post TEXT NOT NULL, comment TEXT NOT NULL, operation TEXT NOT NULL CHECK(operation IN ('like','reply')),
            session TEXT NOT NULL, permit TEXT NOT NULL UNIQUE, line INTEGER NOT NULL,
            outcome TEXT NOT NULL CHECK(outcome IN ('armed','confirmed','not_tapped','operator_confirmed','unresolved')),
            PRIMARY KEY(task,post,comment,operation)
         );
         CREATE UNIQUE INDEX IF NOT EXISTS comment_action_one_pending ON comment_action(task) WHERE outcome='armed';
         CREATE TABLE IF NOT EXISTS comment_action_scope(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            owner TEXT NOT NULL, package TEXT NOT NULL, android_user TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS comment_action_target(
            task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            line INTEGER NOT NULL, post TEXT NOT NULL, comment TEXT NOT NULL,
            observed_like INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(task,line)
         );
         CREATE TABLE IF NOT EXISTS comment_action_clone(
            parent INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            package TEXT NOT NULL, child INTEGER NOT NULL, PRIMARY KEY(parent,package)
         );
         DROP TRIGGER IF EXISTS comment_action_no_retry;
         CREATE TRIGGER IF NOT EXISTS comment_action_no_unsafe_retry BEFORE UPDATE OF state ON warmup_tasks
           WHEN NEW.state='pending' AND EXISTS(SELECT 1 FROM comment_action WHERE task=OLD.id
               AND (outcome IN ('armed','operator_confirmed','unresolved') OR
                    (OLD.state NOT IN ('failed','cancelled','pending') AND outcome='confirmed')))
           BEGIN SELECT RAISE(ABORT,'Action has already been taken with a comment'); END;
         CREATE TRIGGER IF NOT EXISTS comment_action_no_delete BEFORE DELETE ON warmup_tasks
           WHEN EXISTS(SELECT 1 FROM comment_action WHERE task=OLD.id AND outcome='armed')
           BEGIN SELECT RAISE(ABORT,'Discuss unconfirmed action with comment first'); END;"
    ).map_err(error)
}

pub(super) fn expand(
    db: &mut Connection,
    id: i64,
    session: &str,
    template: &Value,
    packages: &[String],
    stop: &CancellationToken,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for package in packages {
        if stop.is_cancelled() {
            break;
        }
        let mut config = template.clone();
        config["package"] = json!(package);
        let mut insert = || -> rusqlite::Result<()> {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let added = tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due,message)
                 SELECT t.serial,?1,t.due,'child task' FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                 WHERE t.id=?2 AND s.token=?3 AND t.state='running'
                   AND NOT EXISTS(SELECT 1 FROM comment_action_clone WHERE parent=?2 AND package=?4)",
                params![config.to_string(),id,session,package],
            )?;
            if added == 1 {
                tx.execute(
                    "INSERT INTO comment_action_clone VALUES (?,?,?)",
                    params![id, package, tx.last_insert_rowid()],
                )?;
            }
            tx.commit()
        };
        if let Err(detail) = insert() {
            errors.push(format!("{package}: {detail}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Not created for packages: {}",
            errors.join(", ")
        ))
    }
}

fn operation_label(operation: &str) -> &'static str {
    if operation == "like" {
        "Like"
    } else {
        "Answer"
    }
}

#[derive(Default)]
pub(super) struct Resume {
    pub(super) comment: Option<String>,
    pub(super) liked: bool,
    pub(super) replied: bool,
}
pub(super) fn resume(db: &Connection, id: i64, line: i64, post: &str) -> Result<Resume, String> {
    let selection = db
        .query_row(
            "SELECT post,comment,observed_like FROM comment_action_target WHERE task=? AND line=?",
            params![id, line],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()
        .map_err(error)?;
    let mut prior = Resume::default();
    if let Some((selected_post, comment, liked)) = selection {
        if selected_post != post {
            return Err(format!(
                "{line} link · The previous goal cannot be safely continued"
            ));
        }
        prior.comment = Some(comment);
        prior.liked = liked;
    }
    let mut query = db
        .prepare(
            "SELECT post,comment,operation,outcome FROM comment_action
        WHERE task=?1 AND (line=?2 OR (post=?3 AND comment=?4)) AND outcome<>'not_tapped'",
        )
        .map_err(error)?;
    let mut rows = query
        .query(params![id, line, post, prior.comment.as_deref()])
        .map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let old_post: String = row.get(0).map_err(error)?;
        let comment: String = row.get(1).map_err(error)?;
        let operation: String = row.get(2).map_err(error)?;
        let outcome: String = row.get(3).map_err(error)?;
        if old_post != post
            || prior
                .comment
                .as_ref()
                .is_some_and(|first| *first != comment)
            || outcome != "confirmed"
        {
            return Err(format!(
                "{line} link · The previous goal cannot be safely continued"
            ));
        }
        prior.comment = Some(comment);
        if operation == "like" {
            prior.liked = true;
        } else {
            prior.replied = true;
        }
    }
    Ok(prior)
}

pub(super) fn bind_scope(
    db: &Connection,
    task: i64,
    session: &str,
    owner: &str,
    package: &str,
    user: Option<&str>,
) -> Result<(), String> {
    let changed=db.execute(
        "INSERT INTO comment_action_scope(task,owner,package,android_user)
         SELECT t.id,?3,?4,?5 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
         WHERE t.id=?1 AND s.token=?2 AND t.state='running' AND json_extract(t.config,'$.script')='boost_comment'
           AND (EXISTS(SELECT 1 FROM comment_action_scope WHERE task=?1) OR NOT(
               EXISTS(SELECT 1 FROM comment_action_target WHERE task=?1) OR
               EXISTS(SELECT 1 FROM comment_action WHERE task=?1)))
         ON CONFLICT(task) DO UPDATE SET owner=excluded.owner
         WHERE comment_action_scope.owner=excluded.owner AND comment_action_scope.package=excluded.package
           AND comment_action_scope.android_user=excluded.android_user",
        params![task,session,owner,package,user.unwrap_or("")],
    ).map_err(error)?;
    if changed == 1 {
        Ok(())
    } else {
        Err("An Android account or work profile is different from a previous attempt".into())
    }
}

pub(super) fn bind(
    db: &Connection,
    id: i64,
    session: &str,
    line: i64,
    post: &str,
    comment: &str,
    liked: bool,
) -> Result<(), String> {
    let n=db.execute(
        "INSERT INTO comment_action_target(task,line,post,comment,observed_like)
         SELECT t.id,?3,?4,?5,?6 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
         WHERE t.id=?1 AND s.token=?2 AND t.state='running' AND json_extract(t.config,'$.script')='boost_comment'
         ON CONFLICT(task,line) DO UPDATE SET observed_like=max(comment_action_target.observed_like,excluded.observed_like)
         WHERE comment_action_target.post=excluded.post AND comment_action_target.comment=excluded.comment",
        params![id,session,line,post,comment,liked]
    ).map_err(error)?;
    if n == 1 {
        Ok(())
    } else {
        Err("The confirmed goal has changed or the task has been stopped".into())
    }
}

pub(super) fn arm(
    db: &mut Connection,
    id: i64,
    session: &str,
    line: i64,
    post: &str,
    comment: &str,
    operation: &str,
) -> Result<Option<String>, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let active = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
         WHERE t.id=?1 AND s.token=?2 AND t.state='running'
           AND json_extract(t.config,'$.script')='boost_comment')",
            params![id, session],
            |row| row.get::<_, bool>(0),
        )
        .map_err(error)?;
    if !active {
        return Err("Action halted".into());
    }
    bind(&tx, id, session, line, post, comment, false)?;
    if tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM comment_action WHERE task=?1 AND line=?2
        AND outcome<>'not_tapped' AND (post<>?3 OR comment<>?4))",
            params![id, line, post, comment],
            |r| r.get::<_, bool>(0),
        )
        .map_err(error)?
    {
        return Err("The comment changed between the actions of a single link".into());
    }
    let permit = uuid::Uuid::new_v4().to_string();
    let changed = tx.execute(
        "INSERT INTO comment_action(task,post,comment,operation,session,permit,line,outcome) VALUES(?,?,?,?,?,?,?,'armed')
         ON CONFLICT(task,post,comment,operation) DO UPDATE
         SET session=excluded.session,permit=excluded.permit,line=excluded.line,outcome='armed'
         WHERE comment_action.outcome='not_tapped'
           AND (comment_action.session<>excluded.session OR comment_action.line<>excluded.line)",
        params![id,post,comment,operation,session,permit,line]
    ).map_err(error)?;
    if changed == 0 {
        return Ok(None);
    }
    activity::task_message(
        &tx,
        id,
        session,
        &format!(
            "Reference {line} · {} · Admission is recorded for {comment}",
            operation_label(operation)
        ),
    )?;
    tx.commit().map_err(error)?;
    Ok(Some(permit))
}

pub(super) fn finish(
    db: &mut Connection,
    id: i64,
    session: &str,
    permit: &str,
    outcome: &str,
) -> Result<(), String> {
    let (saved, label) = match outcome {
        "confirmed" => ("confirmed", "Confirmed"),
        "not_tapped" => ("not_tapped", "Purpose changed before action"),
        "uncertain" => ("armed", "Action unconfirmed"),
        _ => return Err("Incorrect result of action".into()),
    };
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let (line, operation) = tx.query_row(
        "UPDATE comment_action SET outcome=?4 WHERE task=?1 AND session=?2 AND permit=?3 AND outcome='armed'
         AND EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
                    WHERE t.id=?1 AND s.token=?2 AND t.state IN ('running','cancelling')) RETURNING line,operation",
        params![id,session,permit,saved], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))
    ).optional().map_err(error)?.ok_or("This attempt has already been closed")?;
    activity::task_message(
        &tx,
        id,
        session,
        &format!("Reference {line} · {} · {label}", operation_label(&operation)),
    )?;
    tx.commit().map_err(error)
}

pub(crate) fn settle(
    db: &Connection,
    id: i64,
    state: &str,
    detail: &str,
) -> Result<(String, String), String> {
    if state == "cancelled" {
        db.execute("UPDATE warmup_tasks SET state='cancelled',finished=unixepoch(),message='Parental task stopped'
            WHERE state='pending' AND id IN (SELECT child FROM comment_action_clone WHERE parent=?)",[id]).map_err(error)?;
    }
    let (likes, replies, held) = db.query_row(
        "SELECT count(*) FILTER(WHERE operation='like' AND outcome IN ('confirmed','operator_confirmed')),
                count(*) FILTER(WHERE operation='reply' AND outcome IN ('confirmed','operator_confirmed')),
                coalesce(max(outcome='armed'),0) FROM comment_action WHERE task=?",
        [id],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?,row.get::<_,bool>(2)?))
    ).map_err(error)?;
    let summary = format!("Confirmed likes: {likes}, replies: {replies}. {detail}");
    Ok(if held {
        (
            "uncertain".into(),
            format!("Not confirmed. {summary}"),
        )
    } else if detail == "expanded to child tasks" {
        (state.into(), detail.into())
    } else {
        (state.into(), summary)
    })
}

pub(crate) fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    let ids = {
        let mut query = tx.prepare(
            "SELECT t.id,t.state FROM warmup_tasks t WHERE t.id NOT IN (SELECT value FROM json_each(?1))
             AND ((t.state NOT IN ('uncertain') AND EXISTS(SELECT 1 FROM comment_action WHERE task=t.id AND outcome='armed'))
               OR (t.state IN ('running','cancelling') AND
                   (EXISTS(SELECT 1 FROM comment_action WHERE task=t.id)
                     OR EXISTS(SELECT 1 FROM comment_action_target WHERE task=t.id)
                     OR EXISTS(SELECT 1 FROM comment_action_clone WHERE parent=t.id))))"
        ).map_err(error)?;
        let rows = query
            .query_map([json!(active).to_string()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(error)?
    };
    for (id, prior) in ids {
        let state = if prior == "cancelling" {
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
            "INSERT INTO warmup_task_log(task_id,message) VALUES(?,?)",
            params![id, detail],
        )
        .map_err(error)?;
    }
    tx.commit().map_err(error)
}

#[tauri::command]
pub async fn resolve_boost_comment(
    app: AppHandle,
    id: i64,
    token: String,
    confirmed: bool,
) -> Result<(), String> {
    library(app.clone(),move |lib| {
        let tx = lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error)?;
        let outcome = if confirmed { "operator_confirmed" } else { "unresolved" };
        let (line,operation) = tx.query_row(
            "UPDATE comment_action SET outcome=?3 WHERE task=?1 AND permit=?2 AND outcome='armed'
               AND EXISTS(SELECT 1 FROM warmup_tasks WHERE id=?1 AND state='uncertain') RETURNING line,operation",
            params![id,token,outcome],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?))
        ).optional().map_err(error)?.ok_or("The result is already taken apart")?;
        let detail = if confirmed { "Manually confirmed. Round completed after failure." } else { "Round closed without confirmation." };
        let (_,summary) = settle(&tx,id,"failed",detail)?;
        tx.execute("UPDATE warmup_tasks SET state='failed',message=?2 WHERE id=?1", params![id,summary]).map_err(error)?;
        tx.execute("INSERT INTO warmup_task_log(task_id,message) VALUES(?,?)",
            params![id,format!("Reference {line} · {} · {detail}",operation_label(&operation))]).map_err(error)?;
        tx.commit().map_err(error)
    }).await?;
    let _ = app.emit("reload_tasks", ());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(db: &Connection) {
        crate::warmup::queue::initialize(db).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(1,'fixture','{\"script\":\"boost_comment\"}',0,'running')",[]).unwrap();
        db.execute(
            "INSERT OR REPLACE INTO activity_session(task,token) VALUES(1,'round')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn each_effect_is_independent_and_an_armed_reply_blocks_retry() {
        let path = std::env::temp_dir().join(format!(
            "matrih-selected-comments-{}.sqlite3",
            uuid::Uuid::new_v4()
        ));
        let mut db = Connection::open(&path).unwrap();
        fixture(&db);
        let like = arm(&mut db, 1, "round", 1, "postA", "id_1", "like")
            .unwrap()
            .unwrap();
        finish(&mut db, 1, "round", &like, "confirmed").unwrap();
        assert_eq!(
            arm(&mut db, 1, "round", 2, "postA", "id_1", "like").unwrap(),
            None
        );
        let reply = arm(&mut db, 1, "round", 1, "postA", "id_1", "reply")
            .unwrap()
            .unwrap();
        assert!(arm(&mut db, 1, "round", 2, "postA", "id_2", "like").is_err());
        drop(db);
        let mut db = Connection::open(&path).unwrap();
        recover(&mut db, &[]).unwrap();
        let (state, message): (String, String) = db
            .query_row(
                "SELECT state,message FROM warmup_tasks WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "uncertain");
        assert!(message.contains("Confirmed likes: 1, replies: 0."));
        assert!(finish(&mut db, 1, "round", &reply, "confirmed").is_err());
        assert!(db
            .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .is_err());
        assert!(db
            .execute("DELETE FROM warmup_tasks WHERE id=1", [])
            .is_err());
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_current_account_retry_cannot_continue_under_another_owner() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db);
        bind_scope(&db, 1, "round", "alice", "fixture.package", Some("10")).unwrap();
        bind(&db, 1, "round", 1, "PostA", "42", true).unwrap();
        recover(&mut db, &[]).unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE activity_session SET token='retry' WHERE task=1", [])
            .unwrap();
        assert!(bind_scope(&db, 1, "retry", "bob", "fixture.package", Some("10")).is_err());
        assert!(bind_scope(&db, 1, "retry", "alice", "fixture.package", Some("12")).is_err());
        bind_scope(&db, 1, "retry", "alice", "fixture.package", Some("10")).unwrap();
        assert!(resume(&db, 1, 1, "PostA").unwrap().liked);
    }

    #[test]
    fn observed_like_and_top_identity_survive_an_interruption_without_an_effect() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db);
        bind(&db, 1, "round", 1, "PostA", "42", false).unwrap();
        bind(&db, 1, "round", 1, "PostA", "42", true).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM comment_action", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        recover(&mut db, &[]).unwrap();
        db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE activity_session SET token='retry' WHERE task=1", [])
            .unwrap();
        let prior = resume(&db, 1, 1, "PostA").unwrap();
        assert_eq!(prior.comment.as_deref(), Some("42"));
        assert!(prior.liked && !prior.replied);
        assert!(arm(&mut db, 1, "retry", 1, "PostA", "99", "reply").is_err());
        assert!(arm(&mut db, 1, "retry", 1, "PostA", "42", "reply")
            .unwrap()
            .is_some());
    }

    #[test]
    fn retries_before_the_second_permit_keep_the_original_top_comment() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db);
        let token = arm(&mut db, 1, "round", 1, "PostA", "42", "like")
            .unwrap()
            .unwrap();
        finish(&mut db, 1, "round", &token, "confirmed").unwrap();
        assert!(arm(&mut db, 1, "round", 1, "PostA", "99", "reply").is_err());
        recover(&mut db, &[]).unwrap();
        let prior = resume(&db, 1, 1, "PostA").unwrap();
        assert_eq!(prior.comment.as_deref(), Some("42"));
        assert!(prior.liked && !prior.replied);
        assert!(resume(&db, 1, 1, "PostB").is_err());
        db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE activity_session SET token='retry' WHERE task=1", [])
            .unwrap();
        assert!(arm(&mut db, 1, "retry", 1, "PostA", "42", "like")
            .unwrap()
            .is_none());
        let reply = arm(&mut db, 1, "retry", 1, "PostA", "42", "reply")
            .unwrap()
            .unwrap();
        assert_ne!(reply, token);
    }

    #[test]
    fn not_tapped_can_retry_and_clone_expansion_is_idempotent() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db);
        let token = arm(&mut db, 1, "round", 1, "postA", "id_1", "reply")
            .unwrap()
            .unwrap();
        finish(&mut db, 1, "round", &token, "not_tapped").unwrap();
        assert!(arm(&mut db, 1, "round", 1, "postA", "id_1", "reply")
            .unwrap()
            .is_none());
        let alternate = arm(&mut db, 1, "round", 2, "postA", "id_1", "reply")
            .unwrap()
            .unwrap();
        finish(&mut db, 1, "round", &alternate, "not_tapped").unwrap();
        let stop = CancellationToken::new();
        let packages = vec!["fixture.clone".into()];
        expand(
            &mut db,
            1,
            "round",
            &json!({"script":"boost_comment","boost_android_user":"10"}),
            &packages,
            &stop,
        )
        .unwrap();
        db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE activity_session SET token='new' WHERE task=1", [])
            .unwrap();
        expand(
            &mut db,
            1,
            "new",
            &json!({"script":"boost_comment","boost_android_user":"10"}),
            &packages,
            &stop,
        )
        .unwrap();
        let child_count: i64 = db
            .query_row("SELECT count(*) FROM warmup_tasks WHERE id<>1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(child_count, 1);
        let retry = arm(&mut db, 1, "new", 1, "postA", "id_1", "reply")
            .unwrap()
            .unwrap();
        assert_ne!(retry, token);
        assert!(finish(&mut db, 1, "round", &token, "confirmed").is_err());
    }
}
