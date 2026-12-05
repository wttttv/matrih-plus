use super::{
    config::{Channel, Config, Profile},
    err, profiles,
    rules::{Decision, Input, Line, Outcome, Usage},
};
use crate::{materials::library, warmup::Platform};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Target {
    pub channel: Channel,
    pub thread_key: String,
    pub peer_username: String,
    #[serde(default)]
    pub peer_name: String,
    #[serde(default)]
    pub context_title: String,
    #[serde(default)]
    pub post_key: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub message_key: String,
}

#[derive(Clone)]
pub struct Owner {
    pub profile_id: Option<i64>,
    pub platform: Platform,
    pub account_username: String,
    pub serial: String,
    pub package: String,
}

pub fn normalize_handle(text: &str) -> Option<String> {
    let value = text.trim().trim_start_matches('@').to_ascii_lowercase();
    (!value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.'))
    .then_some(value)
}

#[derive(Clone, Debug, Serialize)]
pub struct Outbound {
    pub id: i64,
    pub target: Target,
    pub text: String,
    pub like: bool,
}

pub struct Recorded {
    pub new: bool,
    pub handoff: bool,
    pub messages: Vec<Outbound>,
}

fn identity(db: &Connection, owner: &Owner, target: &Target) -> Result<Option<i64>, String> {
    db.query_row("SELECT id FROM auto_reply_conversation WHERE platform=? AND account_username=? AND channel=? AND thread_key=?",
        params![owner.platform.name(),owner.account_username,target.channel.name(),target.thread_key], |row| row.get(0)).optional().map_err(err)
}

pub fn seen(
    db: &Connection,
    owner: &Owner,
    target: &Target,
    fingerprint: &str,
) -> Result<bool, String> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM auto_reply_seen WHERE platform=? AND account_username=? AND channel=? AND thread_key=? AND fingerprint=?)",
        params![owner.platform.name(),owner.account_username,target.channel.name(),target.thread_key,fingerprint], |row| row.get(0)).map_err(err)
}

fn conversation(db: &Connection, owner: &Owner, target: &Target) -> Result<i64, String> {
    let target_json = serde_json::to_string(target).map_err(err)?;
    db.execute("INSERT INTO auto_reply_conversation(profile_id,platform,account_username,serial,package,channel,thread_key,peer_username,peer_name,context_title,target_json,create_time,update_time)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,unixepoch(),unixepoch())
        ON CONFLICT(platform,account_username,channel,thread_key) DO UPDATE SET profile_id=coalesce(excluded.profile_id,profile_id),serial=excluded.serial,package=excluded.package,
        peer_username=excluded.peer_username,peer_name=excluded.peer_name,context_title=excluded.context_title,target_json=excluded.target_json",
        params![owner.profile_id,owner.platform.name(),owner.account_username,owner.serial,owner.package,target.channel.name(),target.thread_key,target.peer_username,target.peer_name,target.context_title,target_json]).map_err(err)?;
    identity(db, owner, target)?.ok_or_else(|| "Dialogue not found".into())
}

