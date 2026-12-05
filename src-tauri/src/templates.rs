use crate::{
    materials::library,
    warmup::{
        assignment::{targets, Context},
        plans::primary_groups,
        Platform,
    },
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;

fn is_subscription(script: &str) -> bool { matches!(script,"follow_back"|"unfollow_all") }

#[derive(Serialize, Deserialize)]
pub struct Slot {
    #[serde(default)]
    identity: String,
    start_time: String,
    script_name: String,
    script_args: Option<Value>,
}
#[derive(Serialize, Deserialize)]
pub struct Template {
    id: Option<i64>,
    name: String,
    description: String,
    enabled: bool,
    days: Vec<u8>,
    groups: Vec<i64>,
    devices: Vec<String>,
    slots: Vec<Slot>,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS schedule_templates(id INTEGER PRIMARY KEY AUTOINCREMENT,data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS schedule_slot_ids(id INTEGER PRIMARY KEY AUTOINCREMENT,template INTEGER NOT NULL,position INTEGER NOT NULL,UNIQUE(template,position));
        CREATE TABLE IF NOT EXISTS schedule_runs(template INTEGER NOT NULL,slot INTEGER NOT NULL,day TEXT NOT NULL,PRIMARY KEY(template,slot));
        CREATE TABLE IF NOT EXISTS schedule_subscription_runs(template INTEGER NOT NULL,identity TEXT NOT NULL,day TEXT NOT NULL,PRIMARY KEY(template,identity));
        CREATE TABLE IF NOT EXISTS schedule_subscription_issues(template INTEGER NOT NULL,identity TEXT NOT NULL,
          day TEXT NOT NULL,detail TEXT NOT NULL,PRIMARY KEY(template,identity));
        CREATE TABLE IF NOT EXISTS schedule_post_identity(task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,identity TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS schedule_post_origins(task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,identity TEXT NOT NULL,PRIMARY KEY(task,identity));
        CREATE TABLE IF NOT EXISTS schedule_post_tasks(task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,template INTEGER NOT NULL,day TEXT NOT NULL,time TEXT NOT NULL,serial TEXT NOT NULL,username TEXT,package TEXT);
        CREATE INDEX IF NOT EXISTS schedule_post_lookup ON schedule_post_tasks(template,day,time,serial);
        CREATE TABLE IF NOT EXISTS schedule_migrations(version INTEGER PRIMARY KEY);
        INSERT OR IGNORE INTO schedule_post_origins SELECT i.task,i.identity FROM schedule_post_identity i JOIN warmup_tasks t ON t.id=i.task;
        INSERT OR IGNORE INTO schedule_post_origins
          SELECT i.task,coalesce(nullif(json_extract(slot.value,'$.identity'),''),'old-'||s.template||'-'||slot.key)
          FROM schedule_post_origins i JOIN schedule_post_tasks s ON s.task=i.task
          JOIN schedule_templates t ON t.id=s.template JOIN json_each(t.data,'$.slots') slot
          WHERE i.identity GLOB 'old-*' AND json_extract(slot.value,'$.script_name')='post'
          AND (coalesce(json_extract(slot.value,'$.identity'),'')='' OR json_extract(slot.value,'$.identity') GLOB 'old-*')
          AND NOT EXISTS(SELECT 1 FROM schedule_migrations WHERE version=1);
        INSERT OR IGNORE INTO schedule_migrations VALUES(1);
        DELETE FROM schedule_post_identity").map_err(err)
}
fn list(db: &Connection) -> Result<Vec<Template>, String> {
    let mut stmt = db
        .prepare("SELECT id,data FROM schedule_templates ORDER BY id ASC")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?;
    rows.map(|row| {
        let (id, data) = row.map_err(err)?;
        let mut t: Template = serde_json::from_str(&data).map_err(err)?;
        t.id = Some(id);
        for (i, slot) in t.slots.iter_mut().enumerate() {
            if slot.identity.is_empty() {
                slot.identity = format!("old-{id}-{i}");
            }
        }
        Ok(t)
    })
    .collect()
}
fn save(db: &mut Connection, mut t: Template) -> Result<i64, String> {
    t.name = t.name.trim().into();
    t.description = t.description.trim().into();
    t.days.sort_unstable();
    if t.name.is_empty()
        || t.days.is_empty()
        || t.devices.is_empty()
        || t.days.iter().any(|d| !(1..=7).contains(d))
    {
        return Err("Enter the name, select the days and devices".into());
    }
    for s in &t.slots {
        let valid = chrono::NaiveTime::parse_from_str(&s.start_time, "%H:%M").is_ok()
            && s.start_time.len() == 5;
        if !valid
            || !(matches!(s.script_name.as_str(), "post" | "account_warmup") || is_subscription(&s.script_name))
            || s.script_args.as_ref().is_some_and(|a| !a.is_object())
        {
            return Err("Check the time, script and slot settings".into());
        }
        if s.script_name == "follow_back" {
            if let Some(args) = &s.script_args {
                crate::device_ops::switch_account::follow_back::scheduled_settings(args)?;
            }
        }
    }
    let tx = db.transaction().map_err(err)?;
    let mut retained = std::collections::HashSet::new();
    if let Some(id) = t.id {
        let previous = list(&tx)?
            .into_iter()
            .find(|r| r.id == Some(id))
            .ok_or("The template is removed")?;
        // Pre-identity releases recorded only the clock time. Capture every possible
        // original slot before replacing the list, including two Posts at one minute.
        let mut unknown=tx.prepare("SELECT s.task,s.time FROM schedule_post_tasks s WHERE s.template=? AND NOT EXISTS(SELECT 1 FROM schedule_post_origins i WHERE i.task=s.task)").map_err(err)?;
        let missing = unknown
            .query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        drop(unknown);
        for (task, time) in missing {
            for slot in previous
                .slots
                .iter()
                .filter(|s| s.script_name == "post" && s.start_time == time)
            {
                tx.execute(
                    "INSERT OR IGNORE INTO schedule_post_origins(task,identity) VALUES(?,?)",
                    params![task, slot.identity],
                )
                .map_err(err)?;
            }
        }
        for slot in previous.slots {
            retained.insert(slot.identity);
        }
    }
    for slot in &mut t.slots {
        if !retained.remove(&slot.identity) {
            slot.identity = uuid::Uuid::new_v4().to_string();
        }
    }
    let data = serde_json::to_string(&t).map_err(err)?;
    let id = if let Some(id) = t.id {
        if tx
            .execute(
                "UPDATE schedule_templates SET data=? WHERE id=?",
                params![data, id],
            )
            .map_err(err)?
            != 1
        {
            return Err("The template is removed".into());
        }
        tx.execute("DELETE FROM schedule_runs WHERE template=?", [id])
            .map_err(err)?;
        id
    } else {
        tx.execute("INSERT INTO schedule_templates(data) VALUES(?)", [data])
            .map_err(err)?;
        tx.last_insert_rowid()
    };
    tx.execute("DELETE FROM schedule_slot_ids WHERE template=?", [id])
        .map_err(err)?;
    for index in 0..t.slots.len() {
        tx.execute(
            "INSERT INTO schedule_slot_ids(template,position) VALUES(?,?)",
            params![id, index as i64],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(id)
}
#[tauri::command]
pub async fn save_schedule_template(app: AppHandle, template: Template) -> Result<i64, String> {
    library(app, move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        save(&mut lib.db, template)
    })
    .await
}
#[tauri::command]
pub async fn change_schedule_template(
    app: AppHandle,
    origin: String,
    id: i64,
    delete: bool,
) -> Result<(), String> {
    if id <= 0 {
        return Err("Wrong template number".into());
    }
    let (table, runs, key) = match origin.as_str() {
        "template" => ("schedule_templates", "schedule_runs", "template"),
        "post" => ("feed_plans", "feed_occurrences", "plan"),
        "account_warmup" => ("warmup_plans", "warmup_occurrences", "plan"),
        _ => return Err("Unknown template".into()),
    };
    library(app,move|lib|{
        let tx=lib.db.transaction().map_err(err)?;
        let changed=if delete{
            if origin=="template"{
                tx.execute("DELETE FROM schedule_slot_ids WHERE template=?",[id]).map_err(err)?;
                tx.execute("DELETE FROM schedule_subscription_runs WHERE template=?",[id]).map_err(err)?;
                tx.execute("DELETE FROM schedule_subscription_issues WHERE template=?",[id]).map_err(err)?;
            }
            // Legacy plan IDs can be reused. Keep protected occurrences attached to their original intent.
            tx.execute(&format!("DELETE FROM {runs} WHERE {key}=?"),[id]).map_err(err)?;
            tx.execute(&format!("DELETE FROM {table} WHERE id=?"),[id])
        }else{
            tx.execute(&format!("UPDATE {table} SET data=json_set(data,'$.enabled',json(CASE json_extract(data,'$.enabled') WHEN 1 THEN 'false' ELSE 'true' END)) WHERE id=?"),[id])
        }.map_err(err)?;
        if changed==0{return Err("The template is removed".into());}
        tx.commit().map_err(err)
    }).await
}

pub(crate) fn schedule(db: &Connection, aliases: &Value) -> Result<Vec<Value>, String> {
    let now = db
        .query_row("SELECT unixepoch()/60*60", [], |r| r.get(0))
        .map_err(err)?;
    schedule_with_aliases(db, now, aliases)
}
#[cfg(test)]
fn schedule_at(db: &Connection, now: i64) -> Result<Vec<Value>, String> {
    let tx = db.unchecked_transaction().map_err(err)?;
    let events = schedule_with_aliases(&tx, now, &Value::Null)?;
    tx.commit().map_err(err)?;
    Ok(events)
}
fn schedule_with_aliases(db: &Connection, now: i64, aliases: &Value) -> Result<Vec<Value>, String> {
    let mut events = Vec::new();
    let(day,time,dow):(String,String,u8)=db.query_row("SELECT date(?1,'unixepoch','localtime'),strftime('%H:%M',?1,'unixepoch','localtime'),CAST(strftime('%w',?1,'unixepoch','localtime') AS INTEGER)",[now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
    for mut t in list(db)? {
        let mut seen = std::collections::HashSet::new();
        for serial in &mut t.devices {
            if let Some(real) = aliases.get(serial.as_str()).and_then(Value::as_str) {
                *serial = real.into();
            }
        }
        t.devices.retain(|s| seen.insert(s.clone()));
        if !t.enabled || !t.days.contains(&if dow == 0 { 7 } else { dow }) {
            continue;
        }
        let id = t.id.unwrap();
        for (index, slot) in t
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.start_time == time)
        {
            let subscription = is_subscription(&slot.script_name);
            let ran:bool=if subscription {
                db.query_row("SELECT EXISTS(SELECT 1 FROM schedule_subscription_runs WHERE template=? AND identity=? AND day=?)",params![id,slot.identity,day],|r|r.get(0))
            } else {
                db.query_row("SELECT EXISTS(SELECT 1 FROM schedule_runs WHERE template=? AND slot=? AND day=?)",params![id,index as i64,day],|r|r.get(0))
            }.map_err(err)?;
            if ran {
                continue;
            }
            let (count, issues_changed) = if subscription {
                let (count, issues) = enqueue_subscription(db, &t, slot, now, aliases)?;
                let changed = if issues.is_empty() {
                    db.execute("DELETE FROM schedule_subscription_issues WHERE template=? AND identity=?",params![id,slot.identity])
                } else {
                    let details = issues.into_iter().collect::<std::collections::BTreeSet<_>>()
                        .into_iter().collect::<Vec<_>>().join("\n");
                    db.execute("INSERT INTO schedule_subscription_issues VALUES(?1,?2,?3,?4)
                        ON CONFLICT(template,identity) DO UPDATE SET day=excluded.day,detail=excluded.detail
                        WHERE day<>excluded.day OR detail<>excluded.detail",params![id,slot.identity,day,details])
                }.map_err(err)?;
                (count, changed != 0)
            } else {
                (enqueue(db, &t, slot, &day, now)?, false)
            };
            if count == 0 && issues_changed {
                events.push(json!({"template_id":id,"template_name":t.name,"start_time":time,"created_count":0}));
            }
            if count > 0 {
                db.execute(
                    "INSERT OR IGNORE INTO schedule_slot_ids(template,position) VALUES(?,?)",
                    params![id, index as i64],
                )
                .map_err(err)?;
                let slot_id: i64 = db
                    .query_row(
                        "SELECT id FROM schedule_slot_ids WHERE template=? AND position=?",
                        params![id, index as i64],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                events.push(json!({"template_id":id,"template_name":t.name,"slot_id":slot_id,"start_time":time,"created_count":count}));
                db.execute(
                    "INSERT OR REPLACE INTO schedule_runs VALUES(?,?,?)",
                    params![id, index as i64, day],
                )
                .map_err(err)?;
                if subscription {
                    db.execute("INSERT OR REPLACE INTO schedule_subscription_runs VALUES(?,?,?)",params![id,slot.identity,day]).map_err(err)?;
                }
            }
        }
    }
    Ok(events)
}

fn enqueue_subscription(db: &Connection, template: &Template, slot: &Slot, now: i64, aliases: &Value) -> Result<(u64, Vec<String>), String> {
    let aliases = aliases.as_object().into_iter().flatten().filter_map(|(serial, physical)| {
        Some((serial.clone(), physical.as_str()?.to_owned()))
    }).collect();
    let result = (|| {
        let mut raw = match &slot.script_args {
            Some(value) => value.as_object().cloned()
                .or_else(|| serde_json::from_str(value.as_str()?).ok())
                .ok_or("Slot settings damaged")?,
            None => serde_json::Map::new(),
        };
        let snapshot = match &slot.script_args {
            Some(_) => Value::Object(raw.clone()),
            None if slot.script_name == "follow_back" => match db.path().filter(|path| !path.is_empty()).and_then(|path| std::path::Path::new(path).parent()) {
                Some(root) => Value::Object(crate::task_settings::read_post(&root.join("data/follow_back_settings.json"))?),
                None => json!({}),
            },
            None => json!({}),
        };
        if !raw.contains_key("platform") {
            raw.insert("platform".to_owned(), json!(crate::feed::api::supported_platforms()[0]));
        }
        let raw = Value::Object(raw);
        let (targets, issues) = if slot.script_name == "follow_back" {
            crate::device_ops::switch_account::follow_back::scheduled_configurations(db, &template.devices, &aliases, &raw, &snapshot, &slot.start_time)?
        } else {
            crate::device_ops::switch_account::unfollow_all::scheduled_configurations(db, &template.devices, &aliases, &raw, &slot.start_time)?
        };
        Ok::<_, String>((raw, targets, issues))
    })();
    let (raw, targets, mut issues) = match result {
        Ok(configuration) => configuration,
        Err(error) => return Ok((0, vec![format!("Check the slot parameters: {error}")])),
    };
    let amount = |key: &str| raw[key].as_u64().unwrap_or(0).min(1440);
    let interval = |min, max| 60 * crate::warmup::choose(amount(min), amount(max).max(amount(min))) as i64;
    let mut due = now + interval("initial_delay_min", "initial_delay_max");
    let mut created = 0;
    for (serial, config) in targets {
        let occupied: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN task_rows r ON r.id=t.id
            WHERE r.serial=?1 AND r.script=?5 AND r.status IN(0,1)
              AND (CASE WHEN typeof(t.due)='text' THEN unixepoch(t.due,'utc') ELSE t.due END)=?2
              AND json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.username') IS ?3
              AND json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.package') IS ?4)",
            params![serial,due,config["username"].as_str(),config["package"].as_str(),slot.script_name], |row| row.get(0)).map_err(err)?;
        if occupied {
            issues.push(format!("{serial} : the task for this account has already been set at this time"));
            continue;
        }
        let stored = config.to_string();
        db.execute_batch("SAVEPOINT schedule_subscription_write").map_err(err)?;
        let insert = (|| {
            db.execute("INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,'Schedule template auto-created')",params![serial,stored,due])?;
            db.execute("INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",params![db.last_insert_rowid(),stored])?;
            Ok::<_, rusqlite::Error>(())
        })();
        if let Err(error) = insert {
            db.execute_batch("ROLLBACK TO schedule_subscription_write;RELEASE schedule_subscription_write").map_err(err)?;
            log::warn!("{} slot for {serial} : {error}", slot.script_name);
            issues.push(format!("{serial}: failed to save the task"));
            continue;
        }
        db.execute_batch("RELEASE schedule_subscription_write").map_err(err)?;
        created += 1;
        due += interval("min_interval", "max_interval");
    }
    Ok((created, issues))
}
fn enqueue(db: &Connection, t: &Template, slot: &Slot, day: &str, now: i64) -> Result<u64, String> {
    let mut args = json!({});
    if let Some(raw) = &slot.script_args {
        args = if let Some(encoded) = raw.as_str() {
            serde_json::from_str(encoded).unwrap_or_else(|_| json!({}))
        } else {
            raw.clone()
        };
        if !args.is_object() {
            args = json!({});
        }
        args["_source"] = json!("slot");
    }
    if slot.script_name == "account_warmup" {
        for key in ["task_duration", "task_duration_min", "task_duration_max"] {
            if let Some(mut seconds) = args[key].as_u64() {
                while seconds > 3600 && seconds % 3600 == 0 {
                    seconds /= 60;
                }
                args[key] = json!(seconds);
            }
        }
    }
    let snapshot = if slot.script_args.is_none() {
        if let Some(root) = db.path().and_then(|p| std::path::Path::new(p).parent()) {
            Value::Object(crate::task_settings::read_post(
                &root
                    .join("data")
                    .join(format!("{}_settings.json", slot.script_name)),
            )?)
        } else {
            json!({})
        }
    } else {
        args.clone()
    };
    let platform = if args["platform"]
        .as_str()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case("threads")
    {
        Platform::Threads
    } else {
        Platform::Instagram
    };
    let packages = args["official_packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let amount = |key: &str| args[key].as_u64().unwrap_or(0).min(1440);
    let ctx = Context {
        platform,
        serials: t.devices.clone(),
        packages,
        prefix: args["clone_package_prefix"].as_str().unwrap_or("").into(),
        multi: args["enable_multi_account"] == true,
        start_at: None,
        min_interval: amount("min_interval"),
        max_interval: amount("max_interval"),
    };
    let groups = primary_groups(db)?;
    let mut due = now
        + 60 * crate::warmup::choose(
            amount("initial_delay_min"),
            amount("initial_delay_max").max(amount("initial_delay_min")),
        ) as i64;
    let mut created = 0;
    for target in targets(db, &ctx)? {
        let occupied:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN task_rows r ON r.id=t.id
            WHERE r.script=?1 AND r.serial=?2 AND (CASE WHEN typeof(t.due)='text' THEN unixepoch(t.due,'utc') ELSE t.due END)=?3
            AND r.status IN(0,1) AND (?4 IS NULL OR json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.username')=?4))",
            params![slot.script_name,target.serial,due,target.username],|r|r.get(0)).map_err(err)?;
        let post = slot.script_name == "post";
        let effective_package = target.package.as_deref().unwrap_or(platform.package());
        let prefix = if target.package.is_none() {
            ctx.prefix.trim()
        } else {
            ""
        };
        let protected:bool=post && db.query_row("SELECT EXISTS(SELECT 1 FROM schedule_post_tasks s JOIN publication_attempt a ON a.task=s.task
            JOIN warmup_tasks t ON t.id=s.task LEFT JOIN schedule_post_origins i ON i.task=s.task
            WHERE s.template=?1 AND s.day=?2 AND (i.identity=?3 OR (i.task IS NULL AND s.time=?4)) AND s.serial=?5 AND (s.username IS ?6 OR s.username IS NULL OR ?6 IS NULL)
            AND (json_extract(t.config,'$.package')=?7 OR (?8<>'' AND instr(json_extract(t.config,'$.package'),?8)=1)))",
            params![t.id,day,slot.identity,slot.start_time,target.serial,target.username,effective_package,prefix],|r|r.get(0)).map_err(err)?;
        if occupied || protected {
            continue;
        }
        let mut config = snapshot.clone();
        config["enable_multi_account"] = json!(ctx.multi);
        config["official_packages"] = json!(ctx.packages);
        config["clone_package_prefix"] = json!(ctx.prefix);
        config["script"] = json!(slot.script_name);
        config["source"] = json!("schedule");
        config["platform"] = json!(platform.name());
        config["package"] = json!(target.package.as_deref().unwrap_or(platform.package()));
        config["username"] = json!(target.username);
        config["start_time"] = json!(slot.start_time);
        if post {
            config["group"] = json!(groups.get(&target.serial).copied().unwrap_or(0));
            config["job_count"] = json!(0);
            config["switch_account_method"] =
                json!(args["switch_account_method"].as_str().unwrap_or("profile"));
            config["profile"] = snapshot.clone();
            config["external_profile"] = snapshot.clone();
            if target.package.is_none() && !ctx.prefix.is_empty() {
                config["expand_prefix"] = json!(ctx.prefix);
            }
        } else {
            config["external_warmup"] = json!(true);
            config["expand_clone_packages"] =
                json!(target.package.is_none() && !ctx.prefix.trim().is_empty());
        }
        config["settings_group_id"] = json!(groups.get(&target.serial).copied().unwrap_or(0));
        if let Err(error)=db.execute("INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,'Schedule template auto-created')",params![target.serial,config.to_string(),due]){log::warn!("Schedule task for {}: {error}",target.serial);continue;}
        let task = db.last_insert_rowid();
        if let Err(error) = db.execute(
            "INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",
            params![task, snapshot.to_string()],
        ) {
            log::warn!("Schedule snapshot for {task}: {error}");
        }
        if post {
            db.execute(
                "INSERT INTO schedule_post_origins VALUES(?,?)",
                params![task, slot.identity],
            )
            .map_err(err)?;
            db.execute(
                "INSERT INTO schedule_post_tasks VALUES(?,?,?,?,?,?,?)",
                params![
                    task,
                    t.id,
                    day,
                    slot.start_time,
                    target.serial,
                    target.username,
                    target.package
                ],
            )
            .map_err(err)?;
        }
        created += 1;
        due += 60
            * crate::warmup::choose(ctx.min_interval, ctx.max_interval.max(ctx.min_interval))
                as i64;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_retries_zero_but_retains_a_partial_dispatch_and_its_failure_reason() {
        let mut db=Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        let now:i64=db.query_row("SELECT unixepoch()/60*60",[],|row|row.get(0)).unwrap();
        let (day,time):(u8,String)=db.query_row("SELECT ((CAST(strftime('%w',?1,'unixepoch','localtime') AS INTEGER)+6)%7)+1,strftime('%H:%M',?1,'unixepoch','localtime')",[now],
            |row|Ok((row.get(0)?,row.get(1)?))).unwrap();
        let input=json!({"id":null,"name":"fixture","description":"","enabled":true,"days":[day],"devices":["A","B"],"groups":[],"slots":[
            {"start_time":time,"script_name":"unfollow_all","script_args":{"platform":"instagram"}}
        ]});
        if !crate::feed::api::supported_platforms().contains(&"instagram") {return;}
        save(&mut db,serde_json::from_value(input).unwrap()).unwrap();
        assert_eq!(schedule_at(&db,now).unwrap()[0]["created_count"],0);
        assert!(schedule_at(&db,now).unwrap().is_empty());
        assert_eq!(today(&db).unwrap()[0]["status"],"failed");
        db.execute_batch("INSERT INTO account(email,pwd,username,platform,device) VALUES('','','alice','instagram','A'),('','','bob','instagram','B');
            CREATE TRIGGER reject_b BEFORE INSERT ON api_task_params
                WHEN (SELECT serial FROM warmup_tasks WHERE id=NEW.task_id)='B' BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
        assert_eq!(schedule_at(&db,now).unwrap()[0]["created_count"],1);
        assert_eq!(db.query_row("SELECT serial FROM warmup_tasks",[],|row|row.get::<_,String>(0)).unwrap(),"A");
        assert_eq!(today(&db).unwrap()[0]["status"],"done");
        assert!(today(&db).unwrap()[0]["issue"].as_str().unwrap().contains("B:"));
        db.execute_batch("DROP TRIGGER reject_b").unwrap();
        assert!(schedule_at(&db,now).unwrap().is_empty());
        assert_eq!(db.query_row("SELECT count(*) FROM warmup_tasks",[],|row|row.get::<_,i64>(0)).unwrap(),1);
    }

    #[test]
    fn follow_back_schedule_preserves_scope_snapshot_and_occurrence_after_resave() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT);
            INSERT INTO account VALUES(7,'owner','A','threads',0,'com.instagram.barcelona','');").unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        crate::accounts::initialize_match_binding(&db).unwrap();
        let at: i64 = db.query_row("SELECT unixepoch('2026-11-23 09:00','utc')", [], |row| row.get(0)).unwrap();
        let input = json!({"id":null,"name":"Follow","description":"","enabled":true,"days":[1],"devices":["A"],"groups":[],"slots":[
            {"start_time":"09:00","script_name":"follow_back","script_args":{
                "platform":"threads","official_packages":["com.instagram.barcelona"],"initial_delay_min":3,"initial_delay_max":3,
                "enable_send_message":true,"message_content":"Hey.\nThank you","insert_emoji":true
            }}
        ]});
        save(&mut db, serde_json::from_value(input).unwrap()).unwrap();
        assert_eq!(schedule_at(&db, at).unwrap()[0]["created_count"], 1);
        let (due, config, snapshot): (i64, String, String) = db.query_row("SELECT due,config,script_config FROM warmup_tasks t JOIN api_task_params p ON p.task_id=t.id", [],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(due, at + 180);
        assert_eq!(config, snapshot);
        let config: Value = serde_json::from_str(&config).unwrap();
        assert_eq!(config["follow_back_target"]["account_id"], 7);
        assert_eq!(config["follow_back_target"]["android_user"], 0);
        assert_eq!(config["follow_back_settings"]["message_content"], "Hey.\nThank you");
        assert_eq!(config["follow_back_settings"]["max_follow_count"], 20);
        db.execute("UPDATE warmup_tasks SET state='completed'", []).unwrap();
        let template = list(&db).unwrap().pop().unwrap();
        save(&mut db, template).unwrap();
        assert!(schedule_at(&db, at).unwrap().is_empty());
        let count: i64 = db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn legacy_subscription_slot_is_distinct_from_stored_settings_and_a_bad_marker_rolls_back() {
        let platform = crate::feed::api::supported_platforms()[0];
        let cases = [
            (Value::Null, Some((true, "manual"))),
            (json!({}), Some((false, ""))),
            (json!({"message_content":"kept"}), Some((false, "kept"))),
            (json!({"enable_send_message":true}), None),
            (json!("null"), None),
            (json!([]), None),
            (json!("{"), None),
        ];
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(directory.join("data")).unwrap();
        std::fs::write(
            directory.join("data/follow_back_settings.json"),
            r#"{"enable_send_message":true,"message_content":"manual","insert_emoji":true}"#,
        ).unwrap();
        for (index, (script_args, expected)) in cases.into_iter().enumerate() {
            let mut db = Connection::open(directory.join(format!("{index}.sqlite3"))).unwrap();
            crate::accounts::migrate(&mut db).unwrap();
            crate::warmup::queue::initialize(&db).unwrap();
            db.execute("INSERT INTO account(email,pwd,username,platform,device) VALUES('','','owner',?,'A')", [platform]).unwrap();
            let now: i64 = db.query_row("SELECT unixepoch('2026-11-23 09:00','utc')", [], |row| row.get(0)).unwrap();
            let input = json!({"name":"fixture","description":"","enabled":true,"days":[1],"devices":["A"],"groups":[],"slots":[
                {"start_time":"09:00","script_name":"follow_back","script_args":script_args}
            ]});
            db.execute("INSERT INTO schedule_templates(data) VALUES(?)", [input.to_string()]).unwrap();
            let count = |db: &Connection| db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row.get::<_, i64>(0)).unwrap();
            if index == 0 {
                db.execute_batch("CREATE TRIGGER fixture_fail_marker BEFORE INSERT ON schedule_subscription_runs BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
                assert!(schedule_at(&db, now).is_err());
                assert_eq!(count(&db), 0);
                db.execute_batch("DROP TRIGGER fixture_fail_marker").unwrap();
            }
            assert!(schedule_at(&db, now - 60).unwrap().is_empty());
            assert!(schedule_at(&db, now + 60).unwrap().is_empty());
            schedule_at(&db, now).unwrap();
            if let Some((enabled, message)) = expected {
                let raw: String = db.query_row("SELECT config FROM warmup_tasks", [], |row| row.get(0)).unwrap();
                let settings = &serde_json::from_str::<Value>(&raw).unwrap()["follow_back_settings"];
                assert_eq!(settings["enable_send_message"], enabled);
                assert_eq!(settings["message_content"], message);
                assert!(schedule_at(&db, now).unwrap().is_empty());
                assert_eq!(count(&db), 1);
            } else {
                assert_eq!(count(&db), 0, "case {index}");
                assert_eq!(db.query_row("SELECT count(*) FROM schedule_subscription_issues", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
            }
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn mixed_week_survives_restart_and_resave_with_uncertain_post() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(
            root.join("data/account_warmup_settings.json"),
            r#"{"like_probable":25,"task_duration":216000}"#,
        )
        .unwrap();
        let path = root.join("materials.sqlite3");
        let mut db = Connection::open(&path).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT)").unwrap();
        let input = json!({"id":null,"name":"Working week","description":"","enabled":true,"days":[1],"devices":["A"],"groups":[],"slots":[
            {"start_time":"09:00","script_name":"account_warmup","script_args":null},
            {"start_time":"18:00","script_name":"post","script_args":{"platform":"threads","captions":"Evening"}}
        ]});
        let id = save(&mut db, serde_json::from_value(input).unwrap()).unwrap();
        let morning: i64 = db
            .query_row("SELECT unixepoch('2026-11-23 09:00','utc')", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(schedule_at(&db, morning - 60).unwrap().is_empty());
        assert_eq!(schedule_at(&db, morning).unwrap()[0]["created_count"], 1);
        let config: String = db
            .query_row("SELECT config FROM warmup_tasks", [], |r| r.get(0))
            .unwrap();
        let args: Value = serde_json::from_str(&config).unwrap();
        assert_eq!(args["like_probable"], 25);
        assert_eq!(args["task_duration"], 216000);
        drop(db);
        let mut db = Connection::open(&path).unwrap();
        assert!(schedule_at(&db, morning).unwrap().is_empty());
        let evening = morning + 9 * 3600;
        assert!(schedule_at(&db, evening + 60).unwrap().is_empty());
        assert_eq!(schedule_at(&db, evening).unwrap()[0]["created_count"], 1);
        db.execute_batch("INSERT INTO publication_attempt(task,token,phase,files,caption,keep_used,folder) VALUES(2,'x','armed','[]','',1,'');UPDATE warmup_tasks SET state='uncertain' WHERE id=2;").unwrap();
        let mut template = list(&db).unwrap().pop().unwrap();
        assert_eq!(template.id, Some(id));
        template.slots.reverse();
        template.slots[0].start_time = "19:00".into();
        save(&mut db, template).unwrap();
        assert!(schedule_at(&db, evening + 3600).unwrap().is_empty());
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

const PLANS:&str="SELECT 'template' origin,id,data FROM schedule_templates UNION ALL SELECT 'post',id,data FROM feed_plans WHERE id>0 UNION ALL SELECT 'account_warmup',id,data FROM warmup_plans WHERE id>0";
fn row_data(origin: String, id: i64, raw: String) -> Result<Value, String> {
    let mut plan: Value = serde_json::from_str(&raw).map_err(err)?;
    plan["id"] = json!(id);
    if origin == "template" {
        if let Some(slots) = plan["slots"].as_array_mut() {
            for (i, s) in slots.iter_mut().enumerate() {
                if s["identity"].as_str().unwrap_or("").is_empty() {
                    s["identity"] = json!(format!("old-{id}-{i}"));
                }
            }
        }
    }
    Ok(json!({"origin":origin,"plan":plan}))
}
#[tauri::command]
pub async fn list_schedule_templates_paged(
    app: AppHandle,
    search: Option<String>,
    page: i64,
    page_size: i64,
) -> Result<Value, String> {
    library(app,move|lib|{
        crate::warmup::queue::initialize(&lib.db)?;
        let tx=lib.db.transaction().map_err(err)?;
        let from=format!(" FROM ({PLANS}) WHERE ?1 IS NULL OR json_extract(data,'$.name') LIKE ?1 OR json_extract(data,'$.description') LIKE ?1 OR id=?2");
        let search=search.as_deref().map(str::trim).filter(|v|!v.is_empty());
        let pattern=search.map(|q|format!("%{q}%"));
        let number=search.and_then(|s|s.parse::<i64>().ok());
        let total:i64=tx.query_row(&format!("SELECT count(*){from}"),params![pattern,number],|r|r.get(0)).map_err(err)?;
        let size=page_size.clamp(1,100);
        let mut q=tx.prepare(&format!("SELECT origin,id,data{from} ORDER BY id ASC,origin LIMIT ?3 OFFSET ?4")).map_err(err)?;
        let rows=q.query_map(params![pattern,number,size,(page.max(1)-1).saturating_mul(size)],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
        let mut data=vec![];
        for row in rows{let(o,id,raw)=row.map_err(err)?;data.push(row_data(o,id,raw)?);}
        Ok(json!({"data":data,"total":total}))
    }).await
}
#[tauri::command]
pub async fn get_schedule_template(
    app: AppHandle,
    origin: String,
    id: i64,
) -> Result<Value, String> {
    library(app, move |lib| {
        let raw = lib
            .db
            .query_row(
                &format!("SELECT data FROM ({PLANS}) WHERE origin=? AND id=?"),
                params![origin, id],
                |r| r.get(0),
            )
            .map_err(err)?;
        row_data(origin, id, raw)
    })
    .await
}
pub(crate) fn today(db: &Connection) -> Result<Vec<Value>, String> {
    let mut q=db.prepare("WITH clock AS (
        SELECT date('now','localtime') day,((CAST(strftime('%w','now','localtime') AS INTEGER)+6)%7)+1 dow,strftime('%H:%M','now','localtime') time),
        feed_entries AS (
            SELECT id,data header,-1 entry,data slot FROM feed_plans WHERE id>0
            UNION ALL SELECT f.id,f.data,s.key,s.value FROM feed_plans f JOIN json_each(f.data,'$.slots') s WHERE f.id>0),
        feed_times AS (
            SELECT f.*,k.value minute,row_number() OVER(PARTITION BY f.id ORDER BY f.entry,k.key)-1 pos
            FROM feed_entries f JOIN json_each(f.slot,'$.times') k),
        slots AS (
            SELECT t.id,t.data header,t.data entry,s.key pos,json_extract(s.value,'$.start_time') minute,
                   json_extract(s.value,'$.script_name') script,
                   CASE WHEN json_extract(s.value,'$.script_name') IN('follow_back','unfollow_all') THEN
                     (SELECT x.day FROM schedule_subscription_runs x WHERE x.template=t.id
                        AND x.identity=coalesce(nullif(json_extract(s.value,'$.identity'),''),'old-'||t.id||'-'||s.key))
                   ELSE r.day END ran,
                   (SELECT x.detail FROM schedule_subscription_issues x CROSS JOIN clock c WHERE x.template=t.id
                     AND x.identity=coalesce(nullif(json_extract(s.value,'$.identity'),''),'old-'||t.id||'-'||s.key)
                     AND x.day=c.day AND json_extract(s.value,'$.script_name') IN('follow_back','unfollow_all')) issue
            FROM schedule_templates t
            JOIN json_each(t.data,'$.slots') s LEFT JOIN schedule_runs r ON r.template=t.id AND r.slot=s.key
            UNION ALL SELECT w.id,w.data,w.data,s.key,json_extract(s.value,'$.time'),'account_warmup',
                   (SELECT max(day) FROM warmup_occurrences r WHERE r.plan=w.id AND r.slot=s.key AND r.day=c.day),NULL
            FROM warmup_plans w JOIN json_each(w.data,'$.slots') s CROSS JOIN clock c WHERE w.id>0
            UNION ALL SELECT f.id,f.header,f.slot,f.pos,f.minute,'post',r.day,NULL FROM feed_times f CROSS JOIN clock c
            LEFT JOIN feed_occurrences r ON r.plan=f.id AND r.slot=f.pos AND r.day=c.day)
        SELECT s.id,json_extract(s.header,'$.name'),s.minute,s.script,
               CASE WHEN s.ran=c.day THEN 'done' WHEN s.issue IS NOT NULL THEN 'failed' WHEN s.minute<c.time THEN 'missed' ELSE 'pending' END,s.issue
        FROM slots s CROSS JOIN clock c WHERE json_extract(s.header,'$.enabled')
        AND c.dow IN(SELECT value FROM json_each(s.entry,'$.days')) ORDER BY s.minute,s.id,s.pos").map_err(err)?;
    let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"time":r.get::<_,String>(2)?,"script":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?,"issue":r.get::<_,Option<String>>(5)?}))).map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}
