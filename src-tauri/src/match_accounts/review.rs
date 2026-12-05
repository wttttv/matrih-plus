use super::{err, Destination};
use crate::{activity, warmup::assignment::normalized_handle};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use tokio_util::sync::CancellationToken;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS account_match_review(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            token TEXT NOT NULL UNIQUE, phase TEXT NOT NULL, payload TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS account_match_child(
            parent INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            package TEXT NOT NULL, child INTEGER NOT NULL,
            PRIMARY KEY(parent,package)
        );
        CREATE TRIGGER IF NOT EXISTS account_match_invalidate
        AFTER UPDATE OF state ON warmup_tasks WHEN
            NEW.state IN ('failed','cancelled','cancelling') OR (OLD.state='completed' AND NEW.state='pending')
        BEGIN
            UPDATE account_match_review SET phase='stale' WHERE task=NEW.id
              AND (phase IN ('validating','queued') OR phase='ready');
        END;",
    ).map_err(err)
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Account {
    id: i64,
    username: Option<String>,
    serial: Option<String>,
    package: Option<String>,
    android_user: Option<u32>,
    logined: bool,
    status: i64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Proposal {
    handle: String,
    action: String,
    previous: Option<Account>,
}

impl Proposal {
    fn applicable(&self) -> bool {
        matches!(self.action.as_str(), "bind" | "import" | "signed_out")
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Payload {
    target: Destination,
    android_user: u32,
    observed: BTreeSet<String>,
    complete: bool,
    proposals: Vec<Proposal>,
    #[serde(default)]
    selected: BTreeSet<String>,
}

#[derive(Serialize)]
pub struct Review {
    token: String,
    phase: String,
    payload: Payload,
}

fn proposals(
    db: &Connection,
    target: &Destination,
    android_user: u32,
    observed: &BTreeSet<String>,
    complete: bool,
) -> Result<Vec<Proposal>, String> {
    let mut stmt = db.prepare(
        "SELECT a.id,a.username,a.device,a.packagename,b.android_user,a.logined=1,a.status,e.username
           FROM account a LEFT JOIN account_match_binding b
             ON b.account=a.id AND b.serial IS a.device AND b.package IS a.packagename
           LEFT JOIN account_extra_usernames e ON e.account_id=a.id
           WHERE a.platform=? ORDER BY a.id",
    ).map_err(err)?;
    let mut matches = HashMap::<String, Vec<Account>>::new();
    let rows = stmt
        .query_map([target.platform.name()], |row| {
            Ok((
                Account {
                    id: row.get(0)?,
                    username: row.get(1)?,
                    serial: row.get(2)?,
                    package: row.get(3)?,
                    android_user: row.get(4)?,
                    logined: row.get(5)?,
                    status: row.get(6)?,
                },
                row.get::<_, Option<String>>(7)?,
            ))
        })
        .map_err(err)?;
    let mut previous_bindings = HashMap::<i64, Account>::new();
    for row in rows {
        let (account, alternate) = row.map_err(err)?;
        if complete
            && account.status == 0
            && account.logined
            && account.android_user == Some(android_user)
            && account.serial.as_ref() == Some(&target.serial)
            && account.package.as_ref() == Some(&target.package)
        {
            previous_bindings.insert(account.id, account.clone());
        }
        for handle in [account.username.as_deref(), alternate.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(normalized_handle)
        {
            let accounts = matches.entry(handle).or_default();
            if accounts.last().is_none_or(|row| row.id != account.id) {
                accounts.push(account.clone());
            }
        }
    }
    let visible_ids = observed
        .iter()
        .filter_map(|name| matches.get(name))
        .flatten()
        .map(|row| row.id)
        .collect::<BTreeSet<_>>();
    let mut result = observed
        .iter()
        .map(|handle| {
            let (action, previous) = match matches.get(handle).map(Vec::as_slice) {
                None | Some([]) => ("import", None),
                Some([row]) if row.status != 0 => ("paused", Some(row.clone())),
                Some([row]) => ("bind", Some(row.clone())),
                Some(_) => ("conflict", None),
            };
            Proposal {
                handle: handle.clone(),
                action: action.into(),
                previous,
            }
        })
        .collect::<Vec<_>>();
    for row in previous_bindings.into_values() {
        let Some(handle) = row.username.as_deref().and_then(normalized_handle) else {
            continue;
        };
        if !visible_ids.contains(&row.id)
            && matches
                .get(&handle)
                .is_some_and(|found| found.len() == 1 && found[0].id == row.id)
        {
            result.push(Proposal {
                handle,
                action: "signed_out".into(),
                previous: Some(row),
            });
        }
    }
    result.sort_by(|a, b| a.handle.cmp(&b.handle));
    Ok(result)
}

pub(super) fn get(db: &Connection, task: i64) -> Result<Option<Review>, String> {
    let row = db
        .query_row(
            "SELECT token,phase,payload FROM account_match_review WHERE task=?",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)),
        )
        .optional()
        .map_err(err)?;
    row.map(|(token, phase, payload)| {
        Ok(Review {
            token,
            phase,
            payload: serde_json::from_str(&payload).map_err(err)?,
        })
    })
    .transpose()
}

fn active(
    db: &Connection,
    task: i64,
    session: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    if stop.is_cancelled() {
        return Err("Comparison stopped".into());
    }
    let current = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
            WHERE t.id=? AND s.token=? AND t.state='running' AND json_extract(t.config,'$.script')='match_accounts')",
        params![task,session], |r| r.get::<_,bool>(0),
    ).map_err(err)?;
    if !current {
        return Err("The comparison attempt has already been completed".into());
    }
    Ok(())
}

