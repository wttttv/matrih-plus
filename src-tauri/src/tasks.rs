pub(crate) mod external;
use crate::{materials::library, warmup::queue};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) const SCHEMA_VERSION:i64=18;

pub(crate) fn migrate(db: &mut Connection) -> Result<(), String> {
    db.execute_batch("PRAGMA foreign_keys=OFF").map_err(err)?;
    let result = (|| {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let version: i64 = tx
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(err)?;
        if version < 11 {tx.execute_batch("DROP VIEW IF EXISTS task_rows").map_err(err)?;}
        if version < 5 {
            tx.execute_batch("DROP VIEW IF EXISTS task_rows; DROP TRIGGER IF EXISTS task_removed; DROP TRIGGER IF EXISTS task_created_time; DROP TRIGGER IF EXISTS task_end_reset;").map_err(err)?;
        }
        if version == 4 {
            let (columns,has_initial):(i64,bool)=tx.query_row("SELECT count(*), coalesce(max(name='initial_end'),0) FROM pragma_table_info('task_metadata')",[],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
            if columns>0 && !has_initial {
                tx.execute_batch("ALTER TABLE task_metadata ADD COLUMN initial_end INTEGER NOT NULL DEFAULT 0;").map_err(err)?;
            }
        }
        if version < 4 {
            for (name, sql, cols) in [
                ("warmup_tasks","id INTEGER PRIMARY KEY AUTOINCREMENT, serial TEXT NOT NULL,config TEXT NOT NULL,due INTEGER NOT NULL,state TEXT NOT NULL DEFAULT 'pending',message TEXT NOT NULL DEFAULT '',started INTEGER,finished INTEGER","id,serial,config,due,state,message,started,finished"),
                ("warmup_task_log","id INTEGER PRIMARY KEY AUTOINCREMENT,task_id INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,message TEXT NOT NULL,created INTEGER NOT NULL DEFAULT (unixepoch())","id,task_id,message,created")
            ] {
                let existing:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",[name],|r|r.get(0)).map_err(err)?;
                if existing {
                    let available:Vec<String>=tx.prepare(&format!("SELECT name FROM pragma_table_info('{name}')")).map_err(err)?.query_map([],|r|r.get(0)).map_err(err)?.collect::<Result<_,_>>().map_err(err)?;
                    let expressions=cols.split(',').map(|column| {
                        if available.iter().any(|v|v==column) {return Ok(column);}
                        match column {
                            "state"=>Ok("'pending'"), "message"=>Ok("''"), "due"=>Ok("0"),
                            "started"|"finished"=>Ok("NULL"), "created"=>Ok("unixepoch()"),
                            _=>Err(format!("In the {name} table there is no mandatory field {column}")),
                        }
                    }).collect::<Result<Vec<_>,_>>()?.join(",");
                    tx.execute_batch(&format!("CREATE TABLE tasks_migration({sql}); INSERT INTO tasks_migration({cols}) SELECT {expressions} FROM {name}; DROP TABLE {name}; ALTER TABLE tasks_migration RENAME TO {name};")).map_err(err)?;
                }
            }
        }
        if version < 5 {
            tx.pragma_update(None, "user_version", 5).map_err(err)?;
        }
        if version<6 {
            let old:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('api_task_params') WHERE name='params')",[],|r|r.get(0)).map_err(err)?;
            if old {tx.execute_batch("ALTER TABLE api_task_params RENAME COLUMN params TO script_config").map_err(err)?;}
            tx.pragma_update(None,"user_version",6).map_err(err)?;
        }
        if version<7 {
            tx.execute_batch("DROP TRIGGER IF EXISTS task_native_params;").map_err(err)?;
            let has_tasks:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='warmup_tasks')",[],|r|r.get(0)).map_err(err)?;
            if has_tasks {
                tx.execute_batch("CREATE TABLE IF NOT EXISTS api_task_params(task_id INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,script_config TEXT NOT NULL);
                    INSERT OR IGNORE INTO api_task_params(task_id,script_config) SELECT id,config FROM warmup_tasks WHERE json_valid(config);").map_err(err)?;
            }
            tx.pragma_update(None,"user_version",7).map_err(err)?;
        }
        if version<12 {crate::feed::delivery::migrate(&tx)?;}
        if (12..15).contains(&version){crate::feed::delivery::preserve_ambiguous_imports(&tx)?;}
        if version<14 {crate::feed::delivery::hold_prejournal_posts(&tx,false)?;}
        if version<15 {
            tx.execute_batch("DROP TRIGGER IF EXISTS task_native_params").map_err(err)?;
            let has_owners:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='profile_task_devices')",[],|row|row.get(0)).map_err(err)?;
            if has_owners {
                tx.execute_batch("UPDATE warmup_tasks SET serial=d.physical FROM profile_task_devices d WHERE warmup_tasks.id=d.task AND d.physical<>'' AND warmup_tasks.serial<>d.physical;").map_err(err)?;
            }
        }
        if version<16 {
            crate::activity::migrate(&tx)?;
            tx.pragma_update(None,"user_version",16).map_err(err)?;
        }
        if version<17 {crate::accounts::initialize_match_binding(&tx)?;}
        if version<18 {
            tx.execute_batch("DROP VIEW IF EXISTS task_rows").map_err(err)?;
            tx.pragma_update(None,"user_version",SCHEMA_VERSION).map_err(err)?;
        }
        tx.commit().map_err(err)
    })();
    db.execute_batch("PRAGMA foreign_keys=ON").map_err(err)?;
    result
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS activity_log(id INTEGER PRIMARY KEY AUTOINCREMENT, serial TEXT NOT NULL,platform TEXT NOT NULL,action_type TEXT NOT NULL,action_data TEXT,task_id INTEGER,script_name TEXT,status TEXT,remark TEXT,created_at INTEGER NOT NULL DEFAULT (unixepoch()));
        CREATE TABLE IF NOT EXISTS api_task_params(task_id INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE, script_config TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS task_metadata(task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,created INTEGER NOT NULL, initial_end INTEGER NOT NULL DEFAULT 0);
        INSERT OR IGNORE INTO task_metadata(task,created) SELECT id,coalesce(started,nullif(due,0),0) FROM warmup_tasks WHERE id NOT IN (SELECT task FROM task_metadata);
        CREATE TRIGGER IF NOT EXISTS task_created_time AFTER INSERT ON warmup_tasks BEGIN INSERT INTO task_metadata VALUES(NEW.id,unixepoch(),1); END;
        CREATE TRIGGER IF NOT EXISTS task_end_reset AFTER UPDATE OF started,finished ON warmup_tasks BEGIN UPDATE task_metadata SET initial_end=0 WHERE task=NEW.id; END;
        CREATE VIEW IF NOT EXISTS task_rows AS SELECT id,serial,config,message,
        CASE state WHEN 'uncertain' THEN 4 WHEN 'pending' THEN 0 WHEN 'running' THEN 1 WHEN 'cancelling' THEN 3 WHEN 'completed' THEN 2 WHEN 'failed' THEN 3 WHEN 'cancelled' THEN 3 ELSE CASE WHEN state GLOB '[0-9]*' THEN CAST(state AS INTEGER) ELSE -1 END END AS status,
        CASE WHEN state='pending' THEN coalesce(nullif(due,0),(SELECT created FROM task_metadata WHERE task=id),0) ELSE coalesce(started,due) END AS start,finished,
        CASE WHEN json_type(args,'$.script')='text' THEN json_extract(args,'$.script') ELSE 'account_warmup' END AS script,
        CASE WHEN json_type(args,'$.platform')='text' THEN json_extract(args,'$.platform') ELSE 'instagram' END AS platform,
        CASE WHEN json_type(args,'$.package')='text' THEN json_extract(args,'$.package') ELSE '' END AS package,
        CASE WHEN json_type(args,'$.source')='text' THEN json_extract(args,'$.source') ELSE 'ui' END AS source,
        coalesce((SELECT count FROM warmup_retries WHERE task=id),0) AS retry_count
        FROM (SELECT *,CASE WHEN json_valid(config) THEN config ELSE '{}' END AS args FROM warmup_tasks)
        WHERE json_type(args,'$.super_marketing_parent') IS NULL;
        CREATE TRIGGER IF NOT EXISTS task_native_params AFTER INSERT ON warmup_tasks WHEN json_valid(NEW.config) BEGIN
            INSERT OR REPLACE INTO api_task_params(task_id,script_config)
            SELECT NEW.id,NEW.config WHERE coalesce(json_extract(NEW.config,'$.script'),'account_warmup') NOT IN ('post','match_accounts') AND coalesce(json_extract(NEW.config,'$.source'),'ui') NOT IN ('mcp','api')
            AND NOT (json_type(NEW.config,'$.settings_group_id') IS NOT NULL AND json_type(NEW.config,'$.start_time') IS NOT NULL);
        END;
        CREATE TABLE IF NOT EXISTS task_revision(id INTEGER PRIMARY KEY,revision INTEGER NOT NULL);
        INSERT OR IGNORE INTO task_revision VALUES(1,0);
        CREATE TRIGGER IF NOT EXISTS task_added AFTER INSERT ON warmup_tasks BEGIN UPDATE task_revision SET revision=revision+1; END;
        CREATE TRIGGER IF NOT EXISTS task_changed AFTER UPDATE ON warmup_tasks BEGIN UPDATE task_revision SET revision=revision+1; END;
        CREATE TRIGGER IF NOT EXISTS task_removed AFTER DELETE ON warmup_tasks BEGIN UPDATE activity_log SET task_id=NULL WHERE task_id=OLD.id; DELETE FROM warmup_retries WHERE task=OLD.id; UPDATE task_revision SET revision=revision+1; END;").map_err(err)?;
    crate::activity::initialize(db)
}

