use crate::materials::library;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use tauri::AppHandle;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn migrate(db: &Connection) -> Result<(), String> {
    let old = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='activity_log'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    if old
        .as_deref()
        .is_some_and(|sql| !sql.to_ascii_uppercase().contains("AUTOINCREMENT"))
    {
        let history_removed = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='trigger' AND name='activity_removed'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?;
        let removal = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='trigger' AND name='task_removed'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(err)?;
        // Restore the existing task deletion behavior in the same migration transaction.
        db.execute_batch("DROP TRIGGER IF EXISTS task_removed;
            CREATE TABLE activity_log_new(id INTEGER PRIMARY KEY AUTOINCREMENT,serial TEXT NOT NULL,platform TEXT NOT NULL,action_type TEXT NOT NULL,action_data TEXT,task_id INTEGER,script_name TEXT,status TEXT,remark TEXT,created_at INTEGER NOT NULL DEFAULT(unixepoch()));
            INSERT INTO activity_log_new(id,serial,platform,action_type,action_data,task_id,script_name,status,remark,created_at)
            SELECT id,serial,platform,action_type,action_data,task_id,script_name,status,remark,created_at FROM activity_log;
            DROP TABLE activity_log;
            ALTER TABLE activity_log_new RENAME TO activity_log;").map_err(err)?;
        if let Some(trigger) = history_removed {
            db.execute_batch(&trigger).map_err(err)?;
        }
        if let Some(trigger) = removal {
            db.execute_batch(&trigger).map_err(err)?;
        }
    }
    Ok(())
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE INDEX IF NOT EXISTS activity_time ON activity_log(created_at DESC,id DESC);
        CREATE TABLE IF NOT EXISTS activity_devices(serial TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO activity_devices SELECT DISTINCT serial FROM activity_log WHERE serial NOT IN (SELECT serial FROM activity_devices);
        CREATE TRIGGER IF NOT EXISTS activity_observed_device AFTER INSERT ON activity_log BEGIN
          INSERT OR IGNORE INTO activity_devices(serial) VALUES(NEW.serial);
        END;
        CREATE TABLE IF NOT EXISTS activity_post_source(task INTEGER PRIMARY KEY, payload TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS activity_receipts(token TEXT PRIMARY KEY,event INTEGER);
        CREATE TRIGGER IF NOT EXISTS activity_removed AFTER DELETE ON activity_log BEGIN
          UPDATE activity_receipts SET event=NULL WHERE event=OLD.id;
        END;
        CREATE TABLE IF NOT EXISTS activity_session(task INTEGER PRIMARY KEY,token TEXT NOT NULL UNIQUE);
        CREATE TRIGGER IF NOT EXISTS activity_session_created AFTER INSERT ON warmup_tasks BEGIN
          INSERT INTO activity_session(task,token) VALUES(NEW.id,lower(hex(randomblob(16))));
        END;
        INSERT OR IGNORE INTO activity_session SELECT id,lower(hex(randomblob(16))) FROM warmup_tasks WHERE id NOT IN (SELECT task FROM activity_session);
        CREATE TRIGGER IF NOT EXISTS activity_task_removed AFTER DELETE ON warmup_tasks BEGIN
          DELETE FROM activity_post_source WHERE task=OLD.id;
          DELETE FROM activity_session WHERE task=OLD.id;
        END;").map_err(err)
}

const COLUMNS:&str="id,serial,platform,action_type,action_data,task_id,script_name,status,remark,
 CASE WHEN typeof(created_at) IN ('integer','real') THEN datetime(created_at,'unixepoch') ELSE created_at END";
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id":r.get::<_,i64>(0)?,"serial":r.get::<_,String>(1)?,"platform":r.get::<_,String>(2)?,
        "action_type":r.get::<_,String>(3)?,"action_data":r.get::<_,Option<String>>(4)?,"task_id":r.get::<_,Option<i64>>(5)?,
        "script_name":r.get::<_,Option<String>>(6)?,"status":r.get::<_,Option<String>>(7)?,"remark":r.get::<_,Option<String>>(8)?,
        "create_time":r.get::<_,Option<String>>(9)?}),
    )
}
fn read(
    db: &mut Connection,
    platform: Option<String>,
    action: Option<String>,
    search: Option<String>,
    page: i64,
    size: i64,
) -> Result<Value, String> {
    let tx = db.transaction().map_err(err)?;
    let from=" FROM activity_log WHERE (?1 IS NULL OR platform=?1) AND (?2 IS NULL OR action_type=?2)
        AND (?3 IS NULL OR serial LIKE ?3 OR action_type LIKE ?3 OR script_name LIKE ?3 OR action_data LIKE ?3 OR id=?4)";
    let query = search.as_deref().map(str::trim).filter(|v| !v.is_empty());
    let pattern = query.map(|s| format!("%{s}%"));
    let id = query.and_then(|s| s.parse::<i64>().ok());
    let args = params![platform, action, pattern, id];
    let total: i64 = tx
        .query_row(&format!("SELECT count(*){from}"), args, |r| r.get(0))
        .map_err(err)?;
    let size = size.clamp(1, 1000);
    let mut stmt = tx
        .prepare(&format!(
            "SELECT {COLUMNS}{from} ORDER BY 10 DESC,id DESC LIMIT ?5 OFFSET ?6"
        ))
        .map_err(err)?;
    let data = stmt
        .query_map(
            params![
                platform,
                action,
                pattern,
                id,
                size,
                (page.max(1) - 1).saturating_mul(size)
            ],
            row,
        )
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(json!({"data":data,"total":total}))
}
#[tauri::command]
pub async fn get_activity_log_paged(
    app: AppHandle,
    platform: Option<String>,
    action_type: Option<String>,
    search: Option<String>,
    page: i64,
    page_size: i64,
) -> Result<Value, String> {
    library(app, move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        read(&mut lib.db, platform, action_type, search, page, page_size)
    })
    .await
}
#[tauri::command]
pub async fn delete_activity_log(app: AppHandle, id: i64) -> Result<(), String> {
    library(app, move |lib| {
        lib.db
            .execute("DELETE FROM activity_log WHERE id=?", [id])
            .map(|_| ())
            .map_err(err)
    })
    .await
}
#[tauri::command]
pub async fn delete_all_activity_log(app: AppHandle) -> Result<(), String> {
    library(app, |lib| {
        lib.db
            .execute("DELETE FROM activity_log", [])
            .map(|_| ())
            .map_err(err)
    })
    .await
}
#[tauri::command]
pub async fn activity_task(app: AppHandle, event: i64) -> Result<Value, String> {
    library(app,move|lib|lib.db.query_row("SELECT t.id,t.serial,t.script,t.status,t.message,t.start FROM task_rows t JOIN activity_log a ON a.task_id=t.id WHERE a.id=?",[event],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"serial":r.get::<_,String>(1)?,"script":r.get::<_,String>(2)?,"status":r.get::<_,i64>(3)?,"message":r.get::<_,String>(4)?,"start":r.get::<_,i64>(5).unwrap_or(0)}))).optional().map(|r|r.unwrap_or(Value::Null)).map_err(err)).await
}