fn complete_task(
    db: &Connection,
    task: i64,
    session: &str,
    note: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    active(db, task, session, stop)?;
    db.execute(
        "UPDATE warmup_tasks SET state='completed',finished=unixepoch(),message=?2 WHERE id=?1",
        params![task, note],
    )
    .map_err(err)?;
    Ok(())
}

pub(super) fn start(
    db: &mut Connection,
    task: i64,
    session: &str,
    stop: &CancellationToken,
) -> Result<Option<Review>, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    active(&tx, task, session, stop)?;
    let old = get(&tx, task)?.filter(|review| review.phase == "queued");
    if old.is_some() {
        tx.execute(
            "UPDATE account_match_review SET phase='validating' WHERE task=?",
            [task],
        )
        .map_err(err)?;
    } else {
        tx.execute("DELETE FROM account_match_review WHERE task=?", [task])
            .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(old)
}

pub(super) fn stage(
    db: &mut Connection,
    task: i64,
    session: &str,
    target: Destination,
    android_user: u32,
    observed: BTreeSet<String>,
    complete: bool,
    stop: &CancellationToken,
) -> Result<String, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    active(&tx, task, session, stop)?;
    let proposals = proposals(&tx, &target, android_user, &observed, complete)?;
    let eligible = proposals.iter().filter(|p| p.applicable()).count();
    for proposal in &proposals {
        let description = match proposal.action.as_str() {
            "conflict" => "matching",
            "paused" => "login",
            _ => continue,
        };
        activity::task_message(
            &tx,
            task,
            session,
            &format!("@{} · {description}", proposal.handle),
        )?;
    }
    let note = format!(
        "Profiles found: {}Proposals for verification: {eligible}.",
        observed.len()
    );
    let payload = Payload {
        target,
        android_user,
        observed,
        complete,
        proposals,
        selected: BTreeSet::new(),
    };
    tx.execute(
        "INSERT INTO account_match_review(task,token,phase,payload) VALUES(?,?,'ready',?)",
        params![
            task,
            uuid::Uuid::new_v4().to_string(),
            serde_json::to_string(&payload).map_err(err)?
        ],
    )
    .map_err(err)?;
    activity::task_message(&tx, task, session, &note)?;
    complete_task(&tx, task, session, &note, stop)?;
    tx.commit().map_err(err)?;
    Ok(note)
}