#[derive(Serialize)]
pub struct Row {
    attempt_token:Option<String>,
    draft:bool,
    legacy_delivery:bool,
    reel_delete_committed:bool,
    comment_action_committed:bool,
    threads_dm_committed: bool,
    id: i64,
    serial: String,
    config: Value,
    message: String,
    status: i64,
    start: f64,
    start_text:String,
    finished: Option<f64>,
    script: String,
    platform: String,
    package: String,
    source: String,
    retry_count: i64,
    login_verification_pending: bool,
    follow_verification_pending: bool,
    post_verification_pending: bool,
}
#[derive(Serialize)]
pub struct Page {
    data: Vec<Row>,
    total: i64,
}
#[tauri::command]
pub async fn list_tasks_paged(
    app: AppHandle,
    status: Option<i64>,
    platform: Option<String>,
    search: Option<String>,
    device_serials: Option<Vec<String>>,
    page: i64,
    page_size: i64,
) -> Result<Page, String> {
    library(app,move|lib|{
        queue::initialize(&lib.db)?;
        let tx=lib.db.transaction().map_err(err)?;
        let predicate=" FROM task_rows WHERE (?1 IS NULL OR status=?1) AND (?2 IS NULL OR platform=?2)
        AND ((?3 IS NULL AND ?5='[]') OR script LIKE ?3 OR serial LIKE ?3 OR message LIKE ?3 OR id=?4 OR serial IN (SELECT value FROM json_each(?5)))";
        let pattern=search.as_ref().map(|s|format!("%{s}%"));
        let number=search.as_ref().and_then(|s|s.parse::<i64>().ok());
        let serials=serde_json::to_string(&device_serials.unwrap_or_default()).map_err(err)?;
        let total=tx.query_row(&format!("SELECT count(*){predicate}"),params![status,platform,pattern,number,serials],|r|r.get(0)).map_err(err)?;
        let size=page_size.clamp(1,1000);
        let mut stmt=tx.prepare(&format!("SELECT id,serial,config,message,status,CASE WHEN typeof(start)='text' THEN unixepoch(start,'utc','subsec') ELSE start END,CASE WHEN typeof(finished)='text' THEN unixepoch(finished,'utc','subsec') ELSE finished END,script,platform,package,source,retry_count,CASE WHEN typeof(start)='text' THEN start ELSE coalesce(datetime(start,'unixepoch','localtime'),'') END,coalesce((SELECT permit FROM reel_deletion WHERE task=id AND outcome='armed'),(SELECT permit FROM comment_action WHERE task=id AND outcome='armed'),(SELECT permit FROM threads_dm_delivery WHERE task=id AND state='armed'),(SELECT token FROM publication_attempt WHERE task=id AND phase IN ('armed','legacy'))),EXISTS(SELECT 1 FROM publication_attempt WHERE task=id AND draft=1),EXISTS(SELECT 1 FROM publication_attempt WHERE task=id AND phase='legacy'),EXISTS(SELECT 1 FROM reel_deletion WHERE task=id),EXISTS(SELECT 1 FROM comment_action WHERE task=id AND (outcome IN ('armed','operator_confirmed','unresolved') OR (status=2 AND outcome='confirmed'))),EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=id AND (state IN ('armed','operator_confirmed','unresolved') OR (status=2 AND state='confirmed'))),EXISTS(SELECT 1 FROM account_login_attempt WHERE task=id AND phase IN ('staged','armed','operator')),(EXISTS(SELECT 1 FROM follow_back_action WHERE task=id AND outcome='armed') OR EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=id AND outcome='armed')),EXISTS(SELECT 1 FROM post_action_attempt WHERE task=id AND outcome='armed'){predicate} ORDER BY id DESC LIMIT ?6 OFFSET ?7")).map_err(err)?;
        let data=stmt.query_map(params![status,platform,pattern,number,serials,size,(page.max(1)-1).saturating_mul(size)],|r|Ok(Row{attempt_token:r.get(13)?,draft:r.get(14)?,legacy_delivery:r.get(15)?,reel_delete_committed:r.get(16)?,comment_action_committed:r.get(17)?,threads_dm_committed:r.get(18)?,login_verification_pending:r.get(19)?,follow_verification_pending:r.get(20)?,post_verification_pending:r.get(21)?,id:r.get(0)?,serial:r.get(1).unwrap_or_default(),config:serde_json::from_str(&r.get::<_,String>(2).unwrap_or_default()).unwrap_or(Value::Null),message:r.get(3).unwrap_or_default(),status:r.get(4).unwrap_or_default(),start:r.get(5).unwrap_or_default(),start_text:r.get(12).unwrap_or_default(),finished:r.get(6).unwrap_or_default(),script:r.get(7).unwrap_or_default(),platform:r.get(8).unwrap_or_else(|_|"instagram".into()),package:r.get(9).unwrap_or_default(),source:r.get(10).unwrap_or_else(|_|"ui".into()),retry_count:r.get(11).unwrap_or_default()})).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        Ok(Page{data,total})
    }).await
}
#[tauri::command]
pub async fn task_counts(app: AppHandle) -> Result<(i64, i64, i64, i64), String> {
    library(app,|lib|{
        queue::initialize(&lib.db)?;
        lib.db.query_row("SELECT revision,(SELECT count(*) FROM warmup_tasks WHERE state='pending'),(SELECT count(*) FROM warmup_tasks WHERE state='running'),(SELECT count(*) FROM warmup_tasks WHERE state IN ('failed','cancelled','cancelling')) FROM task_revision WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)
    }).await
}

#[tauri::command]
pub async fn get_task_log(
    app: AppHandle,
    task_id: i64,
    since_id: i64,
    activity_event: Option<i64>,
) -> Result<(String, i64), String> {
    library(app,move|lib|{
        queue::initialize(&lib.db)?;
        let mut stmt=lib.db.prepare("SELECT id,message FROM warmup_task_log WHERE task_id=?1 AND id>?2 AND (?3 IS NULL OR EXISTS(SELECT 1 FROM activity_log a WHERE a.id=?3 AND a.task_id=?1)) ORDER BY id LIMIT 200").map_err(err)?;
        let mut rows=stmt.query(params![task_id,since_id,activity_event]).map_err(err)?;
        let mut result=String::new(); let mut last=since_id;
        while let Some(row)=rows.next().map_err(err)?{
            last=row.get(0).map_err(err)?;
            result.push_str(row.get_ref(1).map_err(err)?.as_str().map_err(err)?);
        }
        Ok((result,last))
    }).await
}

#[tauri::command]
pub async fn delete_task(app: AppHandle, id: i64) -> Result<(), String> {
    library(app.clone(), move |lib| {
        queue::initialize(&lib.db)?;
        lib.db
            .execute("DELETE FROM warmup_tasks WHERE id=?", [id])
            .map_err(err)?;
        Ok(())
    })
    .await?;
    let _ = app.emit("tasks_changed", ());
    Ok(())
}

#[tauri::command]
pub async fn delete_all_tasks(app: AppHandle) -> Result<(), String> {
    library(app.clone(),|lib|{
        queue::initialize(&lib.db)?;
        let tx=lib.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        let params_table:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='api_task_params')",[],|r|r.get(0)).map_err(err)?;
        if params_table {tx.execute("DELETE FROM api_task_params",[]).map_err(err)?;}
        for table in ["activity_log","failure_sample"] {
            let linked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='task_id')",[table],|r|r.get(0)).map_err(err)?;
            if linked {tx.execute(&format!("UPDATE {table} SET task_id=NULL WHERE task_id IS NOT NULL"),[]).map_err(err)?;}
        }
        tx.execute_batch("DELETE FROM warmup_task_log; DELETE FROM warmup_tasks; DELETE FROM warmup_retries; DELETE FROM sqlite_sequence WHERE name='warmup_tasks';").map_err(err)?;
        tx.commit().map_err(err)
    }).await?;
    let _ = app.emit("tasks_changed", ());
    Ok(())
}

