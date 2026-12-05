use super::{execute, Settings, Warmups};
use crate::{materials::library, Sessions};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::time::{sleep, Duration};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    crate::profile_stats::initialize(db)?;
    super::plans::initialize(db)?;
    crate::feed::schedule::initialize(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS warmup_tasks(
        id INTEGER PRIMARY KEY AUTOINCREMENT, serial TEXT NOT NULL, config TEXT NOT NULL, due INTEGER NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending', message TEXT NOT NULL DEFAULT '',
        started INTEGER, finished INTEGER);
        CREATE TABLE IF NOT EXISTS warmup_task_log(id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE, message TEXT NOT NULL, created INTEGER NOT NULL DEFAULT (unixepoch()));
        CREATE INDEX IF NOT EXISTS warmup_task_log_cursor ON warmup_task_log(task_id,id);
        CREATE TABLE IF NOT EXISTS warmup_queue_options(id INTEGER PRIMARY KEY CHECK(id=1), auto_retry INTEGER DEFAULT 0, max_retry_count INTEGER DEFAULT 3, random_order INTEGER DEFAULT 0, auto_pause_blocked INTEGER DEFAULT 0);
        CREATE TABLE IF NOT EXISTS queue_limit_input(id INTEGER PRIMARY KEY CHECK(id=1), raw TEXT NOT NULL);
        INSERT OR IGNORE INTO warmup_queue_options(id) VALUES(1);
        CREATE TABLE IF NOT EXISTS warmup_retries(task INTEGER PRIMARY KEY, count INTEGER NOT NULL);").map_err(err)?;
    crate::feed::delivery::initialize(db)?;
    crate::delete_reels::ledger::initialize(db)?;
    crate::boost_comments::ledger::initialize(db)?;
    crate::threads_messages::ledger::initialize(db)?;
    crate::device_ops::switch_account::initialize(db)?;
    crate::device_ops::switch_account::login::initialize(db)?;
    crate::device_ops::switch_account::follow_back::initialize(db)?;
    crate::device_ops::switch_account::profile_actions::initialize(db)?;
    crate::device_ops::switch_account::unfollow_all::initialize(db)?;
    crate::device_ops::switch_account::post_actions::initialize(db)?;
    crate::device_ops::switch_account::super_marketing::initialize(db)?;
    crate::match_accounts::initialize(db)?;
    crate::scrape_users::initialize(db)?;
    crate::templates::initialize(db)?;
    crate::auto_reply::profiles::initialize(db)?;
    crate::tasks::initialize(db)
}

#[derive(Serialize)]
pub struct LogEntry {
    id: i64,
    message: String,
    created: i64,
}

fn external_settings(raw: serde_json::Value) -> Result<Settings,String> {
    use serde_json::json;
    let threads = raw["platform"] == "threads";
    let probability = if threads {0} else {10};
    let number=|key:&str|raw[key].as_u64().or_else(||raw[key].as_i64().map(|n|n as u64)).or_else(||raw[key].as_str()?.parse::<u64>().ok());
    let value=|key:&str,default:u64|number(key).unwrap_or(default);
    let duration=value("task_duration",600).max(0);
    let lower=value("task_duration_min",0);
    let upper=value("task_duration_max",0);
    let (low,high)=match (lower>0,upper>0) {
        (true,true)=>(lower,upper.max(lower)),
        (true,false)=>(lower,lower),
        (false,true)=>(upper,upper),
        (false,false)=>(duration,duration),
    };
    let probability_at=|key:&str|value(key,probability).max(0);
    let follow_key = if !raw["follow_probable"].is_null() { "follow_probable" } else { "floow_probable" };
    let text = raw["comment"].as_str().unwrap_or("").to_owned();
    let hook:crate::feed::Hook=serde_json::from_value(raw.clone()).map_err(err)?;
    let mut settings=json!({});
    for field in ["platform","package","username","switch_account_method","clone_package_prefix"] {
        if let Some(value)=raw[field].as_str(){settings[field]=json!(value);}
    }
    if let Some(packages)=raw["official_packages"].as_array(){
        settings["official_packages"]=json!(packages.iter().filter_map(|p|p.as_str()).collect::<Vec<_>>());
    }
    for (key,value) in [
        ("enable_multi_account",json!(raw["enable_multi_account"]==true)),
        ("expand_clone_packages",json!(raw["source"]=="schedule" && raw["expand_clone_packages"]==true)),
        ("close_app",json!(raw["close_app"]!=false)),
        ("chatgpt_settings",raw["chatgpt_settings"].clone()),
        ("rotate_proxy",json!(hook.rotate_proxy)),
        ("before_task_custom_script_id",json!(hook.before_task_custom_script_id)),
        ("before_task_wait_secs",json!(hook.before_task_wait_secs)),
        ("before_task_continue_on_error",json!(hook.before_task_continue_on_error)),
        ("repost_probable",json!(value("repost_probable",0).max(0))),
        ("generate_by_chatgpt",json!(raw["generate_by_chatgpt"]==true)),
        ("view_min",json!(value("min_duration",15).max(u64::from(threads)))),
        ("view_max",json!(value("max_duration",30).max(u64::from(threads)))),
        ("minutes_min",json!(low as f64/60.)),
        ("minutes_max",json!(high as f64/60.)),
        ("like",json!(probability_at("like_probable"))),
        ("save",json!(probability_at("collect_probable"))),
        ("follow",json!(probability_at(follow_key))),
        ("comment",json!(probability_at("comment_probable"))),
        ("messages",json!(text)),("emoji",json!(raw["insert_emoji"]==true)),
        ("reply",json!(raw["comment_mode"]=="reply_comment")),
        ("sequential",json!(raw["comment_order"]=="sequential")),
        ("topic",json!(raw["topic"].as_str().unwrap_or(""))),
        ("browse",json!(raw["browse_mode"].as_str().unwrap_or("for_you"))),
    ] {settings[key]=value;}
    serde_json::from_value(settings).map_err(err)
}

#[tauri::command]
pub async fn warmup_task_log(
    app: AppHandle,
    task_id: i64,
    since_id: i64,
) -> Result<Vec<LogEntry>, String> {
    library(app, move |lib| {
        initialize(&lib.db)?;
        let mut query=lib.db.prepare("SELECT id,message,created FROM warmup_task_log WHERE task_id=? AND id>? ORDER BY id LIMIT 200").map_err(err)?;
        let rows=query.query_map(params![task_id,since_id], |r| Ok(LogEntry{id:r.get(0)?,message:r.get(1)?,created:r.get(2)?})).map_err(err)?;
        rows.collect::<Result<Vec<_>,_>>().map_err(err)
    }).await
}

#[derive(serde::Deserialize, Serialize)]
pub struct Options {
    auto_retry: bool,
    max_retry_count: serde_json::Value,
    random_order: bool,
    auto_pause_blocked: bool,
}

#[tauri::command]
pub async fn warmup_queue_options(app: AppHandle) -> Result<Options, String> {
    library(app,|lib| {
        initialize(&lib.db)?;
        lib.db.query_row("SELECT auto_retry,coalesce((SELECT raw FROM queue_limit_input WHERE id=1), CAST(max_retry_count AS TEXT)),random_order,auto_pause_blocked FROM warmup_queue_options WHERE id=1", [], |r| {
            let raw:String=r.get(1)?;
            Ok(Options{auto_retry:r.get(0)?,max_retry_count:serde_json::from_str(&raw).unwrap_or(3.into()),random_order:r.get(2)?,auto_pause_blocked:r.get(3)?})
        }).map_err(err)
    }).await
}
#[tauri::command]
pub async fn set_warmup_queue_options(app: AppHandle, options: Options) -> Result<(), String> {
    let limit=options.max_retry_count.as_i64().or_else(||options.max_retry_count.as_str()?.parse().ok()).ok_or("The number of repetitions must be complete")?;
    library(app,move |lib| {
        initialize(&lib.db)?;
        let tx=lib.db.transaction().map_err(err)?;
        tx.execute("UPDATE warmup_queue_options SET auto_retry=?,max_retry_count=?,random_order=?,auto_pause_blocked=? WHERE id=1",params![options.auto_retry,limit,options.random_order,options.auto_pause_blocked]).map_err(err)?;
        tx.execute("INSERT OR REPLACE INTO queue_limit_input VALUES(1,?)",[options.max_retry_count.to_string()]).map_err(err)?;
        tx.commit().map_err(err)
    }).await
}