// A receipt remains consumed when the operator deletes its visible event.
pub(crate) fn publication(
    db: &Connection,
    id: i64,
    token: &str,
    status: &str,
    remark: &str,
) -> Result<(), String> {
    let prior = db
        .query_row(
            "SELECT event FROM activity_receipts WHERE token=?",
            [token],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(err)?;
    if prior == Some(None) {
        return Ok(());
    }
    let source = db
        .query_row(
            "SELECT t.serial,t.config,a.draft,s.payload FROM publication_attempt a
        JOIN warmup_tasks t ON t.id=a.task LEFT JOIN activity_post_source s ON s.task=a.task
        WHERE a.task=? AND a.token=?",
            params![id, token],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let Some((serial, raw, draft, payload)) = source else {
        return Ok(());
    };
    let config: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let platform = config["platform"].as_str().unwrap_or("instagram");
    let mut data = payload
        .and_then(|p| serde_json::from_str::<Value>(&p).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if data["operation"].is_null() {
        let profile = config.get("profile").unwrap_or(&config);
        data["operation"] = json!(if draft {
            "threads_draft"
        } else if platform == "threads" {
            "threads_post"
        } else {
            match profile["placement"].as_str() {
                Some("story") => "story",
                Some("reel") => {
                    let scheduled = profile["enable_schedule_reels"].as_bool() == Some(true)
                        || profile["enable_schedule_reels"]
                            .as_i64()
                            .is_some_and(|n| n != 0)
                        || profile["enable_schedule_reels"]
                            .as_str()
                            .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"));
                    if scheduled
                        && profile["schedule_reels_time"]
                            .as_str()
                            .is_some_and(|v| !v.is_empty())
                    {
                        "reel_schedule"
                    } else {
                        "reel"
                    }
                }
                _ => "feed",
            }
        });
    }
    data["outcome"] = json!(match status {
        "success" if data["operation"] == "reel_schedule" => "scheduled",
        "success" => "published",
        other => other,
    });
    if let Some(Some(event)) = prior {
        db.execute(
            "UPDATE activity_log SET status=?,remark=?,action_data=? WHERE id=?",
            params![status, remark, data.to_string(), event],
        )
        .map_err(err)?;
    } else {
        db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status,remark)
            VALUES(?,?,'post',?,?,'post',?,?)",params![serial,platform,data.to_string(),id,status,remark]).map_err(err)?;
        db.execute(
            "INSERT INTO activity_receipts(token,event) VALUES(?,?)",
            params![token, db.last_insert_rowid()],
        )
        .map_err(err)?;
    }
    Ok(())
}

tokio::task_local! {pub(crate) static TASK_SESSION:String;}
pub(crate) fn session_key() -> Result<String, String> {
    TASK_SESSION.try_with(Clone::clone).map_err(err)
}
pub(crate) fn task_message(
    db: &Connection,
    id: i64,
    key: &str,
    message: &str,
) -> Result<usize, String> {
    db.execute("INSERT INTO warmup_task_log(task_id,message) SELECT task,?3 FROM activity_session WHERE task=?1 AND token=?2",
        params![id,key,message]).map_err(err)
}
pub(crate) struct WarmupSession {
    pub app: AppHandle,
    pub token: String,
    pub serial: String,
    pub platform: crate::warmup::Platform,
}
tokio::task_local! {pub(crate) static WARMUP:WarmupSession;}
pub(crate) async fn warmup(action: &'static str, data: Option<Value>) {
    let Ok((app, token, serial, platform)) = WARMUP.try_with(|s| {
        (
            s.app.clone(),
            s.token.clone(),
            s.serial.clone(),
            s.platform.name(),
        )
    }) else {
        return;
    };
    if let Err(error)=library(app,move|lib|{
        lib.db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
            VALUES(coalesce((SELECT t.serial FROM warmup_tasks t JOIN activity_session s ON s.task=t.id WHERE s.token=?1),?2),?3,?4,?5,
            (SELECT task FROM activity_session WHERE token=?1),'account_warmup','success')",
            params![token,serial,platform,action,data.map(|v|v.to_string())]).map_err(err)?;
        Ok(())
    }).await{log::warn!("Error recording the action of warming up: {error}");}
}

pub(crate) async fn remember_devices(app: AppHandle, serials: Vec<String>) {
    if serials.is_empty() {
        return;
    }
    if let Err(error) = library(app, move |lib| {
        lib.db
            .execute_batch("CREATE TABLE IF NOT EXISTS activity_devices(serial TEXT PRIMARY KEY)")
            .map_err(err)?;
        lib.db
            .execute(
                "INSERT OR IGNORE INTO activity_devices SELECT value FROM json_each(?)",
                [json!(serials).to_string()],
            )
            .map_err(err)?;
        Ok(())
    })
    .await
    {
        log::warn!("Error of recording devices for the journal: {error}");
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct IncomingAction {
    serial: Option<String>,
    platform: Option<String>,
    action_type: Option<String>,
    action_data: Option<String>,
    task_id: Option<i32>,
    script_name: Option<String>,
    status: Option<String>,
    remark: Option<String>,
}

pub(crate) fn insert_event(db: &Connection, event: IncomingAction) -> Result<i64, String> {
    let serial = event.serial.ok_or("serial is required")?;
    let action = event.action_type.ok_or("action_type is required")?;
    let known = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM activity_devices WHERE serial=?)",
            [&serial],
            |r| r.get::<_, bool>(0),
        )
        .map_err(err)?;
    if !known {
        return Err("FOREIGN KEY constraint failed".into());
    }
    let platform = event
        .platform
        .unwrap_or_else(|| crate::feed::api::supported_platforms()[0].to_string());
    db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status,remark)
        VALUES(?1,?2,?3,?4,(SELECT id FROM warmup_tasks WHERE id=?5),?6,coalesce(?7,'success'),?8)",
        params![serial,platform,action,event.action_data,event.task_id,event.script_name,event.status,event.remark]).map_err(err)?;
    Ok(db.last_insert_rowid())
}

