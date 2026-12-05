use super::err;
use crate::{materials::library, warmup::queue};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

#[derive(Deserialize, Default)]
pub(crate) struct Filters {
    pub status: Option<i32>,
    pub serial: Option<String>,
    pub script_name: Option<String>,
    pub source: Option<String>,
    pub page: Option<i32>,
    pub page_size: Option<i32>,
}

const SELECT:&str="SELECT t.id,script,serial,status,CASE WHEN typeof(start)='text' THEN start ELSE datetime(start,'unixepoch','localtime') END,CASE WHEN m.initial_end=1 THEN datetime(m.created,'unixepoch') WHEN typeof(finished)='text' THEN finished ELSE coalesce(datetime(finished,'unixepoch','localtime'),'') END,message,retry_count,source,config,datetime(m.created,'unixepoch','localtime') FROM task_rows t LEFT JOIN task_metadata m ON m.task=t.id";
const WHERE:&str=" WHERE (?1 IS NULL OR status=?1) AND (?2 IS NULL OR serial=?2) AND (?3 IS NULL OR script=?3) AND (?4 IS NULL OR source=?4)";
fn field(row: &rusqlite::Row<'_>, pos: usize) -> rusqlite::Result<String> {
    Ok(row.get::<_, Option<String>>(pos)?.unwrap_or_default())
}
fn record(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let status: i64 = row.get(3)?;
    Ok(
        json!({"id":row.get::<_,i64>(0)?,"script_name":field(row,1)?,"serial":field(row,2)?,"status":status,
        "status_text":match status {0=>"pending",1=>"running",2=>"completed",3=>"failed",4=>"unconfirmed",_=>"unknown"},
        "start_time":field(row,4)?,"end_time":field(row,5)?,"remark":row.get::<_,Option<String>>(6).unwrap_or_default(),"retry_count":row.get::<_,i64>(7)?,"source":field(row,8)?}),
    )
}
pub(crate) async fn list(
    app: AppHandle,
    q: Filters,
    mcp: Option<(i64, i64)>,
) -> Result<Value, String> {
    library(app,move|lib|{
        queue::initialize(&lib.db)?;
        let page=q.page.unwrap_or(1).max(1);let size=q.page_size.unwrap_or(20).clamp(1,100);
        let (limit,offset)=mcp.unwrap_or((i64::from(size),(i64::from(page)-1)*i64::from(size)));
        let tx=lib.db.transaction().map_err(err)?;
        let total:i64=tx.query_row(&format!("SELECT count(*) FROM task_rows{WHERE}"),params![q.status,q.serial,q.script_name,q.source],|r|r.get(0)).map_err(err)?;
        let mut stmt=tx.prepare(&format!("{SELECT}{WHERE} ORDER BY t.id DESC LIMIT ?5 OFFSET ?6")).map_err(err)?;
        let tasks=stmt.query_map(params![q.status,q.serial,q.script_name,q.source,limit,offset],|row|{
            if mcp.is_none(){return record(row)}
            let config:Value=serde_json::from_str(&field(row,9)?).unwrap_or(Value::Null);
            Ok(json!({"id":row.get::<_,i64>(0)?,"script_name":field(row,1)?,"serial":row.get::<_,Option<String>>(2)?.filter(|v|!v.is_empty()),"username":config["username"].as_str(),"status":row.get::<_,i64>(3)?,"create_time":row.get::<_,Option<String>>(10)?.filter(|v|!v.is_empty())}))
        }).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        Ok(if mcp.is_some(){json!({"count":tasks.len(),"next_offset":if offset+limit<total{Some(offset+limit)}else{None},"tasks":tasks})}
            else{json!({"tasks":tasks,"total":total,"page":page,"page_size":size})})
    }).await
}
pub(crate) async fn one(app: AppHandle, id: i64) -> Result<Value, String> {
    library(app, move |lib| {
        queue::initialize(&lib.db)?;
        lib.db
            .query_row(&format!("{SELECT} WHERE t.id=?"), [id], record)
            .optional()
            .map_err(err)?
            .ok_or_else(|| "Task not found".into())
    })
    .await
}
pub(crate) async fn stats(app: AppHandle) -> Result<Value, String> {
    library(app,move |lib|{
        queue::initialize(&lib.db)?;
        let mut counts=[0i64;4];
        let mut stmt=lib.db.prepare("SELECT status,count(*) FROM task_rows GROUP BY status").map_err(err)?;
        let mut rows=stmt.query([]).map_err(err)?;
        while let Some(row)=rows.next().map_err(err)?{let status:i64=row.get(0).map_err(err)?;if (0..4).contains(&status){counts[status as usize]=row.get(1).map_err(err)?}}
        Ok(json!({"pending":counts[0],"running":counts[1],"completed":counts[2],"failed":counts[3],"total":counts.iter().sum::<i64>()}))
    }).await
}
pub(super) fn retry_external_row(db: &Connection, id: i64, approved: bool, remark: &str) -> Result<usize, String> {
    db.execute("UPDATE warmup_tasks SET state='pending',due=coalesce(started,due),finished=NULL,message=?1 WHERE id=?2 AND state IN ('failed','cancelled','cancelling') AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'super_marketing' OR (state IN ('failed','cancelled') AND EXISTS(SELECT 1 FROM super_marketing_retryable WHERE task=warmup_tasks.id) AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign_review_after_readback') IS NULL AND NOT EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks w ON w.id=s.task WHERE s.parent=warmup_tasks.id AND w.state IN ('running','cancelling','uncertain')))) AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'login' OR state IN ('failed','cancelled')) AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id AND (?3=0 OR phase='confirmed')) AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND state IN ('armed','operator_confirmed','unresolved')) AND ((?3=1 AND EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id AND phase IN ('staged','armed','operator')))
                    OR (SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=?2),0)<(SELECT max_retry_count FROM warmup_queue_options))",params![remark,id,approved]).map_err(err)
}