pub(super) fn request(
    db: &mut Connection,
    task: i64,
    token: &str,
    selected: BTreeSet<String>,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let mut review = get(&tx, task)?
        .filter(|r| r.phase == "ready" && r.token == token)
        .ok_or("The sentences have changed. Rediscover them.")?;
    let mut unique_records = BTreeSet::new();
    if selected.is_empty()
        || selected.iter().any(|name| {
            review
                .payload
                .proposals
                .iter()
                .find(|p| p.handle == *name && p.applicable())
                .is_none_or(|p| {
                    p.previous
                        .as_ref()
                        .is_some_and(|old| !unique_records.insert(old.id))
                })
        })
    {
        return Err("Select current sentences without repeating one entry".into());
    }
    review.payload.selected = selected;
    let changed = tx.execute(
        "UPDATE warmup_tasks SET state='pending',due=unixepoch()-1,finished=NULL,message='Pre-conservation checks'
         WHERE id=? AND state='completed' AND json_extract(config,'$.script')='match_accounts'",
        [task],
    ).map_err(err)?;
    if changed != 1 {
        return Err("The task is not yet ready for confirmation".into());
    }
    tx.execute(
        "UPDATE account_match_review SET phase='queued',payload=?2 WHERE task=?1",
        params![task, serde_json::to_string(&review.payload).map_err(err)?],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}

pub(super) fn apply(
    db: &mut Connection,
    task: i64,
    session: &str,
    review: &Review,
    target: &Destination,
    android_user: u32,
    observed: &BTreeSet<String>,
    complete: bool,
    stop: &CancellationToken,
) -> Result<String, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    active(&tx, task, session, stop)?;
    let saved = get(&tx, task)?
        .filter(|r| r.token == review.token && r.phase == "validating")
        .ok_or("Confirmation is outdated")?;
    let expected = &saved.payload;
    if &expected.target != target
        || expected.android_user != android_user
        || expected.complete != complete
        || &expected.observed != observed
    {
        return Err("The profile list or assignment has changed.".into());
    }
    let current = proposals(&tx, target, android_user, observed, complete)?;
    if expected
        .proposals
        .iter()
        .filter(|p| expected.selected.contains(&p.handle))
        .any(|proposal| !current.contains(proposal))
    {
        return Err("Your account's link or record has changed. Perform a new browse.".into());
    }
    let mut applied = 0;
    for proposal in current
        .iter()
        .filter(|p| expected.selected.contains(&p.handle))
    {
        let signed_in = proposal.action != "signed_out";
        if let Some(previous) = &proposal.previous {
            if signed_in {
                tx.execute(
                    "UPDATE account SET device=?1,packagename=?2,logined=1 WHERE id=?3",
                    params![target.serial, target.package, previous.id],
                )
                .map_err(err)?;
            } else {
                tx.execute("UPDATE account SET logined=0 WHERE id=?1", [previous.id])
                    .map_err(err)?;
            }
        } else {
            tx.execute(
                "INSERT INTO account(email,pwd,username,device,packagename,platform,logined)
                VALUES('','',?1,?2,?3,?4,1)",
                params![
                    proposal.handle,
                    target.serial,
                    target.package,
                    target.platform.name()
                ],
            )
            .map_err(err)?;
        }
        if signed_in {
            let id = proposal
                .previous
                .as_ref()
                .map_or_else(|| tx.last_insert_rowid(), |row| row.id);
            tx.execute(
                "INSERT INTO account_match_binding(account,serial,package,android_user) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(account) DO UPDATE SET serial=excluded.serial,package=excluded.package,android_user=excluded.android_user",
                params![id,target.serial,target.package,android_user],
            ).map_err(err)?;
        }
        tx.execute(
            "INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
             VALUES(?1,?2,'match_accounts',?3,?4,'match_accounts','success')",
            params![target.serial,target.platform.name(),json!({"username":proposal.handle,"package":target.package,"android_user":android_user,"logined":signed_in}).to_string(),task],
        ).map_err(err)?;
        applied += 1;
    }
    let note = format!("References saved: {applied}.");
    activity::task_message(&tx, task, session, &note)?;
    tx.execute(
        "UPDATE account_match_review SET phase='applied' WHERE task=?",
        [task],
    )
    .map_err(err)?;
    complete_task(&tx, task, session, &note, stop)?;
    tx.commit().map_err(err)?;
    Ok(note)
}