pub fn usage(db: &Connection, owner: &Owner, target: &Target) -> Result<Usage, String> {
    let mut usage = Usage::default();
    if let Some(id) = identity(db, owner, target)? {
        (usage.rounds, usage.waiting) = db
            .query_row(
                "SELECT auto_rounds,status='human' FROM auto_reply_conversation WHERE id=?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(err)?;
    }
    usage.daily = db.query_row("SELECT count(*) FROM auto_reply_message m JOIN auto_reply_conversation c ON c.id=m.conversation_id
        WHERE c.platform=? AND c.account_username=? AND m.direction='out' AND m.state IN ('sent','reserved','sending','uncertain')
        AND m.source<>'human' AND date(m.create_time,'unixepoch','localtime')=date('now','localtime')",params![owner.platform.name(),owner.account_username],|row|row.get(0)).map_err(err)?;
    let mut stmt = db.prepare("SELECT m.template,count(*) FROM auto_reply_message m JOIN auto_reply_conversation c ON c.id=m.conversation_id
        WHERE c.platform=? AND c.account_username=? AND m.direction='out' AND m.state IN ('sent','reserved','sending','uncertain')
        AND m.template<>'' AND m.create_time>=unixepoch()-86400 GROUP BY m.template").map_err(err)?;
    let rows = stmt
        .query_map(
            params![owner.platform.name(), owner.account_username],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(err)?;
    usage.phrases = rows.collect::<Result<_, _>>().map_err(err)?;
    Ok(usage)
}

pub fn task_active(db: &Connection, task: i64, session: &str) -> Result<bool, String> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=? AND state='running')",
        params![task,session],|row|row.get(0)).map_err(err)
}

fn reserve(
    db: &Connection,
    id: i64,
    target: &Target,
    line: Line,
    source: &str,
    task: Option<(i64, &str)>,
    state: &str,
    like: bool,
) -> Result<Outbound, String> {
    let target_json = serde_json::to_string(target).map_err(err)?;
    let (task_id, task_session) = task
        .map(|(id, session)| (Some(id), Some(session)))
        .unwrap_or_default();
    db.execute("INSERT INTO auto_reply_message(conversation_id,direction,text,template,source,state,task_id,task_session,target_json,create_time)
        VALUES(?,'out',?,?,?,?,?,?,?,unixepoch())",params![id,line.text,line.template,source,state,task_id,task_session,target_json]).map_err(err)?;
    Ok(Outbound {
        id: db.last_insert_rowid(),
        target: target.clone(),
        text: line.text,
        like,
    })
}

pub fn dm_target(peer: &str, label: &str) -> Result<Target, String> {
    let handle = normalize_handle(peer).ok_or("I could not identify the name of the interlocutor")?;
    Ok(Target {
        channel: Channel::Dm,
        thread_key: handle.clone(),
        peer_username: handle,
        peer_name: label.into(),
        context_title: String::new(),
        post_key: String::new(),
        comment: String::new(),
        folder: "inbox".into(),
        message_key: String::new(),
    })
}

pub fn record(
    db: &mut Connection,
    owner: &Owner,
    target: &Target,
    input: &Input,
    fingerprint: &str,
    outcome: Outcome,
    profile: &Profile,
    revision: i64,
    task: i64,
    session: &str,
) -> Result<Recorded, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let active = tx.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_profile WHERE id=? AND revision=? AND enabled=1)",
        params![owner.profile_id,revision],|row|row.get::<_,bool>(0)).map_err(err)?;
    let mut result = Recorded {
        new: false,
        handoff: false,
        messages: Vec::new(),
    };
    if !active || profiles::paused(&tx)? || !task_active(&tx, task, session)? {
        return Ok(result);
    }
    if tx
        .execute(
            "INSERT OR IGNORE INTO auto_reply_seen VALUES(?,?,?,?,?)",
            params![
                owner.platform.name(),
                owner.account_username,
                target.channel.name(),
                target.thread_key,
                fingerprint
            ],
        )
        .map_err(err)?
        == 0
    {
        return Ok(result);
    }
    let id = conversation(&tx, owner, target)?;
    tx.execute("INSERT INTO auto_reply_message(conversation_id,direction,text,source,state,fingerprint,task_id,task_session,create_time)
        VALUES(?,'in',?,?,'sent',?,?,?,unixepoch())",params![id,input.text,if input.has_media {"media"} else {""},fingerprint,task,session]).map_err(err)?;
    tx.execute("UPDATE auto_reply_conversation SET last_incoming_time=unixepoch(),update_time=unixepoch() WHERE id=?",[id]).map_err(err)?;
    result.new = true;
    let state = if profile.dry_run { "draft" } else { "reserved" };
    match outcome.decision {
        Some(Decision::Reply {
            line,
            source,
            like,
            dm_followup,
        }) => {
            // The operator may have taken over while the model was answering.
            if !usage(&tx, owner, target)?.waiting {
                result.messages.push(reserve(
                    &tx,
                    id,
                    target,
                    line,
                    &source.label(),
                    Some((task, session)),
                    state,
                    like,
                )?);
                if let Some(line) = dm_followup {
                    let dm = dm_target(&target.peer_username, &target.peer_name)?;
                    if !usage(&tx, owner, &dm)?.waiting {
                        let dm_id = conversation(&tx, owner, &dm)?;
                        result.messages.push(reserve(
                            &tx,
                            dm_id,
                            &dm,
                            line,
                            "followup",
                            Some((task, session)),
                            state,
                            false,
                        )?);
                    }
                }
                tx.execute(
                    "UPDATE auto_reply_conversation SET status=?,handoff_reason='' WHERE id=?",
                    params![if profile.dry_run { "draft" } else { "auto" }, id],
                )
                .map_err(err)?;
            }
        }
        Some(Decision::Handoff { reason, soothe }) => {
            result.handoff = true;
            let reason = reason.detail.map_or_else(
                || reason.kind.into(),
                |detail| format!("{}:{detail}", reason.kind),
            );
            tx.execute("UPDATE auto_reply_conversation SET status='human',handoff_reason=? WHERE id=? AND status<>'human'",params![reason,id]).map_err(err)?;
            if let Some(line) = soothe {
                result.messages.push(reserve(
                    &tx,
                    id,
                    target,
                    line,
                    "soothe",
                    Some((task, session)),
                    state,
                    false,
                )?);
            }
        }
        Some(Decision::Ignore(reason)) => {
            let reason = reason.detail.map_or_else(
                || reason.kind.into(),
                |detail| format!("{}:{detail}", reason.kind),
            );
            tx.execute("UPDATE auto_reply_conversation SET status='ignored',handoff_reason=? WHERE id=? AND status<>'human'",params![reason,id]).map_err(err)?;
        }
        Some(Decision::Skip(_)) | None => {}
    }
    tx.commit().map_err(err)?;
    if profile.dry_run {
        result.messages.clear();
    }
    Ok(result)
}