pub(crate) async fn act(app: AppHandle, id: i64, action: &str) -> Result<Value, String> {
    let row=one(app.clone(),id).await.map_err(|e| {
        if action.starts_with("assistant_") && e!="Task not found" {format!("Failed to read the task: {e}")}else{e}
    })?;
    match action {
        "retry" | "assistant_retry" => {
            if row["status"] != 3 {
                return Err("Only failed tasks can be retried".into());
            }
            let approved=action=="assistant_retry";
            let remark=if approved {"Retried by assistant"} else {"Retried via API"};
            library(app,move|lib|{
                let n = retry_external_row(&lib.db, id, approved, remark)?;
                if n==0{return Err("Retry limit reached".into())}Ok(())
            }).await?;
            Ok(json!({"task_id":id,"retried":true}))
        }
        "stop" | "assistant_stop" => {
            queue::stop_external_task(app, id).await?;
            Ok(json!({"task_id":id,"stopped":true}))
        }
        "delete" => {
            let state: String = library(app.clone(), move |lib| {
                lib.db
                    .query_row("DELETE FROM warmup_tasks WHERE id=? RETURNING state", [id], |row| row.get(0))
                    .optional()
                    .map_err(err)?
                    .ok_or_else(|| "Task not found".into())
            }).await?;
            if matches!(state.as_str(), "running" | "cancelling") {
                queue::cancel_active_ids(&app, &[id])?;
                let _ = app.emit("reload_running_tasks", ());
            }
            Ok(json!({"task_id":id,"deleted":true}))
        }
        _ => Err("Unknown task action".into()),
    }
}

pub(crate) async fn mcp_log(app: AppHandle, id: i64) -> Result<Value, String> {
    library(app, move |lib| {
        queue::initialize(&lib.db)?;
        let mut stmt = lib
            .db
            .prepare("SELECT message FROM (SELECT id,message FROM warmup_task_log WHERE task_id=? ORDER BY id DESC LIMIT 400) ORDER BY id")
            .map_err(err)?;
        let mut rows = stmt.query([id]).map_err(err)?;
        let mut log = String::new();
        while let Some(row) = rows.next().map_err(err)? {
            log.push_str(&row.get::<_, String>(0).map_err(err)?)
        }
        let count=log.chars().count();
        if count>16000 {
            let start=log.char_indices().nth(count-16000).unwrap().0;
            log=format!("[earlier output truncated]\n{}",&log[start..]);
        }
        Ok(json!({"task_id":id,"log":log}))
    })
    .await
}

pub(crate) async fn mcp_act(app:AppHandle,id:i64,action:&str)->Result<Value,String>{
    let key=i64::from(i32::try_from(id).map_err(|_|"task_id is out of range")?);
    let mut result=act(app,key,if action=="retry"{"assistant_retry"}else{"assistant_stop"}).await.map_err(|msg|match msg.as_str(){
        "Task not found"=>format!("Failed to read the task: Task with id {key} not found"),
        queue::TASK_NOT_RUNNING=>format!("Task {id} is not running, so there is nothing to stop."),
        "Only failed tasks can be retried"=>format!("Task {id} did not fail, so there is nothing to retry."),
        _ if action=="retry" && !msg.starts_with("Failed to read the task:")=>format!("Failed to update the task: {msg}"),
        _=>msg
    })?;
    result["task_id"]=json!(id);Ok(result)
}