#[tauri::command]
pub async fn retry_task(app: AppHandle, id: i64, serial: String) -> Result<(), String> {
    library(app.clone(), move |lib| {
        queue::initialize(&lib.db)?;
        if retry_task_row(&lib.db, id, &serial)? == 0 {
            return Err("The task is removed or the limit of attempts is reached".into());
        }
        Ok(())
    }).await?;
    let _ = app.emit("tasks_changed", ());
    Ok(())
}
pub(crate) fn retry_task_row(db: &Connection, id: i64, serial: &str) -> Result<usize, String> {
    db.execute("UPDATE warmup_tasks SET due=CASE WHEN state='pending' THEN coalesce(nullif(due,0),(SELECT created FROM task_metadata WHERE task=id),0) ELSE coalesce(started,due) END, state='pending',finished=NULL,serial=CASE WHEN json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script') IN ('switch_account','login','follow_back','follow','unfollow','view','like','favorite','comment','repost','super_marketing') THEN serial ELSE coalesce((SELECT physical FROM profile_task_devices WHERE task=warmup_tasks.id),?) END WHERE id=?
            AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL
            AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign_review') IS NULL
            AND (json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.campaign_review_after_readback') IS NULL
                OR EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=warmup_tasks.id AND t.state='uncertain'))
            AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'super_marketing'
                OR state='uncertain'
                OR (state IN ('failed','cancelled','pending') AND EXISTS(SELECT 1 FROM super_marketing_retryable WHERE task=warmup_tasks.id)))
            AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'follow_back'
              OR state IN ('failed','cancelled','pending','uncertain') AND NOT EXISTS(SELECT 1 FROM follow_back_finish WHERE task=warmup_tasks.id))
            AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'') NOT IN ('follow','unfollow')
              OR state IN ('failed','cancelled','pending','uncertain') AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome IN ('confirmed','requested','already','pending_before')))
            AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'') NOT IN ('view','like','favorite','comment','repost')
              OR state IN ('failed','cancelled','pending','uncertain') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome IN ('confirmed','already')))
            AND (coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'') NOT IN ('switch_account','login')
              OR (state IN ('failed','cancelled','pending') AND NOT EXISTS(SELECT 1 FROM account_switch_attempt WHERE task=warmup_tasks.id AND phase='confirmed') AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id AND phase='confirmed')))
            AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND (outcome IN ('armed','operator_confirmed','unresolved') OR
                (warmup_tasks.state NOT IN ('failed','cancelled','pending') AND outcome='confirmed'))) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND (state IN ('armed','operator_confirmed','unresolved') OR (warmup_tasks.state NOT IN ('failed','cancelled','pending') AND state='confirmed'))) AND (state='pending'
                OR EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id AND phase IN ('staged','armed','operator'))
                OR EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND outcome='armed')
                OR EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome='armed')
                OR EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed')
                OR EXISTS(SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=warmup_tasks.id AND t.state='uncertain')
                OR (SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",params![serial,id]).map_err(err)
}