pub fn arm(
    db: &mut Connection,
    id: i64,
    task: i64,
    session: &str,
    profile: Option<(i64, i64)>,
    manual_conversation: Option<i64>,
) -> Result<Option<String>, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    if !task_active(&tx, task, session)? {
        return Ok(None);
    }
    if let Some((id, revision)) = profile {
        let allowed: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_profile WHERE id=? AND revision=? AND enabled=1 AND dry_run=0)",
            params![id,revision],|row|row.get(0)).map_err(err)?;
        if !allowed || profiles::paused(&tx)? {
            return Ok(None);
        }
    }
    let permit = uuid::Uuid::new_v4().to_string();
    let changed = tx.execute("UPDATE auto_reply_message SET state='sending',permit=?,task_id=?,task_session=? WHERE id=? AND direction='out' AND permit IS NULL AND
        ((source='human' AND state='pending' AND EXISTS (
            SELECT 1 FROM auto_reply_conversation anchor JOIN auto_reply_conversation c
              ON c.platform=anchor.platform AND c.account_username=anchor.account_username AND c.serial=anchor.serial AND c.package=anchor.package
            WHERE anchor.id=? AND anchor.channel='dm' AND c.channel='dm' AND c.id=auto_reply_message.conversation_id
            AND NOT EXISTS (SELECT 1 FROM auto_reply_message older JOIN auto_reply_conversation prior ON prior.id=older.conversation_id
                WHERE older.id<auto_reply_message.id AND older.direction='out' AND older.source='human' AND older.state='pending'
                AND prior.channel='dm' AND prior.platform=c.platform AND prior.account_username=c.account_username
                AND prior.serial=c.serial AND prior.package=c.package)
          )) OR (source<>'human' AND state='reserved' AND task_id=? AND task_session=? AND
          (source='soothe' OR NOT EXISTS(SELECT 1 FROM auto_reply_conversation c WHERE c.id=conversation_id AND c.status IN ('human','ignored','done')))))",
        params![permit,task,session,id,manual_conversation,task,session]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok((changed == 1).then_some(permit))
}

#[derive(Clone, Copy)]
pub enum SendState {
    Sent,
    FailedBeforeTap,
    Uncertain,
}

fn mark_delivered(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("UPDATE auto_reply_conversation SET update_time=unixepoch(),
        status=CASE WHEN (SELECT source FROM auto_reply_message WHERE id=?1)='human' THEN 'done'
            WHEN status='failed' THEN 'auto' ELSE status END,
        auto_rounds=CASE WHEN (SELECT source FROM auto_reply_message WHERE id=?1)='human' THEN 0
            WHEN channel='dm' AND (SELECT source FROM auto_reply_message WHERE id=?1) NOT IN ('soothe','followup') THEN auto_rounds+1
            ELSE auto_rounds END,
        handoff_reason=CASE WHEN status='failed' OR (SELECT source FROM auto_reply_message WHERE id=?1)='human' THEN '' ELSE handoff_reason END
        WHERE id=(SELECT conversation_id FROM auto_reply_message WHERE id=?1)",[id]).map_err(err)?;
    Ok(())
}

pub fn acknowledge(
    db: &mut Connection,
    id: i64,
    permit: &str,
    result: SendState,
    detail: &str,
) -> Result<bool, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let state = match result {
        SendState::Sent => "sent",
        SendState::FailedBeforeTap => "failed",
        SendState::Uncertain => "uncertain",
    };
    let changed = tx.execute("UPDATE auto_reply_message SET state=?,error=? WHERE id=? AND permit=? AND state='sending'",params![state,detail,id,permit]).map_err(err)?;
    if changed == 1 {
        match result {
            SendState::Sent => mark_delivered(&tx, id)?,
            _ => {
                tx.execute("UPDATE auto_reply_conversation SET update_time=unixepoch(),status=CASE WHEN status='human' THEN status ELSE 'failed' END,handoff_reason=? WHERE id=(SELECT conversation_id FROM auto_reply_message WHERE id=?)",params![detail,id]).map_err(err)?;
            }
        }
    }
    tx.commit().map_err(err)?;
    Ok(changed == 1)
}