pub async fn enqueue(app: AppHandle, serial: String, settings: Settings) -> Result<(), String> {
    let config = serde_json::to_string(&settings).map_err(err)?;
    library(app, move |lib| {
        initialize(&lib.db)?;
        lib.db
            .execute(
                "INSERT INTO warmup_tasks(serial, config, due,message) VALUES(?,?,?,'created')",
                params![
                    serial,
                    config,
                    i64::try_from(i64::try_from(settings.start_at.unwrap_or(0)).map_err(err)?)
                        .map_err(err)?
                ],
            )
            .map_err(err)?;
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct Entry {
    script: String,
    id: i64,
    serial: String,
    state: String,
    message: String,
    due: i64,
    retry_count: i64,
}

#[tauri::command]
pub async fn list_warmup_tasks(app: AppHandle) -> Result<Vec<Entry>, String> {
    library(app, |lib| {
        initialize(&lib.db)?;
        let mut stmt = lib
            .db
            .prepare("SELECT id,serial,state,message,due,coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0),coalesce(json_extract(config,'$.script'),'account_warmup') FROM warmup_tasks ORDER BY id DESC")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Entry {
                    id: r.get(0)?,
                    serial: r.get(1)?,
                    state: r.get(2)?,
                    message: r.get(3)?,
                    due: r.get(4)?,
                    retry_count:r.get(5)?,
                    script:r.get(6)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn retry_warmup_task(app: AppHandle, id: i64) -> Result<(), String> {
    library(app,move |lib|{
        let changed=lib.db.execute("UPDATE warmup_tasks SET state='pending',message='',finished=NULL WHERE id=? AND state IN ('failed','cancelled') AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL AND coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'super_marketing' AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND state IN ('armed','operator_confirmed','unresolved')) AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",[id]).map_err(err)?;
        if changed==0{return Err("Repeat unavailable".into())}
        Ok(())
    }).await
}
#[tauri::command]
pub async fn retry_all_warmup_tasks(app: AppHandle, script: Option<String>) -> Result<usize, String> {
    library(app, move |lib| lib.db.execute("UPDATE warmup_tasks SET state='pending' WHERE state='failed' AND coalesce(json_extract(config,'$.script'),'account_warmup')=? AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL AND coalesce(json_extract(config,'$.script'),'account_warmup')<>'super_marketing' AND NOT EXISTS(SELECT 1 FROM account_switch_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND permit IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND state IN ('armed','operator_confirmed','unresolved')) AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",[script.as_deref().unwrap_or("account_warmup")]).map_err(err)).await
}
#[tauri::command]
pub async fn warmup_task_config(app: AppHandle, id: i64) -> Result<serde_json::Value, String> {
    library(app, move |lib| {
        let config: String = lib
            .db
            .query_row("SELECT config FROM warmup_tasks WHERE id=?", [id], |r| {
                r.get(0)
            })
            .map_err(err)?;
        serde_json::from_str(&config).map_err(err)
    })
    .await
}

#[tauri::command]
pub async fn cancel_warmup_task(app: AppHandle, id: i64) -> Result<(), String> {
    cancel_by_id(app, id, Cancellation::TaskOrBatch).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cancellation {
    TaskOrBatch,
    RunningOrBatch,
}

pub(crate) const TASK_NOT_RUNNING: &str = "Only running tasks can be stopped";

pub(crate) async fn stop_external_task(app: AppHandle, id: i64) -> Result<(), String> {
    cancel_by_id(app.clone(), id, Cancellation::RunningOrBatch).await?;
    let _ = app.emit("reload_running_tasks", ());
    Ok(())
}

fn cancel_task_row(db: &mut Connection, id: i64, running_only: bool) -> Result<Vec<i64>, String> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let state: String = tx
        .query_row("SELECT state FROM warmup_tasks WHERE id=?", [id], |row| row.get(0))
        .optional()
        .map_err(err)?
        .ok_or("Task not found")?;
    if running_only && state != "running" {
        return Err(TASK_NOT_RUNNING.into());
    }
    tx.execute(
        "UPDATE warmup_tasks SET state=CASE WHEN state='running' THEN 'cancelling' ELSE 'cancelled' END,
        message='cancel',finished=unixepoch() WHERE id=? AND state IN ('pending','running')",
        [id],
    ).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(if matches!(state.as_str(), "running" | "cancelling") { vec![id] } else { Vec::new() })
}

async fn cancel_by_id(app: AppHandle, id: i64, mode: Cancellation) -> Result<(), String> {
    let running = library(app.clone(), move |lib| {
        if let Some(running) = crate::device_ops::switch_account::super_marketing::stop_batch(&mut lib.db, id)? {
            return Ok(running);
        }
        if let Some(running) = crate::device_ops::switch_account::unfollow_all::stop_batch(&mut lib.db, id)? {
            return Ok(running);
        }
        cancel_task_row(&mut lib.db, id, mode != Cancellation::TaskOrBatch)
    }).await?;
    cancel_active_ids(&app, &running)?;
    let _=app.emit("tasks_changed",());
    Ok(())
}

pub(crate) fn cancel_active_ids(app: &AppHandle, running: &[i64]) -> Result<(), String> {
    if running.is_empty() {
        return Ok(());
    }
    let registry=app.state::<Warmups>();
    for (id,token) in registry.0.lock().map_err(err)?.values() {
        if running.contains(id) {
            token.cancel();
        }
    }
    Ok(())
}

#[cfg(test)]
fn claim(db:&mut Connection,online:&[String],physical:&serde_json::Value)->Result<Vec<(i64,String,String,String)>,String>{
    let mut busy=db.prepare("SELECT DISTINCT serial FROM warmup_tasks WHERE state IN ('running','cancelling')").map_err(err)?;
    let busy_serials=busy.query_map([],|r|r.get::<_,String>(0)).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    drop(busy);
    let available=online.iter().filter(|s|!busy_serials.contains(s)).cloned().collect::<Vec<_>>();
    claim_available(db,&available,physical,true,&mut Vec::new())
}
fn claim_available(db:&mut Connection,online:&[String],physical:&serde_json::Value,auto_tick:bool,events:&mut Vec<serde_json::Value>)->Result<Vec<(i64,String,String,String)>,String>{
    for scheduler in [super::plans::schedule,crate::feed::schedule::schedule] {
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        match scheduler(&tx) {
            Ok(())=>tx.commit().map_err(err)?,
            Err(e)=>log::error!("Planner error: {e}"),
        }
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    match crate::templates::schedule(&tx,physical) {
        Ok(fired)=>{tx.commit().map_err(err)?;events.extend(fired);}
        Err(error)=>{drop(tx);log::error!("Schedule template error: {error}");}
    }
    let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
    // Resolve a running wireless transport when its hardware identity becomes available.
    tx.execute("INSERT OR IGNORE INTO profile_task_devices(task,physical)
        SELECT t.id,p.value FROM warmup_tasks t JOIN json_each(?) p ON p.key=t.serial
        WHERE t.state IN ('running','cancelling')", [physical.to_string()]).map_err(err)?;
    if auto_tick { tx.execute("UPDATE warmup_tasks SET finished=NULL,state='pending',message='Auto retry scheduled by scheduler', due=unixepoch()+5+abs(random()%56) WHERE state='failed' AND coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'') NOT IN ('auto_reply','super_marketing')
          AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL
          AND coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.device_diagnostic.options.mode'),'')<>'interactive'
          AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.apk_install') IS NULL
          AND NOT EXISTS(SELECT 1 FROM account_switch_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND permit IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed')
          AND NOT EXISTS(SELECT 1 FROM publication_attempt WHERE task=id AND phase<>'retry') AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND state IN ('armed','operator_confirmed','unresolved')) AND (SELECT auto_retry FROM warmup_queue_options)
          AND (message IS NULL OR (message NOT IN ('cancel',?1) AND instr(message,'[no_material]')=0 AND instr(message,'[account_paused]')=0))
          AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",[super::AGENT_CONNECTION_LOST]).map_err(err)?; }
    let mut rows = {
        let mut stmt=tx.prepare("SELECT id,serial,config,(SELECT token FROM activity_session WHERE task=id) FROM warmup_tasks WHERE id IN (
              SELECT id FROM (SELECT p.id, row_number() OVER (PARTITION BY coalesce((SELECT value FROM json_each(?2) WHERE key=p.serial),p.serial) ORDER BY coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.priority'),0) DESC,
                coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.username')=(SELECT json_extract(CASE WHEN json_valid(h.config) THEN h.config ELSE '{}' END,'$.username') FROM warmup_tasks h WHERE coalesce((SELECT physical FROM profile_task_devices WHERE task=h.id),(SELECT value FROM json_each(?2) WHERE key=h.serial),h.serial)=coalesce((SELECT value FROM json_each(?2) WHERE key=p.serial),p.serial) AND h.state<>'pending' ORDER BY id DESC LIMIT 1),0) DESC,
                CASE WHEN (SELECT random_order FROM warmup_queue_options) THEN random() ELSE p.id END DESC) AS seq FROM warmup_tasks p WHERE p.state IN ('pending','running')
              AND json_type(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.super_marketing_parent') IS NULL
              AND json_type(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.campaign_review') IS NULL
              AND (json_type(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.campaign_review_after_readback') IS NULL
                OR EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=p.id AND t.state='uncertain'))
              AND (p.state='pending' OR json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.script') NOT IN ('switch_account','login','follow','unfollow','view','like','favorite','comment','repost','super_marketing') OR json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.script') IS NULL)
              AND NOT EXISTS(SELECT 1 FROM publication_attempt a WHERE a.task=p.id AND a.phase<>'retry') AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=p.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=p.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=p.id AND state IN ('armed','operator_confirmed','unresolved')) AND ((coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.script'),'')<>'post'
                   AND NOT(coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.script'),'') IN ('boost_comment','message','match_accounts','scrape_users','login','follow_back','follow','unfollow','view','like','favorite','comment','repost','super_marketing')
                           AND coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.source'),'ui') IN ('api','mcp')))
                  OR (SELECT agent FROM feed_access WHERE id=1)) AND (coalesce(json_extract(CASE WHEN json_valid(p.config) THEN p.config ELSE '{}' END,'$.script'),'')<>'auto_reply' OR json_extract(p.config,'$.manual_conversation') IS NOT NULL OR (SELECT paused=0 FROM auto_reply_settings WHERE id=1)) AND (CASE WHEN typeof(p.due)='text' THEN p.due<datetime('now','localtime') ELSE p.due<unixepoch() END) AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=p.id),0)<(SELECT max_retry_count FROM warmup_queue_options) OR EXISTS(SELECT 1 FROM account_match_review WHERE task=p.id AND phase='queued')
                   OR EXISTS(SELECT 1 FROM account_login_attempt WHERE task=p.id AND phase IN ('staged','armed','operator'))
                   OR EXISTS(SELECT 1 FROM follow_back_action WHERE task=p.id AND outcome='armed')
                   OR EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=p.id AND outcome='armed')
                   OR EXISTS(SELECT 1 FROM post_action_attempt WHERE task=p.id AND outcome='armed')
                   OR EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=p.id AND t.state='uncertain')) AND (p.serial IN (SELECT value FROM json_each(?1)) OR p.serial IN (SELECT value FROM json_each(?2) WHERE key IN (SELECT value FROM json_each(?1))))
              AND NOT EXISTS(SELECT 1 FROM profile_leases l WHERE l.serial=p.serial
                OR l.serial=(SELECT value FROM json_each(?2) WHERE key=p.serial)
                OR (instr(p.serial,':')>0 AND NOT EXISTS(SELECT 1 FROM json_each(?2) WHERE key=p.serial)))
              ) WHERE seq=1) ORDER BY id").map_err(err)?;
        let rows = stmt
            .query_map(params![serde_json::to_string(online).map_err(err)?,physical.to_string()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)?
    };
    for (id, serial, _, session) in &mut rows {
        if let Some(fresh)=tx.query_row("UPDATE activity_session SET token=lower(hex(randomblob(16))) WHERE task=?1 AND EXISTS(
            SELECT 1 FROM warmup_tasks WHERE id=?1 AND
            json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script') IN ('switch_account','login','follow_back','follow','unfollow','view','like','favorite','comment','repost','super_marketing')) RETURNING token",
            [&*id],|row|row.get::<_,String>(0)).optional().map_err(err)? {
            *session=fresh;
        }
        let (id, serial)=(&*id,&*serial);
        if let Some(device)=physical.get(serial).and_then(|v|v.as_str()).or_else(||physical.as_object()?.values().find_map(|v|v.as_str().filter(|p|p==serial))) {
            tx.execute("INSERT OR IGNORE INTO profile_task_devices(task,physical) VALUES(?,?)",params![id,device]).map_err(err)?;
        }
        tx.execute("INSERT INTO warmup_retries(task,count) SELECT id,1 FROM warmup_tasks WHERE id=? AND state='pending' AND NOT EXISTS(SELECT 1 FROM account_match_review WHERE task=warmup_tasks.id AND phase='queued')
            AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id AND phase IN ('staged','armed','operator'))
            AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND outcome='armed')
            AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed')
            AND NOT EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=warmup_tasks.id AND t.state='uncertain') ON CONFLICT(task) DO UPDATE SET count=count+1",[id]).map_err(err)?;
        tx.execute(
            "UPDATE warmup_tasks SET state='running',message='running',finished=NULL,started=unixepoch() WHERE id=?",
            [id],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(rows.into_iter().map(|(id,stored,config,session)|{
        let transport=online.iter().find(|s|s.as_str()==stored).or_else(||
            online.iter().find(|s|physical.get(*s).and_then(|v|v.as_str())==Some(&stored)));
        (id,transport.cloned().unwrap_or(stored),config,session)
    }).collect())
}

fn pause_blocked(db: &Connection, id: i64, reason: &str, aliases:&serde_json::Value) -> Result<String, String> {
    if reason.contains("[account_paused]")
        || ![
            "instagram challenge required",
            "instagram account suspended",
        ]
        .iter()
        .any(|s| reason.to_lowercase().contains(s))
    {
        return Ok(reason.to_owned());
    }
    let enabled: bool = db
        .query_row(
            "SELECT auto_pause_blocked FROM warmup_queue_options",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !enabled {
        return Ok(reason.to_owned());
    }
    let user: Option<String> = db
        .query_row(
            "SELECT json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.username') FROM warmup_tasks WHERE id=?",
            [id],
            |r| r.get(0),
        )
        .map_err(err)?;
    let Some(user) = user.filter(|s| !s.trim().is_empty()) else {
        return Ok(reason.to_owned());
    };
    let (platform,serial):(String,String)=db.query_row("SELECT platform,serial FROM task_rows WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
    let physical:String=db.query_row("SELECT physical FROM profile_task_devices WHERE task=?",[id],|r|r.get(0)).optional().map_err(err)?
        .unwrap_or_else(||aliases.get(&serial).and_then(|v|v.as_str()).unwrap_or(&serial).to_owned());
    let mut equivalent=aliases.as_object().into_iter().flatten().filter(|(_,value)|value.as_str()==Some(&physical)).map(|(key,_)|key.clone()).collect::<Vec<_>>();
    equivalent.extend([physical.clone(),serial.clone()]);
    let devices=serde_json::json!(equivalent).to_string();
    let mut account:Option<(i64,i64)>=db.query_row("SELECT id,status FROM account WHERE username=? AND platform=? AND device=? ORDER BY status,id LIMIT 1",params![user,platform,physical],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?;
    if account.is_none() {
        let mut stmt = db
            .prepare(
                "SELECT id,status FROM account WHERE username=? AND platform=? LIMIT 2",
            )
            .map_err(err)?;
        let candidates = stmt
            .query_map(params![user,platform], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        if candidates.len() == 1 {
            account = Some(candidates[0]);
        }
    }
    let Some((account_id, status)) = account else {
        return Ok(reason.to_owned());
    };
    if status == 0 {
        db.execute("UPDATE account SET status=1 WHERE id=?", [account_id])
            .map_err(err)?;
    }
    let message = format!("[account_paused] {reason}");
    db.execute("UPDATE warmup_tasks SET state='failed',message=?,finished=unixepoch() WHERE (coalesce((SELECT physical FROM profile_task_devices WHERE task=warmup_tasks.id),serial) IN (SELECT value FROM json_each(?))) AND id<>? AND id IN (SELECT id FROM task_rows WHERE platform=?) AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.username')=? AND state='pending'",params![format!("[account_paused] skipped: account paused after task #{id} failed: {}",reason.trim().chars().take(200).collect::<String>()),devices,id,platform,user]).map_err(err)?;
    db.execute("UPDATE warmup_tasks SET message='[account_paused] ' || coalesce(message,'') WHERE (coalesce((SELECT physical FROM profile_task_devices WHERE task=warmup_tasks.id),serial) IN (SELECT value FROM json_each(?))) AND id<>? AND id IN (SELECT id FROM task_rows WHERE platform=?) AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.username')=? AND state='failed' AND coalesce(message,'')<>'cancel' AND instr(coalesce(message,''),'[account_paused]')=0 AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",params![devices,id,platform,user]).map_err(err)?;
    Ok(message)
}

pub(crate) fn official_package(package: &str) -> bool {
    matches!(
        package,
        "com.zhiliaoapp.musically"
            | "com.ss.android.ugc.trill"
            | "com.instagram.android"
            | "com.instagram.barcelona"
    )
}
pub(crate) fn clone_packages<'a>(listing: &'a str, prefix: &str) -> impl Iterator<Item = &'a str> {
    let prefix = prefix.trim().to_owned();
    listing
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .filter(move |p| !prefix.is_empty() && p.starts_with(&prefix) && !official_package(p))
}

fn enqueue_clones(
    db: &mut Connection,
    parent: i64,
    _serial: &str,
    mut settings: Settings,
    listing: &str,
    session:Option<&str>,
) -> Result<(), String> {
    let tx = db.transaction().map_err(err)?;
    let closed = tx.execute("UPDATE warmup_tasks SET state='completed',message='expanded to child tasks',finished=unixepoch() WHERE id=?1 AND state='running' AND (?2 IS NULL OR EXISTS(SELECT 1 FROM activity_session WHERE task=?1 AND token=?2))",params![parent,session]).map_err(err)?;
    if closed == 0 {
        return Ok(());
    }
    let source:String=tx.query_row("SELECT CASE WHEN json_valid(config) THEN coalesce(json_extract(config,'$.source'),'') ELSE 'ui' END FROM warmup_tasks WHERE id=?",[parent],|r|r.get(0)).unwrap_or_else(|_|"ui".into());
    settings.expand_clone_packages = false;
    for package in clone_packages(listing, &settings.clone_package_prefix) {
        settings.package = package.to_owned();
        if let Err(error) = tx.execute(
            "INSERT INTO warmup_tasks(serial,config,due,message) VALUES((SELECT serial FROM warmup_tasks WHERE id=?),?,?,'child task')",
            params![
                parent,
                {let mut v=serde_json::to_value(&settings).map_err(err)?;v["source"]=serde_json::json!(source);v.to_string()},
                i64::try_from(settings.start_at.unwrap_or(0)).map_err(err)?
            ],
        ) {
            eprintln!("Failed to create a problem for the {package} package : {error}");
        }
    }
    tx.commit().map_err(err)
}

async fn dispatch(app: &AppHandle,auto_tick:bool) -> Result<(), String> {
    let mut online = app
        .state::<crate::adb::OnlineDevices>()
        .0
        .lock()
        .await
        .clone();
    let detected = online.clone();
    {
        let active=app.state::<Warmups>();
        let workers=active.0.lock().map_err(err)?;
        online.retain(|s| !workers.contains_key(s));
    }
    let cache=app.state::<crate::adb::DeviceCache>();
    let physical=serde_json::Value::Object(cache.0.lock().await.iter()
        .map(|((serial,_),id)|(serial.clone(),serde_json::Value::String(id.clone()))).collect());
    let active=app.state::<Warmups>();
    let occupied=active.0.lock().map_err(err)?.keys().map(|s|
        physical.get(s).and_then(|v|v.as_str()).unwrap_or(s).to_owned()).collect::<std::collections::HashSet<_>>();
    online.retain(|s|!occupied.contains(physical.get(s).and_then(|v|v.as_str()).unwrap_or(s)));
    let claim_aliases=physical.clone();
    let active_ids=active.0.lock().map_err(err)?.values().map(|(id,_)|*id).collect::<Vec<_>>();
    let (tasks,events)=library(app.clone(),move|lib|{
        let mut events=Vec::new();
        crate::feed::delivery::recover(lib,&active_ids)?;
        crate::delete_reels::ledger::recover(&mut lib.db,&active_ids)?;
        crate::boost_comments::ledger::recover(&mut lib.db,&active_ids)?;
        crate::threads_messages::ledger::recover(&mut lib.db,&active_ids)?;
        crate::device_ops::switch_account::recover(&lib.db,&active_ids)?;
        crate::device_ops::switch_account::login::recover(&lib.db,&active_ids)?;
        crate::device_ops::switch_account::follow_back::recover(&mut lib.db,&active_ids)?;
        crate::device_ops::switch_account::unfollow_all::recover_scheduled(&lib.db,&active_ids)?;
        crate::device_ops::switch_account::profile_actions::recover(&mut lib.db,&active_ids)?;
        crate::device_ops::switch_account::post_actions::recover(&mut lib.db,&active_ids)?;
        crate::device_ops::switch_account::super_marketing::recover(&mut lib.db,&active_ids)?;
        if auto_tick {
            if let Err(error)=crate::auto_reply::desk::recover(&mut lib.db,&active_ids) {
                log::error!("Auto-response recovery: {error}");
            }
            let aliases = claim_aliases.as_object().into_iter().flatten()
                .filter_map(|(transport, value)| Some((transport.clone(), value.as_str()?.to_owned())))
                .collect();
            if let Err(error)=crate::auto_reply::schedule::tick(&mut lib.db,&detected,&aliases) {
                log::error!("Auto Response Planner: {error}");
            }
        }
        let tasks=claim_available(&mut lib.db,&online,&claim_aliases,auto_tick,&mut events)?;
        Ok((tasks,events))
    }).await?;
    for event in events {let _=app.emit("schedule_template_triggered",event);}
    for (id, serial, config, session_key) in tasks {
        let sessions = app.state::<Sessions>();
        let token = sessions.closing.child_token();
        app.state::<Warmups>()
            .0
            .lock()
            .map_err(err)?
            .insert(serial.clone(), (id, token.clone()));
        let _ = app.emit("reload_running_tasks", ());
        let handle = app.clone();
        let aliases=physical.clone();
        sessions.tasks.spawn(async move {
            let attempt=uuid::Uuid::new_v4().to_string();
            let mut completion="Completed";
            let mut task_note=None;
            let mut deleting_reels=false;
            let mut boosting_comment=false;
            let mut sending_threads_message=false;
            let mut switching_account=false;
            let mut logging_in=false;
            let mut following_back=false;
            let mut acting_on_profile=false;
            let mut acting_on_post=false;
            let mut running_campaign=false;
            let result=crate::activity::TASK_SESSION.scope(session_key.clone(),async {
                let mut config:serde_json::Value=serde_json::from_str(&config).map_err(err)?;
                let key=session_key.clone();
                let running=library(handle.clone(),move |lib|lib.db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=? AND state='running')",params![id,key],|r|r.get::<_,bool>(0)).map_err(err)).await?;
                if !running {return Ok(())}
                if matches!(config["script"].as_str(), Some("unfollow_all" | "unFollowAll")) {
                    if config["source"] == "schedule" && config["scheduled_unfollow_scan"].is_object() {
                        task_note = Some(crate::device_ops::switch_account::unfollow_all::run_scheduled_scan(
                            &handle,id,&config,&session_key,&token,
                        ).await?);
                        return Ok(());
                    }
                    return Err("Collect and confirm the current list of subscriptions before launch".into());
                }
                if config["script"]=="auto_reply" {
                    return crate::auto_reply::runner::execute(&handle,id,&serial,config,&session_key,&token).await;
                }
                if config["script"]=="super_marketing" {
                    running_campaign=true;
                    task_note=Some(crate::device_ops::switch_account::super_marketing::run(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"]=="scrape_users" {
                    task_note=Some(crate::scrape_users::execute(&handle,id,&serial,config,&token).await?);
                    return Ok(());
                }
                if config["script"]=="install"&&config.get("apk_install").is_some() {
                    task_note=Some(crate::device_ops::applications::execute_install(&handle,config,&token).await?);
                    return Ok(());
                }
                if config["script"]=="test" {
                    task_note=Some(crate::device_ops::execute_diagnostic(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"]=="match_accounts" {
                    return crate::match_accounts::execute(&handle,id,&serial,config,&token).await;
                }
                if config["script"]=="login" {
                    logging_in=true;
                    task_note=Some(crate::device_ops::switch_account::login::execute(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"].as_str().is_some_and(crate::device_ops::switch_account::post_actions::matches) {
                    acting_on_post=true;
                    task_note=Some(crate::device_ops::switch_account::post_actions::execute(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"].as_str().is_some_and(crate::device_ops::switch_account::profile_actions::matches) {
                    acting_on_profile=true;
                    task_note=Some(crate::device_ops::switch_account::profile_actions::execute(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"]=="follow_back" {
                    following_back=true;
                    task_note=Some(crate::device_ops::switch_account::follow_back::execute(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"]=="switch_account" {
                    switching_account=true;
                    task_note=Some(crate::device_ops::switch_account::execute(&handle,id,config,&session_key,&token).await?);
                    return Ok(());
                }
                if config["script"]=="profile" {
                    if config["expand_profile_prefix"].as_str().is_some_and(|value|!value.is_empty()) {
                        completion="expanded to child tasks";
                    }
                    return crate::threads_profile::execute(&handle,id,&serial,config,&token).await;
                }
                if matches!(config["source"].as_str(),Some("api"|"mcp")) {
                    let stored=library(handle.clone(),move |lib|{
                        lib.db.query_row("SELECT script_config FROM api_task_params WHERE task_id=?",[id],|r|r.get::<_,String>(0)).optional().map_err(err)
                    }).await?;
                    if let Some(snapshot)=stored.and_then(|raw|serde_json::from_str::<serde_json::Map<String,serde_json::Value>>(&raw).ok()){
                        if config["script"]=="message" {
                            crate::threads_messages::restore_snapshot(&mut config,snapshot);
                        } else {
                            if config["script"]=="post"{
                                if let Some(profile)=config["profile"].as_object_mut(){profile.extend(snapshot.clone());}
                            }
                            for (key,value) in snapshot {
                                if config["script"]=="custom_script" && !crate::custom_scripts::external_field(&key) {continue;}
                                if config["script"]=="boost_comment" && !crate::boost_comments::field(&key) {continue;}
                                if !matches!(key.as_str(),"platform"|"package"|"script"|"source"|"external_warmup"|"profile"){config[key]=value;}
                            }
                        }
                    }
                }
                if config["script"]=="custom_script" {
                    if crate::custom_scripts::expanding(&config) { completion="expanded to child tasks"; }
                    return crate::custom_scripts::execute(&handle,id,&serial,config,&token).await;
                }
                if config["script"]=="message" {
                    sending_threads_message=true;
                    if crate::threads_messages::expanding(&config) { completion="expanded to child tasks"; }
                    return crate::threads_messages::execute(&handle,id,&serial,config,&token).await;
                }
                if config["script"]=="boost_comment" {
                    boosting_comment=true;
                    if crate::boost_comments::expanding(&config) { completion="expanded to child tasks"; }
                    return crate::boost_comments::execute(&handle,id,&serial,config,&token).await;
                }
                if config["script"]=="delete_reel" {
                    deleting_reels=true;
                    if crate::delete_reels::expanding(&config) { completion="expanded to child tasks"; }
                    return crate::delete_reels::execute(&handle,id,&serial,config,&token).await;
                }
                if config["script"]=="post" {
                    if let Some(raw)=config.as_object_mut().and_then(|obj|obj.remove("external_profile")){
                        let platform=if config["platform"]=="threads"{super::Platform::Threads}else{super::Platform::Instagram};
                        let profile=crate::feed::media::Profile::decode_for(raw,platform)?;
                        profile.validate()?;
                        config["profile"]=serde_json::to_value(profile).map_err(err)?;
                    }
                    if config["platform"]=="threads" || matches!(config["profile"]["placement"].as_str(),Some("story"|"reel")) {
                        let platform=if config["platform"]=="threads"{super::Platform::Threads}else{super::Platform::Instagram};
                        let profile=crate::feed::media::Profile::decode_for(config["profile"].take(),platform)?;
                        config["profile"]=serde_json::to_value(profile).map_err(err)?;
                    }
                    let story=matches!(config["profile"]["placement"].as_str(),Some("story"|"reel")) && config["platform"]!="threads";
                    let journal=crate::feed::delivery::Attempt{database:handle.path().app_data_dir().map_err(err)?.join("materials.sqlite3"),id,token:attempt.clone()};
                    let run=crate::feed::delivery::ATTEMPT.scope(journal,crate::feed::execute(&handle,id,&serial,serde_json::from_value(config).map_err(err)?,&token));
                    return if story {crate::task_settings::STORY_DEVICE.scope((handle.clone(),serial.clone()),run).await}else{run.await};
                }
                let settings:Settings=if config["external_warmup"]==true {
                    external_settings(config)?
                } else {serde_json::from_value(config).map_err(err)?};
                if settings.expand_clone_packages {
                    let listing = tokio::select! {
                        _ = token.cancelled() => return Ok(()),
                        result = crate::adb::run(Some(&serial), &["shell","pm","list","packages"]) => result.map_err(|e|{format!("crashed[exit=1]: Script failed: {e}")})?
                    };
                    let device = serial.clone();
                    let key=session_key.clone();
                    return library(handle.clone(), move |lib| enqueue_clones(&mut lib.db,id,&device,settings,&listing,Some(&key))).await;
                }
                let history=crate::activity::WarmupSession{app:handle.clone(),token:session_key.clone(),serial:aliases.get(&serial).and_then(|v|v.as_str()).unwrap_or(&serial).into(),platform:settings.platform};
                crate::activity::WARMUP.scope(history,execute(&handle,id,&serial,&settings,&token)).await
            }).await;
            let (state,message)=match result {
                _ if token.is_cancelled()=>("cancelled","cancel".to_owned()),
                Ok(())=>("completed",task_note.unwrap_or_else(||completion.to_owned())),
                Err(e)=>("failed",e),
            };
            let detail=message.clone();
            let saved=library(handle.clone(),move |lib|{
                let tx=lib.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
                let current=tx.query_row("SELECT state FROM warmup_tasks t JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=?",params![id,session_key],|r|r.get::<_,String>(0)).optional().map_err(err)?;
                crate::auto_reply::desk::release_reserved(&tx,id,&session_key)?;
                if !matches!(current.as_deref(),Some("running"|"cancelling")) {return Ok(());}
                let state=if current.as_deref()==Some("cancelling"){"cancelled"}else{state};
                let (state, detail) = if deleting_reels {
                    let detail = if state == "completed" { completion } else { detail.as_str() };
                    crate::delete_reels::ledger::settle(&tx,id,state,detail)?
                } else if sending_threads_message {
                    crate::threads_messages::ledger::settle(&tx,id,state,&detail)?
                } else if boosting_comment {
                    crate::boost_comments::ledger::settle(&tx,id,state,&detail)?
                } else if logging_in {
                    crate::device_ops::switch_account::login::settle(&tx,id,state,&detail)?
                } else if acting_on_post {
                    crate::device_ops::switch_account::post_actions::settle(&tx,id,state,&detail)?
                } else if acting_on_profile {
                    crate::device_ops::switch_account::profile_actions::settle(&tx,id,state,&detail)?
                } else if following_back {
                    crate::device_ops::switch_account::follow_back::settle(&tx,id,state,&detail)?
                } else if switching_account {
                    crate::device_ops::switch_account::settle(&tx,id,state,&detail)?
                } else if running_campaign {
                    crate::device_ops::switch_account::super_marketing::settle(&tx,id,state,&detail)?
                } else {
                    let state=crate::feed::delivery::settle(&tx,id,&attempt,state)?;
                    let detail=match state.as_str(){
                    "failed"=>pause_blocked(&tx,id,&detail,&aliases)?,
                    "uncertain"=>format!("Delivery not confirmed.{detail}"),
                    "completed"=>detail,
                    _=>detail,
                    };
                    (state, detail)
                };
                tx.execute("UPDATE warmup_tasks SET state=?1,message=?2,finished=CASE WHEN state='cancelling' AND message='cancel' THEN coalesce(finished,unixepoch()) ELSE unixepoch() END WHERE id=?3",params![state,detail,id]).map_err(err)?;
                if switching_account || logging_in || following_back || acting_on_profile || acting_on_post || running_campaign {
                    tx.commit().map_err(err)?;
                    if let Err(error)=crate::activity::task_message(&lib.db,id,&session_key,&detail) {
                        log::warn!("Failed to record the result of switching {id} : {error}");
                    }
                } else {
                    tx.execute("INSERT INTO warmup_task_log(task_id,message) VALUES(?,?)",params![id,detail]).map_err(err)?;
                    tx.commit().map_err(err)?;
                }
                crate::feed::delivery::cleanup(lib)?;
                Ok(())
            }).await;
            if let Ok(mut active)=handle.state::<Warmups>().0.lock(){
                if active.get(&serial).is_some_and(|(active_id,_)| *active_id == id) { active.remove(&serial); }
            }
            let _=handle.emit("warmup_finished",serde_json::json!({"serial":serial,"message":saved.err().unwrap_or(message)}));
        });
    }
    Ok(())
}

pub async fn run(app: AppHandle) {
    let export_directory=crate::scrape_users::directory(&app);
    let ready=library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        if let Err(error)=export_directory.and_then(|folder|crate::scrape_users::recover(&mut lib.db,&folder)){
            log::warn!("Restoration of unloadings: {error}");
        }
        crate::auto_reply::desk::recover(&mut lib.db,&[])?;
        crate::feed::delivery::recover(lib,&[])?;
        crate::delete_reels::ledger::recover(&mut lib.db,&[])?;
        crate::boost_comments::ledger::recover(&mut lib.db,&[])?;
        crate::threads_messages::ledger::recover(&mut lib.db,&[])?;
        crate::device_ops::switch_account::recover(&lib.db,&[])?;
        crate::device_ops::switch_account::login::recover(&lib.db,&[])?;
        crate::device_ops::switch_account::follow_back::recover(&mut lib.db,&[])?;
        crate::device_ops::switch_account::unfollow_all::recover_scheduled(&lib.db,&[])?;
        crate::device_ops::switch_account::profile_actions::recover(&mut lib.db,&[])?;
        crate::device_ops::switch_account::post_actions::recover(&mut lib.db,&[])?;
        crate::device_ops::switch_account::super_marketing::recover(&mut lib.db,&[])?;
        lib.db.execute("UPDATE warmup_tasks SET state='cancelled',finished=CASE WHEN message='cancel' THEN coalesce(finished,unixepoch()) ELSE unixepoch() END,message='cancel' WHERE state='cancelling' AND NOT EXISTS(SELECT 1 FROM publication_attempt WHERE task=id)",[]).map_err(err)?;
        lib.db.execute("UPDATE warmup_tasks SET state='failed' WHERE state='running' AND NOT EXISTS(SELECT 1 FROM publication_attempt WHERE task=id)",[]).map_err(err)?;
        if let Err(e)=lib.db.execute("UPDATE warmup_tasks SET state='failed',message='orphan: reset on startup',finished=unixepoch() WHERE state='running' AND NOT EXISTS(SELECT 1 FROM publication_attempt WHERE task=id)",[]){eprintln!("Failed to reset orphan running tasks: {e}");}
        Ok(())
    }).await;
    if let Err(e) = ready {
        eprintln!("Warm-up queue: {e}");
        return;
    }
    let closing = app.state::<Sessions>().closing.clone();
    let mut retry_at=tokio::time::Instant::now();
    while !closing.is_cancelled() {
        let auto_tick=tokio::time::Instant::now()>=retry_at;
        if auto_tick {retry_at=tokio::time::Instant::now()+Duration::from_secs(5)}
        if let Err(e) = dispatch(&app,auto_tick).await {
            eprintln!("Warm-up queue: {e}");
        }
        tokio::select! {_=closing.cancelled()=>break,_=sleep(Duration::from_secs(1))=>{}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_retry_leaves_a_disconnected_warmup_stopped() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db.execute("UPDATE warmup_queue_options SET auto_retry=1", []).unwrap();
        for (id, message) in [(1, super::super::AGENT_CONNECTION_LOST), (2, "temporary error")] {
            db.execute(
                "INSERT INTO warmup_tasks(id,serial,config,due,state,message) VALUES(?,'fixture','{}',0,'failed',?)",
                params![id,message],
            ).unwrap();
        }
        claim(&mut db, &["fixture".into()], &serde_json::json!({})).unwrap();
        let state = |id| db.query_row("SELECT state FROM warmup_tasks WHERE id=?", [id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(state(1), "failed");
        assert_eq!(state(2), "pending");
    }

    #[test]
    fn external_stop_cannot_cancel_the_new_task_on_a_completed_tasks_device() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db.execute_batch("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES
            (17,'fixture','{}',0,'running'), (23,'fixture','{}',0,'pending');").unwrap();
        let state = |db: &Connection, id| db.query_row(
            "SELECT state FROM warmup_tasks WHERE id=?", [id], |row| row.get::<_, String>(0)
        ).unwrap();
        assert_eq!(state(&db, 17), "running");
        db.execute_batch("UPDATE warmup_tasks SET state='completed' WHERE id=17;
            UPDATE warmup_tasks SET state='running' WHERE id=23;").unwrap();
        assert_eq!(cancel_task_row(&mut db, 17, true).unwrap_err(), TASK_NOT_RUNNING);
        assert_eq!(state(&db, 17), "completed");
        assert_eq!(state(&db, 23), "running");
        assert_eq!(cancel_task_row(&mut db, 23, true).unwrap(), [23]);
        assert_eq!(state(&db, 23), "cancelling");
    }
    #[test]
    fn external_warmup_distinguishes_missing_probabilities_from_explicit_zero(){
        use serde_json::json;
        for (platform,default) in [("instagram",10),("threads",0)] {
            let settings=|value| external_settings(value).unwrap();
            assert_eq!(settings(json!({"platform":platform})).like,default);
            for value in [json!(0),json!("0"),json!("+0")]{
                assert_eq!(settings(json!({"platform":platform,"like_probable":value})).like,0);
            }
            assert_eq!(settings(json!({"platform":platform,"follow_probable":"1.0","floow_probable":"75"})).follow,default);
            assert_eq!(settings(json!({"platform":platform,"follow_probable":null,"floow_probable":"75"})).follow,75);
            let external=settings(json!({"platform":platform,"start_at":"memo","before_task_wait_secs":"5","min_duration":0,"max_duration":0}));
            assert_eq!((external.start_at,external.before_task_wait_secs),(None,5));
            assert_eq!((external.view_min,external.view_max),(u64::from(platform=="threads"),u64::from(platform=="threads")));
            let parsed=settings(json!({"platform":platform,"like_probable":"025","min_duration":"+20","task_duration":"900"}));
            assert_eq!((parsed.like,parsed.view_min,parsed.minutes_min),(25,20,15.0));
            assert_eq!(settings(json!({"platform":platform,"like_probable":" 25 "})).like,default);
        }
    }

    #[test]
    fn expansion_preserves_package_order_duplicates_and_filters_official_apps() {
        let listing = " package:com.instagram.z  \npackage:com.instagram.android\npackage:com.instagram.a\npackage:com.instagram.barcelona\npackage:com.instagram.z\nnoise";
        assert_eq!(
            clone_packages(listing, "com.instagram.").collect::<Vec<_>>(),
            ["com.instagram.z", "com.instagram.a", "com.instagram.z"]
        );
        assert_eq!(clone_packages(listing, "missing").count(), 0);
    }

    #[test]
    fn external_comment_actions_wait_for_the_agent_and_for_the_bound_physical_phone() {
        let mut db=Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db.execute("UPDATE feed_access SET agent=0 WHERE id=1",[]).unwrap();
        db.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES('A','{\"script\":\"boost_comment\",\"source\":\"api\"}',0)",[]).unwrap();
        assert!(claim(&mut db,&["TCP1".into()],&serde_json::json!({"TCP1":"A"})).unwrap().is_empty());
        db.execute("UPDATE feed_access SET agent=1 WHERE id=1",[]).unwrap();
        assert!(claim(&mut db,&["TCP1".into()],&serde_json::json!({"TCP1":"B"})).unwrap().is_empty());
        let jobs=claim(&mut db,&["TCP1".into(),"TCP2".into()],&serde_json::json!({"TCP1":"B","TCP2":"A"})).unwrap();
        assert_eq!(jobs.len(),1);
        assert_eq!(jobs[0].1,"TCP2");
    }

    #[test]
    fn retries_follow_the_recorded_phone_when_a_wifi_address_is_reused() {
        let mut db=Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES('TCP1','{}',0)",[]).unwrap();
        let job=claim(&mut db,&["TCP1".into()],&serde_json::json!({"TCP1":"A"})).unwrap();
        assert_eq!(job[0].1,"TCP1");
        let id=job[0].0;
        for online in [vec!["TCP2".to_owned()],vec!["TCP1".to_owned(),"TCP2".to_owned()]] {
            db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=?",[id]).unwrap();
            let jobs=claim(&mut db,&online,&serde_json::json!({"TCP1":"B","TCP2":"A"})).unwrap();
            assert_eq!((jobs[0].0,jobs[0].1.as_str()),(id,"TCP2"));
            let owner:String=db.query_row("SELECT serial FROM task_rows WHERE id=?",[id],|row|row.get(0)).unwrap();
            assert_eq!(owner,"A");
        }
    }

    #[test]
    fn wireless_claim_groups_legacy_and_physical_ids_on_one_transport() {
        let mut db=Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        for serial in ["REAL","TCP"] {
            db.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES(?,'{}',0)",[serial]).unwrap();
        }
        let online=["TCP".to_owned()];
        let aliases=serde_json::json!({"TCP":"REAL"});
        for _ in 0..2 {
            let jobs=claim(&mut db,&online,&aliases).unwrap();
            assert_eq!(jobs.len(),1);
            assert_eq!(jobs[0].1,"TCP");
            db.execute("UPDATE warmup_tasks SET state='completed' WHERE id=?",[jobs[0].0]).unwrap();
        }
    }

    #[test]
    fn standalone_switch_orphan_holds_until_manual_readback_with_a_fresh_session() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due) VALUES(1,'A','{\"script\":\"switch_account\"}',0)", []).unwrap();
        db.execute("UPDATE warmup_queue_options SET auto_retry=1", []).unwrap();
        let online = ["A".to_owned()];
        let physical = serde_json::json!({});
        let first = claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap();
        assert_eq!(first.len(), 1);
        let old = &first[0].3;
        db.execute("INSERT INTO account_switch_attempt(task,session,phase) VALUES(1,?,'armed')", [old]).unwrap();
        assert!(claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap().is_empty());
        crate::device_ops::switch_account::recover(&db, &[1]).unwrap();
        assert_eq!(db.query_row("SELECT state FROM warmup_tasks WHERE id=1",[],|row|row.get::<_,String>(0)).unwrap(),"running");
        crate::device_ops::switch_account::recover(&db, &[]).unwrap();
        assert_eq!(db.query_row("SELECT state FROM warmup_tasks WHERE id=1",[],|row|row.get::<_,String>(0)).unwrap(),"failed");
        assert!(claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap().is_empty());
        db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", []).unwrap();
        let retry = claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap();
        assert_eq!(retry.len(), 1);
        assert_ne!(&retry[0].3,old);
        assert_eq!(db.query_row("SELECT session FROM account_switch_attempt WHERE task=1",[],|row|row.get::<_,String>(0)).unwrap(),*old);
    }

    #[test]
    fn post_actions_issue_a_new_session_only_after_manual_readback() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        let config = serde_json::json!({"script":"comment","source":"mcp",
            "post_action":{"post":{"url":"https://www.threads.com/t/ABC123/"}}}).to_string();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due) VALUES(1,'REAL',?,0)",[config]).unwrap();
        db.execute("UPDATE warmup_queue_options SET auto_retry=1,max_retry_count=1",[]).unwrap();
        db.execute("UPDATE feed_access SET agent=1",[]).unwrap();
        let online = ["REAL".to_owned()];
        let physical = serde_json::json!({});
        let first = claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
        let old = &first[0].3;
        db.execute("INSERT INTO post_action_attempt(task,session,platform,owner,post,action,permit,outcome)
            VALUES(1,?,'threads','owner','ABC123','comment','permit','armed')",[old]).unwrap();
        db.execute("UPDATE warmup_tasks SET started=0,state='cancelling' WHERE id=1",[]).unwrap();
        crate::device_ops::switch_account::post_actions::recover(&mut db,&[]).unwrap();
        assert!(claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap().is_empty());
        assert_eq!(crate::tasks::retry_all_rows(&db).unwrap(),0);
        assert_eq!(crate::tasks::retry_task_row(&db,1,"OTHER").unwrap(),1);
        let retry = claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
        assert_eq!(retry.len(),1);
        assert_eq!(retry[0].1,"REAL");
        assert_ne!(&retry[0].3,old);
        let proof: (String,String,i64) = db.query_row("SELECT a.session,a.outcome,r.count FROM post_action_attempt a
            JOIN warmup_retries r ON r.task=a.task",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(proof,(old.to_owned(),"armed".into(),1));
    }

    #[test]
    fn profile_actions_only_claim_held_rows_after_manual_verification_request() {
        for action in ["follow","unfollow"] {
            let mut db=Connection::open_in_memory().unwrap();
            initialize(&db).unwrap();
            let config=serde_json::json!({"script":action,"source":"api","profile_action":{"recipient":"peer"}}).to_string();
            db.execute("INSERT INTO warmup_tasks(id,serial,config,due) VALUES(1,'REAL',?,0)",[config]).unwrap();
            db.execute("UPDATE warmup_queue_options SET auto_retry=1,max_retry_count=1",[]).unwrap();
            db.execute("UPDATE feed_access SET agent=0",[]).unwrap();
            let online=["REAL".to_owned()];
            let physical=serde_json::json!({});
            assert!(claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap().is_empty());
            db.execute("UPDATE feed_access SET agent=1",[]).unwrap();
            let first=claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
            let old=&first[0].3;
            db.execute("INSERT INTO profile_action_attempt(task,account,recipient,session,permit,outcome) VALUES(1,7,'peer',?,'permit','armed')",[old]).unwrap();
            db.execute("UPDATE warmup_tasks SET started=0,state='cancelling' WHERE id=1",[]).unwrap();
            crate::device_ops::switch_account::profile_actions::recover(&mut db,&[]).unwrap();
            assert!(claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap().is_empty());
            assert_eq!(crate::tasks::retry_all_rows(&db).unwrap(),0);
            assert_eq!(crate::tasks::retry_task_row(&db,1,"OTHER").unwrap(),1);
            let retry=claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
            assert_eq!(retry.len(),1);
            assert_eq!(retry[0].1,"REAL");
            assert_ne!(&retry[0].3,old);
            let proof:(String,String,i64)=db.query_row("SELECT a.session,a.outcome,r.count FROM profile_action_attempt a JOIN warmup_retries r ON r.task=a.task",[],
                |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
            assert_eq!(proof,(old.to_owned(),"armed".into(),1));
        }
    }

    #[test]
    fn follow_back_claim_preserves_armed_action_but_rotates_session() {
        for operation in ["follow","message"] {
            let mut db=Connection::open_in_memory().unwrap();
            initialize(&db).unwrap();
            db.execute("INSERT INTO warmup_tasks(id,serial,config,due) VALUES(1,'A','{\"script\":\"follow_back\"}',0)", []).unwrap();
            db.execute("UPDATE warmup_queue_options SET auto_retry=1,max_retry_count=1",[]).unwrap();
            let online=["A".to_owned()];
            let physical=serde_json::json!({});
            let first=claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
            let old=&first[0].3;
            db.execute("INSERT INTO follow_back_action(task,recipient,operation,session,permit,outcome) VALUES(1,'peer',?,?,'old-permit','armed')",params![operation,old]).unwrap();
            db.execute("UPDATE warmup_tasks SET started=0 WHERE id=1",[]).unwrap();
            crate::device_ops::switch_account::follow_back::recover(&mut db,&[]).unwrap();
            assert!(claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap().is_empty());
            assert_eq!(crate::tasks::retry_task_row(&db,1,"OTHER").unwrap(),1);
            let next=claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
            assert_eq!(next.len(),1);
            assert_eq!(next[0].1,"A");
            assert_ne!(&next[0].3,old);
            let ledger:(String,String,i64)=db.query_row("SELECT a.session,a.outcome,r.count FROM follow_back_action a JOIN warmup_retries r ON r.task=a.task",[],
                |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
            assert_eq!(ledger,(old.clone(),"armed".into(),1));
        }
    }

    #[test]
    fn standalone_login_recovery_holds_review_only_rows_even_with_auto_retry_enabled() {
        let path = std::env::temp_dir().join(format!("matrih-login-queue-{}.sqlite", uuid::Uuid::new_v4()));
        let mut db = Connection::open(&path).unwrap();
        initialize(&db).unwrap();
        db.execute("UPDATE warmup_queue_options SET auto_retry=1, max_retry_count=3", []).unwrap();
        let phases = ["staged", "armed", "operator", "confirmed", "before", "interrupted"];
        let online = phases.map(str::to_owned);
        let physical = serde_json::json!({});
        for (i, serial) in phases.into_iter().enumerate() {
            db.execute(
                "INSERT INTO warmup_tasks(id,serial,config,due) VALUES(?,?,?,0)",
                params![i as i64+1, serial, serde_json::json!({"script":"login"}).to_string()],
            ).unwrap();
        }
        let first = claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap();
        assert_eq!(first.len(), 6);
        for (i, phase) in phases.iter().take(4).enumerate() {
            db.execute(
                "INSERT INTO account_login_attempt(task,session,phase,outcome) VALUES(?,?,?,?)",
                params![first[i].0, first[i].3, phase, if *phase=="confirmed"{"success"}else{""}],
            ).unwrap();
        }
        db.execute("UPDATE warmup_tasks SET state='cancelling' WHERE id IN (2,4,5)", []).unwrap();
        drop(db);
        let mut db = Connection::open(&path).unwrap();
        crate::device_ops::switch_account::login::recover(&db, &[3]).unwrap();
        let state = |db: &Connection, id| db.query_row(
            "SELECT state FROM warmup_tasks WHERE id=?", [id], |r| r.get::<_, String>(0),
        ).unwrap();
        assert_eq!(state(&db, 3), "running");
        crate::device_ops::switch_account::login::recover(&db, &[]).unwrap();
        for (i, expected) in ["failed","failed","failed","completed","cancelled","failed"].into_iter().enumerate() {
            assert_eq!(state(&db, i as i64+1), expected);
        }

        assert!(claim_available(&mut db, &online, &physical, true, &mut Vec::new()).unwrap().is_empty());
        assert_eq!(state(&db, 6), "pending");
        assert_eq!(crate::tasks::retry_all_rows(&db).unwrap(), 1);
        assert_eq!(state(&db, 5), "pending");
        for id in [1,2,3] { assert_eq!(state(&db, id), "failed"); }

        db.execute("UPDATE warmup_queue_options SET max_retry_count=1", []).unwrap();
        for id in [1,2,3] {
            assert_eq!(crate::tasks::retry_task_row(&db, id, "unrelated").unwrap(), 1);
        }
        db.execute("UPDATE warmup_tasks SET due=0 WHERE id IN (1,2,3)", []).unwrap();
        let retry = claim_available(&mut db,&online,&physical,true,&mut Vec::new()).unwrap();
        assert_eq!(retry.iter().map(|row|row.0).collect::<Vec<_>>(), [1,2,3]);
        for (i, row) in retry.iter().enumerate() {
            assert_eq!(row.1, first[i].1);
            assert_ne!(row.3, first[i].3);
            let (old, count): (String,i64) = db.query_row(
                "SELECT a.session,r.count FROM account_login_attempt a JOIN warmup_retries r ON a.task=r.task WHERE a.task=?",
                [row.0], |r| Ok((r.get(0)?,r.get(1)?)),
            ).unwrap();
            assert_eq!(old, first[i].3);
            assert_eq!(count, 1);
        }
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn claim_is_durable_per_device_and_respects_retry_exclusions() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        let put = |serial: &str, state: &str, reason: &str| {
            db.execute(
                "INSERT INTO warmup_tasks(serial,config,due,state,message) VALUES(?,'{}',0,?,?)",
                params![serial, state, reason],
            )
            .unwrap();
        };
        put("A", "pending", "");
        put("A", "pending", "");
        put("B", "failed", "cancel");
        put("C", "failed", "network cancelled locally");
        put("D", "failed", "[no_material]");
        db.execute("UPDATE warmup_queue_options SET auto_retry=1", [])
            .unwrap();
        let online = ["A", "B", "C", "D"].map(str::to_owned);
        db.execute("INSERT INTO profile_leases VALUES('A','sample',?)",[std::process::id()]).unwrap();
        assert!(claim(&mut db, &online,&serde_json::json!({})).unwrap().is_empty());
        db.execute("DELETE FROM profile_leases",[]).unwrap();
        let first = claim(&mut db, &online,&serde_json::json!({})).unwrap();
        assert_eq!(first.len(), 1);
        assert!(first.iter().any(|r| r.0 == 2));
        let delay: i64 = db
            .query_row(
                "SELECT due-unixepoch() FROM warmup_tasks WHERE serial='C'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!((5..=60).contains(&delay));
        db.execute("UPDATE warmup_tasks SET due=0 WHERE serial='C'", [])
            .unwrap();
        assert_eq!(claim(&mut db, &online,&serde_json::json!({})).unwrap()[0].1, "C");
        assert!(claim(&mut db, &online,&serde_json::json!({})).unwrap().is_empty());
        db.execute("UPDATE warmup_tasks SET state='completed' WHERE id=2", [])
            .unwrap();
        assert_eq!(claim(&mut db, &online,&serde_json::json!({})).unwrap()[0].0, 1);
    }
}

#[tauri::command]
pub async fn stop_tasks(app:AppHandle,serials:Vec<String>)->Result<(),String>{
    let running=app.state::<Warmups>();
    let aliases=app.state::<crate::adb::DeviceCache>().0.lock().await.clone();
    for serial in serials {
        let job={
            let registry=running.0.lock().map_err(err)?;
            registry.get(&serial).or_else(|| aliases.iter().filter(|(_,real)| **real==serial)
                .find_map(|((transport,_),_)|registry.get(transport))).cloned()
        };
        if let Some((id,token))=job {
            let update=cancel_warmup_task(app.clone(),id).await;
            token.cancel();
            update?;
        }
    }
    let _=app.emit("reload_running_tasks",());
    let _=app.emit("tasks_changed",());Ok(())
}