#[tauri::command]
pub async fn retry_all_tasks(app: AppHandle) -> Result<usize, String> {
    let count=library(app.clone(),|lib|{
        queue::initialize(&lib.db)?;
        retry_all_rows(&lib.db)
    }).await?;
    let _ = app.emit("tasks_changed", ());
    Ok(count)
}

pub(crate) fn retry_all_rows(db: &Connection) -> Result<usize, String> {
    db.execute("UPDATE warmup_tasks SET state='pending', due=coalesce(started,due) WHERE state IN ('failed','cancelled','cancelling') AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL AND coalesce(json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script'),'')<>'super_marketing' AND NOT EXISTS(SELECT 1 FROM account_switch_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=warmup_tasks.id AND permit IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=warmup_tasks.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM publication_attempt pa WHERE pa.task=warmup_tasks.id AND pa.phase NOT IN ('retry')) AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=warmup_tasks.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=warmup_tasks.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=warmup_tasks.id AND state IN ('armed','operator_confirmed','unresolved')) AND ((SELECT max_retry_count FROM warmup_queue_options)<=0 OR coalesce((SELECT count FROM warmup_retries WHERE task=warmup_tasks.id),0)<(SELECT max_retry_count FROM warmup_queue_options))",[]).map_err(err)
}

#[cfg(test)]
mod tests {
    #[test]
    fn account_match_scope_is_added_to_version_sixteen_without_rewriting_accounts() {
        let mut db=rusqlite::Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        db.execute_batch("DROP TRIGGER account_match_manual_move; DROP TABLE account_match_binding;
          INSERT INTO account(email,pwd,username,device,packagename) VALUES('mail','','legacy','usb','com.fixture.app');
          PRAGMA user_version=16;").unwrap();
        super::migrate(&mut db).unwrap();
        assert_eq!(db.pragma_query_value(None,"user_version",|row|row.get::<_,i64>(0)).unwrap(),super::SCHEMA_VERSION);
        assert_eq!(db.query_row("SELECT device FROM account WHERE username='legacy'",[],|r|r.get::<_,String>(0)).unwrap(),"usb");
        db.execute("INSERT INTO account_match_binding VALUES(1,'usb','com.fixture.app',10)",[]).unwrap();
        db.execute("UPDATE account SET device='other' WHERE id=1",[]).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM account_match_binding",[],|row|row.get::<_,i64>(0)).unwrap(),0);
    }

    use super::*;
    #[test]
    fn login_readback_at_attempt_limit_requires_operator() {
        let db = Connection::open_in_memory().unwrap();
        queue::initialize(&db).unwrap();
        db.execute_batch(
            "UPDATE warmup_queue_options SET max_retry_count=1;
             INSERT INTO warmup_tasks(id,serial,config,state,due) VALUES
                (1,'original','{\"script\":\"login\"}','failed',0),
                (2,'other','{\"script\":\"login\"}','failed',0);
             INSERT INTO warmup_retries(task,count) VALUES(1,1),(2,1);
             INSERT INTO account_login_attempt(task,session,phase) VALUES(1,'old','operator');",
        ).unwrap();

        assert_eq!(retry_task_row(&db, 2, "changed").unwrap(), 0);
        assert_eq!(retry_all_rows(&db).unwrap(), 0);
        assert_eq!(external::retry_external_row(&db, 1, false, "external").unwrap(), 0);
        assert_eq!(external::retry_external_row(&db, 1, true, "approved").unwrap(), 1);
        db.execute("UPDATE warmup_tasks SET state='failed' WHERE id=1", []).unwrap();

        assert_eq!(retry_task_row(&db, 1, "changed").unwrap(), 1);
        let row: (String, String) = db.query_row(
            "SELECT state,serial FROM warmup_tasks WHERE id=1",
            [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        assert_eq!(row, ("pending".into(), "original".into()));
        db.execute_batch(
            "UPDATE warmup_tasks SET state='failed' WHERE id=1;
             UPDATE account_login_attempt SET phase='confirmed' WHERE task=1;",
        ).unwrap();
        assert_eq!(retry_task_row(&db, 1, "changed").unwrap(), 0);
        assert_eq!(external::retry_external_row(&db, 1, true, "approved").unwrap(), 0);
    }

    #[test]
    fn upgrading_and_clearing_preserves_logs_and_resets_only_task_ids() {
        let mut db=Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA user_version=3;
            CREATE TABLE warmup_tasks(id INTEGER PRIMARY KEY,serial TEXT NOT NULL, config TEXT NOT NULL, due INTEGER NOT NULL,state TEXT NOT NULL DEFAULT 'pending',message TEXT NOT NULL DEFAULT '',started INTEGER,finished INTEGER);
            CREATE TABLE warmup_task_log(id INTEGER PRIMARY KEY,task_id INTEGER REFERENCES warmup_tasks(id) ON DELETE CASCADE,message TEXT NOT NULL,created INTEGER DEFAULT(unixepoch()));
            INSERT INTO warmup_tasks(serial,config,due) VALUES('A','{}',70);
            INSERT INTO warmup_task_log(task_id,message) VALUES(1,'before');").unwrap();
        migrate(&mut db).unwrap();queue::initialize(&db).unwrap();
        let row:(String,i64,i64)=db.query_row("SELECT serial,start,status FROM task_rows WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,("A".to_owned(),70,0));
        assert_eq!(db.query_row("SELECT message FROM warmup_task_log",[],|r|r.get::<_,String>(0)).unwrap(),"before");
        db.execute_batch("INSERT INTO warmup_retries VALUES(1,2); INSERT INTO activity_log(serial,platform,action_type,task_id) VALUES('A','threads','view',1);
            DELETE FROM warmup_tasks; DELETE FROM sqlite_sequence WHERE name='warmup_tasks';
            INSERT INTO warmup_tasks(serial,config,due) VALUES('B','{',0);
            INSERT INTO warmup_task_log(task_id,message) VALUES(1,'after');").unwrap();
        assert!(db.query_row("SELECT task_id IS NULL FROM activity_log",[],|r|r.get::<_,bool>(0)).unwrap());
        assert_eq!(db.query_row("SELECT id FROM warmup_task_log WHERE task_id=1",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(db.query_row("SELECT retry_count FROM task_rows WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}

#[tauri::command]
pub async fn task_overview(app:AppHandle,platform:Option<String>)->Result<Value,String>{
    library(app,move|lib|{
        queue::initialize(&lib.db)?;
        let mut counts=[0;4];
        let mut stmt=lib.db.prepare("SELECT status,count(*) FROM task_rows WHERE ?1 IS NULL OR platform=?1 GROUP BY status").map_err(err)?;
        for row in stmt.query_map([&platform],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).map_err(err)?{let(s,n)=row.map_err(err)?;if (0..4).contains(&s){counts[s as usize]=n}}
        let mut stmt=lib.db.prepare("SELECT serial,script,platform,CASE WHEN typeof(start)='text' THEN unixepoch(start,'utc','subsec') ELSE start END AS actual_start FROM task_rows WHERE status=1 ORDER BY actual_start ASC").map_err(err)?;
        let running=stmt.query_map([],|r|Ok(serde_json::json!({"serial":r.get::<_,String>(0)?,"script":r.get::<_,String>(1)?,"platform":r.get::<_,String>(2)?,"start":r.get::<_,Option<f64>>(3)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        let mut stmt=lib.db.prepare("SELECT script,count(*) AS n FROM task_rows WHERE status=3 AND (CASE WHEN typeof(finished)='text' THEN unixepoch(finished,'utc','subsec') ELSE finished END)>=unixepoch('now','localtime','start of day','utc') AND (?1 IS NULL OR platform=?1) GROUP BY script ORDER BY n DESC,script LIMIT 5").map_err(err)?;
        let failed=stmt.query_map([platform],|r|Ok(serde_json::json!({"script_name":r.get::<_,String>(0)?,"count":r.get::<_,i64>(1)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
        let retryable:i64=lib.db.query_row("SELECT COUNT(*) FROM task_rows, warmup_queue_options o WHERE o.id=1 AND status=3 AND NOT EXISTS(SELECT 1 FROM account_switch_attempt WHERE task=task_rows.id) AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=task_rows.id) AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=task_rows.id AND permit IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=task_rows.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM post_action_attempt WHERE task=task_rows.id AND outcome='armed') AND NOT EXISTS(SELECT 1 FROM reel_deletion WHERE task=task_rows.id) AND NOT EXISTS(SELECT 1 FROM comment_action WHERE task=task_rows.id AND outcome IN ('armed','operator_confirmed','unresolved')) AND NOT EXISTS(SELECT 1 FROM threads_dm_delivery WHERE task=task_rows.id AND state IN ('armed','operator_confirmed','unresolved')) AND (o.max_retry_count<1 OR retry_count<o.max_retry_count)",[],|r|r.get(0)).map_err(err)?;
        Ok(serde_json::json!({"counts":counts,"running":running,"failed_by_script":failed,"retryable_failed":retryable,"schedule_today":crate::templates::today(&lib.db)?}))
    }).await
}

#[tauri::command]
pub async fn get_task_params(app:AppHandle,task_id:i64)->Result<Value,String>{
    use rusqlite::OptionalExtension;
    library(app,move|lib|{
        queue::initialize(&lib.db)?;
        let raw:Option<String>=lib.db.query_row("SELECT script_config FROM api_task_params WHERE task_id=?",[task_id],|r|r.get(0)).optional().map_err(err)?;
        match raw {
            Some(raw)=>Ok(serde_json::json!({"code":20000,"data":serde_json::from_str::<Value>(&raw).map_err(|e|format!("Failed to parse script_config: {e}"))?})),
            None=>Ok(serde_json::json!({"code":20000,"data":null})),
        }
    }).await
}