pub fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let active = serde_json::to_string(active).map_err(err)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute("UPDATE auto_reply_conversation SET status=CASE WHEN status='human' THEN status ELSE 'failed' END,
        handoff_reason='Delivery unconfirmed',update_time=unixepoch()
        WHERE EXISTS(SELECT 1 FROM auto_reply_message m WHERE m.conversation_id=auto_reply_conversation.id
            AND state='sending' AND task_id NOT IN (SELECT value FROM json_each(?)))", [&active]).map_err(err)?;
    tx.execute("UPDATE auto_reply_message SET state=CASE WHEN state='sending' THEN 'uncertain' ELSE 'failed' END,
        error=CASE WHEN state='sending' THEN 'Delivery unconfirmed' ELSE 'Round adjourned before dispatch' END
        WHERE state IN ('sending','reserved') AND task_id NOT IN (SELECT value FROM json_each(?))", [&active]).map_err(err)?;
    tx.commit().map_err(err)
}

pub fn release_reserved(db: &Connection, task: i64, session: &str) -> Result<(), String> {
    db.execute("UPDATE auto_reply_conversation SET status=CASE WHEN status='human' THEN status ELSE 'failed' END,
        handoff_reason='Delivery unconfirmed',update_time=unixepoch()
        WHERE EXISTS(SELECT 1 FROM auto_reply_message m WHERE m.conversation_id=auto_reply_conversation.id
            AND state='sending' AND task_id=? AND task_session=?)",params![task,session]).map_err(err)?;
    db.execute("UPDATE auto_reply_message SET state=CASE WHEN state='sending' THEN 'uncertain' ELSE 'failed' END,
        error=CASE WHEN state='sending' THEN 'Delivery unconfirmed' ELSE 'Round completed before dispatch' END
        WHERE task_id=? AND task_session=? AND state IN ('sending','reserved')",params![task,session]).map_err(err)?;
    Ok(())
}

pub fn baseline(db: &Connection, owner: &Owner, config: &Config) -> Result<bool, String> {
    if !config.comment.baseline_first_run {
        return Ok(false);
    }
    db.query_row("SELECT NOT EXISTS(SELECT 1 FROM auto_reply_account_state WHERE platform=? AND account_username=? AND comment_baseline_at IS NOT NULL)",
        params![owner.platform.name(),owner.account_username],|row|row.get(0)).map_err(err)
}

pub fn record_baseline(
    db: &mut Connection,
    owner: &Owner,
    entries: &[(Target, String)],
    revision: i64,
    task: i64,
    session: &str,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let active = tx.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_profile WHERE id=? AND revision=? AND enabled=1)",
        params![owner.profile_id,revision],|row|row.get::<_,bool>(0)).map_err(err)?;
    if !active || profiles::paused(&tx)? || !task_active(&tx, task, session)? {
        return Ok(());
    }
    for (target, fingerprint) in entries {
        tx.execute(
            "INSERT OR IGNORE INTO auto_reply_seen VALUES(?,?,?,?,?)",
            params![
                owner.platform.name(),
                owner.account_username,
                "comment",
                target.thread_key,
                fingerprint
            ],
        )
        .map_err(err)?;
    }
    tx.execute("INSERT INTO auto_reply_account_state VALUES(?,?,unixepoch()) ON CONFLICT(platform,account_username) DO UPDATE SET comment_baseline_at=coalesce(comment_baseline_at,excluded.comment_baseline_at)",
        params![owner.platform.name(),owner.account_username]).map_err(err)?;
    tx.commit().map_err(err)
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub status: String,
    pub channel: String,
    pub platform: String,
    pub account: String,
    pub profile_id: Option<i64>,
    pub search: String,
    pub page: i64,
}

const DESK_COLUMNS:&str="c.id,c.profile_id,p.name,c.platform,c.account_username,c.serial,c.package,c.channel,c.thread_key,c.peer_username,c.peer_name,c.context_title,c.status,c.handoff_reason,c.auto_rounds,c.note,c.update_time";
const DESK_FROM: &str =
    "FROM auto_reply_conversation c LEFT JOIN auto_reply_profile p ON c.profile_id=p.id";

fn desk_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id":row.get::<_,i64>(0)?,"profile_id":row.get::<_,Option<i64>>(1)?,"profile_name":row.get::<_,Option<String>>(2)?,
        "platform":row.get::<_,String>(3)?,"account":row.get::<_,String>(4)?,"serial":row.get::<_,String>(5)?,"package":row.get::<_,String>(6)?,
        "channel":row.get::<_,String>(7)?,"thread_key":row.get::<_,String>(8)?,"peer":row.get::<_,String>(9)?,"name":row.get::<_,String>(10)?,
        "title":row.get::<_,String>(11)?,"status":row.get::<_,String>(12)?,"reason":row.get::<_,String>(13)?,"rounds":row.get::<_,u32>(14)?,
        "note":row.get::<_,String>(15)?,"updated":row.get::<_,i64>(16)?}),
    )
}