impl IncomingAction {
    pub(crate) fn validate_public(&self) -> Result<(), String> {
        if self.serial.as_deref().is_none_or(|value| value.trim().is_empty())
            || self.action_type.as_deref().is_none_or(|value| value.trim().is_empty()) {
            return Err("serial and action_type are required".into());
        }
        if !self.platform.as_deref().is_some_and(|platform| crate::feed::api::supported_platforms().contains(&platform)) {
            return Err("An explicit supported platform is required".into());
        }
        Ok(())
    }
}

#[derive(serde::Deserialize, Default)]
pub struct ExternalFilter {
    pub platform: Option<String>,
    pub serial: Option<String>,
    pub action_type: Option<String>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}
pub(crate) async fn external(
    app: AppHandle,
    filters: ExternalFilter,
    count: bool,
) -> Result<Value, String> {
    library(app,move|lib|{
        let from=" FROM activity_log WHERE (?1 IS NULL OR platform=?1) AND (?2 IS NULL OR serial=?2) AND (?3 IS NULL OR action_type=?3)";
        if count {
            let n:i64=lib.db.query_row(&format!("SELECT COUNT(*){from}"),params![filters.platform,filters.serial,filters.action_type],|r|r.get(0)).map_err(err)?;
            return Ok(json!({"count":n}));
        }
        let mut stmt=lib.db.prepare(&format!("SELECT {COLUMNS}{from} ORDER BY 10 DESC,id DESC LIMIT ?4 OFFSET ?5")).map_err(err)?;
        let records=stmt.query_map(params![filters.platform,filters.serial,filters.action_type,filters.limit.unwrap_or(100).clamp(1,1000),filters.offset.unwrap_or(0)],row).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        Ok(json!(records))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn internal_worker_accepts_nullable_fields_and_requires_a_known_device(){
        let db=Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO activity_devices VALUES('S')",[]).unwrap();
        let send=|v|insert_event(&db,serde_json::from_value(v).unwrap());
        assert_eq!(send(json!({"platform":"threads"})).unwrap_err(),"serial is required");
        assert_eq!(send(json!({"serial":"S","action_type":null})).unwrap_err(),"action_type is required");
        assert!(send(json!({"serial":"missing","action_type":"like"})).is_err());
        assert!(serde_json::from_value::<IncomingAction>(json!({"task_id":2147483648_i64})).is_err());
        let id=send(json!({"serial":"S","action_type":" ","platform":null,"task_id":-1})).unwrap();
        let row=db.query_row("SELECT platform,action_type,task_id,status FROM activity_log WHERE id=?",[id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<i64>>(2)?,r.get::<_,String>(3)?))).unwrap();
        assert_eq!(row,(crate::feed::api::supported_platforms()[0].into()," ".into(),None,"success".into()));
    }

    #[test]
    fn upgrading_v15_preserves_history_and_never_reuses_visible_ids() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE activity_log(id INTEGER PRIMARY KEY,serial TEXT NOT NULL,platform TEXT NOT NULL,action_type TEXT NOT NULL,action_data TEXT,task_id INTEGER,script_name TEXT,status TEXT,remark TEXT,created_at INTEGER NOT NULL DEFAULT(unixepoch()));
            INSERT INTO activity_log VALUES(17,'A','threads','post','{',NULL,NULL,'historic',NULL,1);
            PRAGMA user_version=15;").unwrap();
        crate::tasks::migrate(&mut db).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        let old = read(&mut db, None, None, None, 1, 20).unwrap();
        assert_eq!(old["data"][0]["action_data"], "{");
        db.execute("DELETE FROM activity_log", []).unwrap();
        let event = serde_json::from_value(
            json!({"serial":"A","platform":"threads","action_type":"swipe","task_id":1}),
        )
        .unwrap();
        let id = insert_event(&db, event).unwrap();
        assert!(id > 17);
        let current = read(&mut db, None, None, None, 1, 20).unwrap();
        assert!(current["data"][0]["task_id"].is_null());
        assert_eq!(current["data"][0]["status"], "success");
    }
    #[test]
    fn activity_filtering_preserves_detached_rows_and_handles_identical_timestamps() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("INSERT INTO warmup_tasks(serial,config,due) VALUES('S','{}',0);
        INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status,created_at) VALUES
        ('S','instagram','post','{',1,'post','uncertain',3),('T','threads','favorite',null,null,'account_warmup','success',3);
        DELETE FROM warmup_tasks WHERE id=1;").unwrap();
        let first = read(&mut db, None, None, None, 1, 1).unwrap();
        assert_eq!(first["total"], 2);
        assert_eq!(first["data"][0]["action_type"], "favorite");
        let page = read(
            &mut db,
            Some("instagram".into()),
            Some("post".into()),
            Some("{".into()),
            1,
            20,
        )
        .unwrap();
        assert_eq!(page["total"], 1);
        assert!(page["data"][0]["task_id"].is_null());
        assert_eq!(page["data"][0]["status"], "uncertain");
    }
}