const FILTER:&str="WHERE (?1='' OR c.status=?1) AND (?2='' OR c.channel=?2) AND (?3='' OR c.platform=?3) AND (?4='' OR c.account_username=?4)
    AND (?5 IS NULL OR c.profile_id=?5) AND (?6='' OR instr(lower(c.peer_username),lower(?6))>0 OR instr(lower(c.peer_name),lower(?6))>0
    OR instr(lower(c.context_title),lower(?6))>0 OR instr(lower(c.note),lower(?6))>0 OR EXISTS(SELECT 1 FROM auto_reply_message m WHERE m.conversation_id=c.id AND instr(lower(m.text),lower(?6))>0))";

#[tauri::command]
pub(crate) async fn ar_desk(app: AppHandle, filters: Filters) -> Result<Value, String> {
    library(app,move |lib| {
        profiles::initialize(&lib.db)?;
        let search=filters.search.trim();
        let total:i64=lib.db.query_row(&format!("SELECT count(*) {DESK_FROM} {FILTER}"),
            params![filters.status,filters.channel,filters.platform,filters.account,filters.profile_id,search],|r|r.get(0)).map_err(err)?;
        let page=filters.page.clamp(1,((total+29)/30).max(1));
        let mut stmt=lib.db.prepare(&format!("SELECT {DESK_COLUMNS} {DESK_FROM} {FILTER} ORDER BY c.update_time DESC,c.id DESC LIMIT 30 OFFSET ?7")).map_err(err)?;
        let rows=stmt.query_map(params![filters.status,filters.channel,filters.platform,filters.account,filters.profile_id,search,(page-1)*30],desk_row).map_err(err)?;
        let data=rows.collect::<Result<Vec<_>,_>>().map_err(err)?;
        Ok(json!({"data":data,"total":total,"page":page}))
    }).await
}

#[tauri::command]
pub(crate) async fn ar_detail(app: AppHandle, id: i64) -> Result<Value, String> {
    library(app,move |lib| {
        profiles::initialize(&lib.db)?;
        let row=lib.db.query_row(&format!("SELECT {DESK_COLUMNS} {DESK_FROM} WHERE c.id=?"),[id],desk_row).optional().map_err(err)?.ok_or("Dialogue deleted")?;
        let mut stmt=lib.db.prepare("SELECT id,direction,text,source,state,error,create_time FROM (SELECT * FROM auto_reply_message WHERE conversation_id=? ORDER BY id DESC LIMIT 500) ORDER BY id").map_err(err)?;
        let rows=stmt.query_map([id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"direction":r.get::<_,String>(1)?,"text":r.get::<_,String>(2)?,"source":r.get::<_,String>(3)?,
            "state":r.get::<_,String>(4)?,"error":r.get::<_,String>(5)?,"created":r.get::<_,i64>(6)?}))).map_err(err)?;
        Ok(json!({"conversation":row,"messages":rows.collect::<Result<Vec<_>,_>>().map_err(err)?}))
    }).await
}

#[tauri::command]
pub(crate) async fn ar_set_conversation(
    app: AppHandle,
    id: i64,
    status: Option<String>,
    note: Option<String>,
) -> Result<(), String> {
    if status
        .as_deref()
        .is_some_and(|s| !matches!(s, "auto" | "human" | "done" | "ignored"))
    {
        return Err("The incorrect status of dialogue".into());
    }
    library(app.clone(),move|lib|{
        profiles::initialize(&lib.db)?;
        lib.db.execute("UPDATE auto_reply_conversation SET status=coalesce(?1,status),note=coalesce(?2,note),update_time=unixepoch(),
            auto_rounds=CASE WHEN ?1 IN ('auto','done') THEN 0 ELSE auto_rounds END,
            handoff_reason=CASE WHEN ?1 IN ('auto','done') THEN '' ELSE handoff_reason END WHERE id=?3",params![status,note,id]).map_err(err)?;
        Ok(())
    }).await?;
    profiles::changed(&app);
    Ok(())
}

fn lookup(db: &Connection, id: i64) -> Result<(Owner, Target), String> {
    let row:(Option<i64>,String,String,String,String,String)=db.query_row("SELECT profile_id,platform,account_username,serial,package,target_json FROM auto_reply_conversation WHERE id=?",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(err)?;
    let owner = Owner {
        profile_id: row.0,
        platform: serde_json::from_value(json!(row.1)).map_err(err)?,
        account_username: row.2,
        serial: row.3,
        package: row.4,
    };
    let target = serde_json::from_str(&row.5).map_err(err)?;
    Ok((owner, target))
}

pub fn canonicalize_devices(db: &Connection, aliases: &str) -> Result<(), String> {
    db.execute("UPDATE auto_reply_conversation AS c SET serial=(SELECT value FROM json_each(?1) WHERE key=c.serial)
        WHERE EXISTS(SELECT 1 FROM json_each(?1) WHERE key=c.serial AND value<>c.serial)",[aliases]).map_err(err)?;
    Ok(())
}

pub fn manual(db: &Connection, conversation_id: i64) -> Result<(Owner, Vec<Outbound>), String> {
    let (owner, target) = lookup(db, conversation_id)?;
    if target.channel != Channel::Dm {
        return Err("Manual response sent to private messages".into());
    }
    let mut stmt = db.prepare("SELECT m.id,m.text,coalesce(m.target_json,c.target_json) FROM auto_reply_message m
        JOIN auto_reply_conversation c ON c.id=m.conversation_id
        WHERE c.channel='dm' AND c.platform=? AND c.account_username=? AND c.serial=? AND c.package=?
          AND m.direction='out' AND m.source='human' AND m.state='pending' ORDER BY m.id").map_err(err)?;
    let entries = stmt
        .query_map(
            params![
                owner.platform.name(),
                owner.account_username,
                owner.serial,
                owner.package
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .map_err(err)?;
    let mut messages = Vec::new();
    for entry in entries {
        let (id, text, target) = entry.map_err(err)?;
        let target: Target = serde_json::from_str(&target).map_err(err)?;
        if target.channel != Channel::Dm {
            return Err("The queue of manual answers contains another channel".into());
        }
        messages.push(Outbound {
            id,
            text,
            target,
            like: false,
        });
    }
    Ok((owner, messages))
}

#[tauri::command]
pub(crate) async fn ar_open_dm(app: AppHandle, id: i64) -> Result<i64, String> {
    let id = library(app.clone(), move |lib| {
        profiles::initialize(&lib.db)?;
        let (owner, target) = lookup(&lib.db, id)?;
        conversation(
            &lib.db,
            &owner,
            &dm_target(&target.peer_username, &target.peer_name)?,
        )
    })
    .await?;
    profiles::changed(&app);
    Ok(id)
}

#[tauri::command]
pub(crate) async fn ar_send_manual(app: AppHandle, id: i64, text: String) -> Result<i64, String> {
    let text = text.trim().to_owned();
    if text.is_empty() || text.chars().count() > 1000 {
        return Err("Enter a message up to 1000 characters long".into());
    }
    let message=library(app.clone(),move|lib| {
        profiles::initialize(&lib.db)?;
        let tx=lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        let (_,target)=lookup(&tx,id)?;
        if target.channel != Channel::Dm { return Err("Open a personal dialogue first".into()); }
        let duplicate:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_message WHERE conversation_id=? AND direction='out' AND text=? AND state IN ('pending','sending','uncertain'))",
            params![id,text],|r|r.get(0)).map_err(err)?;
        if duplicate { return Err("Such a response is already in line or awaiting confirmation".into()); }
        let row=reserve(&tx,id,&target,Line{text,template:String::new()},"human",None,"pending",false)?;
        tx.execute("UPDATE auto_reply_conversation SET update_time=unixepoch() WHERE id=?",[id]).map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(row.id)
    }).await?;
    profiles::changed(&app);
    Ok(message)
}

#[tauri::command]
pub(crate) async fn ar_draft_reply(app: AppHandle, id: i64) -> Result<String, String> {
    let (profile,input)=library(app.clone(),move |lib| {
        profiles::initialize(&lib.db)?;
        let (owner,target)=lookup(&lib.db,id)?;
        let profile=profiles::get(&lib.db,owner.profile_id.ok_or("Profile deleted")?)?;
        let config=Config::decode(profile.config)?;
        let mut stmt=lib.db.prepare("SELECT text,direction FROM auto_reply_message WHERE conversation_id=? AND state='sent' ORDER BY id DESC LIMIT ?").map_err(err)?;
        let rows=stmt.query_map(params![id,config.dm.context_messages as i64],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?;
        let rows=rows.collect::<Result<Vec<_>,_>>().map_err(err)?;
        let text=rows.iter().find(|(_,direction)| direction=="in").map(|(s,_)|s.clone()).ok_or("There is no incoming message to reply")?;
        let input=Input {channel:Channel::Dm,text,has_media:false,peer_username:target.peer_username,sender_username:owner.account_username,
            context:rows.into_iter().rev().map(|(text,direction)|format!("{direction}: {text}")).collect()};
        Ok((config,input))
    }).await?;
    super::rules::draft(app, &profile, &input).await
}

#[tauri::command]
pub(crate) async fn ar_clear(app: AppHandle, filters: Filters) -> Result<usize, String> {
    let count=library(app.clone(), move|lib| {
        profiles::initialize(&lib.db)?;
        lib.db.execute(&format!("DELETE FROM auto_reply_conversation WHERE id IN (SELECT c.id {DESK_FROM} {FILTER}
            AND NOT EXISTS(SELECT 1 FROM auto_reply_message m WHERE m.conversation_id=c.id AND m.state IN ('sending','uncertain')))"),
            params![filters.status,filters.channel,filters.platform,filters.account,filters.profile_id,filters.search.trim()]).map_err(err)
    }).await?;
    profiles::changed(&app);
    Ok(count)
}

#[tauri::command]
pub(crate) async fn ar_reconcile(app: AppHandle, id: i64, was_sent: bool) -> Result<(), String> {
    library(app.clone(), move |lib| {
        profiles::initialize(&lib.db)?;
        resolve_uncertain(&mut lib.db, id, was_sent)
    })
    .await?;
    profiles::changed(&app);
    Ok(())
}

fn resolve_uncertain(db: &mut Connection, id: i64, was_sent: bool) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let (state, detail) = if was_sent {
        ("sent", "Delivery confirmed by operator")
    } else {
        ("failed", "Operator confirms no delivery")
    };
    let changed = tx
        .execute(
            "UPDATE auto_reply_message SET state=?,error=? WHERE id=? AND state='uncertain'",
            params![state, detail, id],
        )
        .map_err(err)?;
    if changed != 1 {
        return Err("This answer has already been processed".into());
    }
    if was_sent {
        mark_delivered(&tx, id)?;
    }
    tx.commit().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_reply::{
        config::Scope,
        rules::{Explanation, Source},
    };

    fn state(db: &Connection, id: i64) -> String {
        db.query_row(
            "SELECT state FROM auto_reply_message WHERE id=?",
            [id],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn punctuation_is_literal_in_list_and_clear() {
        let db = Connection::open_in_memory().unwrap();
        profiles::initialize(&db).unwrap();
        db.execute("INSERT INTO auto_reply_conversation(platform,account_username,serial,package,channel,thread_key,peer_username,context_title,create_time,update_time)
            VALUES('threads','owner','fixture','pkg','comment','thread-a','reader','Alpha',0,0),
                  ('threads','owner','fixture','pkg','comment','thread-b','guest','10% off',0,0)",[]).unwrap();
        let values = params!["", "", "", "", None::<i64>, "%"];
        let rows: i64 = db
            .query_row(
                &format!("SELECT count(*) {DESK_FROM} {FILTER}"),
                values,
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1);
        db.execute(&format!("DELETE FROM auto_reply_conversation WHERE id IN (SELECT c.id {DESK_FROM} {FILTER})"),values).unwrap();
        let remaining: String = db
            .query_row("SELECT thread_key FROM auto_reply_conversation", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(remaining, "thread-a");
    }

    #[test]
    fn lost_reply_and_manual_outbox_stay_held_after_reopen() {
        let path =
            std::env::temp_dir().join(format!("matrih-autoreply-{}.sqlite3", uuid::Uuid::new_v4()));
        let mut db = Connection::open(&path).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO auto_reply_profile(id,name,enabled,dry_run,platforms,scope_json,config_json,create_time,update_time)
            VALUES(1,'fixture',1,0,'[]','{}','{}',0,0)",[]).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(10,'fixture','{}',0,'running')",[]).unwrap();
        let session: String = db
            .query_row(
                "SELECT token FROM activity_session WHERE task=10",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let owner = Owner {
            profile_id: Some(1),
            platform: Platform::Threads,
            account_username: "owner".into(),
            serial: "fixture".into(),
            package: "com.instagram.barcelona".into(),
        };
        let target = dm_target("reader", "Reader").unwrap();
        let input = Input {
            channel: Channel::Dm,
            text: "fixture".into(),
            has_media: false,
            peer_username: "reader".into(),
            sender_username: "owner".into(),
            context: Vec::new(),
        };
        let mut profile = Profile {
            id: Some(1),
            name: "fixture".into(),
            enabled: true,
            dry_run: false,
            platforms: vec![Platform::Threads],
            scope: Scope::default(),
            config: json!({}),
        };
        let reply = || Outcome {
            needs_ai: false,
            explanation: Explanation::default(),
            decision: Some(Decision::Reply {
                line: Line {
                    text: "A".into(),
                    template: "A".into(),
                },
                source: Source::Fallback,
                like: false,
                dm_followup: None,
            }),
        };
        let auto = record(
            &mut db,
            &owner,
            &target,
            &input,
            "fp",
            reply(),
            &profile,
            1,
            10,
            &session,
        )
        .unwrap()
        .messages
        .remove(0);
        let automatic = arm(&mut db, auto.id, 10, &session, Some((1, 1)), None)
            .unwrap()
            .unwrap();
        assert!(arm(&mut db, auto.id, 10, &session, Some((1, 1)), None)
            .unwrap()
            .is_none());
        let id = identity(&db, &owner, &target).unwrap().unwrap();
        let manual_message = reserve(
            &db,
            id,
            &target,
            Line {
                text: "manual".into(),
                template: String::new(),
            },
            "human",
            None,
            "pending",
            false,
        )
        .unwrap();
        assert!(
            arm(&mut db, manual_message.id, 10, &session, None, Some(id + 1))
                .unwrap()
                .is_none()
        );
        let manual_permit = arm(&mut db, manual_message.id, 10, &session, None, Some(id))
            .unwrap()
            .unwrap();
        recover(&mut db, &[10]).unwrap();
        assert_eq!(state(&db, auto.id), "sending");
        drop(db);
        let mut db = Connection::open(&path).unwrap();
        recover(&mut db, &[]).unwrap();
        for message in [auto.id, manual_message.id] {
            assert_eq!(state(&db, message), "uncertain");
        }
        assert!(manual(&db, id).unwrap().1.is_empty());
        assert!(!acknowledge(&mut db, auto.id, &automatic, SendState::Sent, "late").unwrap());
        assert!(!acknowledge(
            &mut db,
            manual_message.id,
            &manual_permit,
            SendState::Sent,
            "late"
        )
        .unwrap());
        assert!(arm(&mut db, auto.id, 10, &session, Some((1, 1)), None)
            .unwrap()
            .is_none());
        assert!(
            arm(&mut db, manual_message.id, 10, &session, None, Some(id))
                .unwrap()
                .is_none()
        );
        assert!(
            !record(
                &mut db,
                &owner,
                &target,
                &input,
                "fp",
                reply(),
                &profile,
                1,
                10,
                &session
            )
            .unwrap()
            .new
        );
        profile.dry_run = true;
        assert!(record(
            &mut db,
            &owner,
            &target,
            &input,
            "fresh",
            reply(),
            &profile,
            1,
            10,
            &session
        )
        .unwrap()
        .messages
        .is_empty());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM auto_reply_message WHERE state='draft'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
