use super::Settings;
use crate::materials::library;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Deserialize, Serialize)]
pub struct Plan {
    id: Option<i64>,
    name: String,
    description: String,
    enabled: bool,
    days: Vec<u8>,
    devices: Vec<String>,
    slots: Vec<Slot>,
}
#[derive(Deserialize, Serialize)]
struct Slot {
    time: String,
    #[serde(deserialize_with = "slot_settings")]
    config: Settings,
}

fn slot_settings<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Settings, D::Error> {
    use serde_json::{json, Value};
    let mut config = serde_json::Map::<String, Value>::deserialize(input)?;
    if config.get("platform").and_then(Value::as_str) == Some("threads") {
        config
            .entry("package")
            .or_insert(json!("com.instagram.barcelona"));
        if !config.contains_key("view_min") {
            let mut template = json!({
                "view_min":30,"view_max":60,"minutes_min":20,"minutes_max":20,
                "like":50,"follow":50,"save":50,"comment":50,
                "messages":"Great video!\nLove this content!\nAwesome!","sequential":false,
                "emoji":false,"reply":false,"browse":"for_you","topic":"#fyp #foryou #viral"
            });
            for (to, from) in [
                ("like", "like_probable"),
                ("follow", "floow_probable"),
                ("follow", "follow_probable"),
                ("save", "collect_probable"),
                ("messages", "comment"),
                ("comment", "comment_probable"),
                ("emoji", "insert_emoji"),
                ("browse", "browse_mode"),
                ("view_min", "min_duration"),
                ("view_max", "max_duration"),
            ] {
                if let Some(value) = config.get(from) {
                    template[to] = value.clone();
                }
            }
            for (key, canonical) in [
                ("minutes_min", "task_duration_min"),
                ("minutes_max", "task_duration_max"),
            ] {
                if let Some(seconds) = config.get(canonical).or(config.get("task_duration")) {
                    let mut value = seconds
                        .as_f64()
                        .or_else(|| seconds.as_str().and_then(|v| v.parse().ok()))
                        .unwrap_or(1200.)
                        / 60.;
                    while value > 60. && value % 60. == 0. {
                        value /= 60.;
                    }
                    template[key] = json!(value.round().clamp(5., 60.));
                }
            }
            for (key, lower, upper) in [
                ("view_duration", "view_min", "view_max"),
                ("task_duration_range", "minutes_min", "minutes_max"),
            ] {
                if let Some(bounds) = config
                    .get(key)
                    .and_then(Value::as_array)
                    .filter(|a| a.len() == 2)
                {
                    template[lower] = bounds[0].clone();
                    template[upper] = bounds[1].clone();
                }
            }
            template["sequential"] =
                json!(config.get("comment_order").and_then(Value::as_str) == Some("sequential"));
            template["reply"] = json!(matches!(
                config.get("comment_mode").and_then(Value::as_str),
                Some("reply_to_first" | "reply_comment")
            ));
            if config.contains_key("topic") {
                template["topic"] = config["topic"].clone();
            }
            config.extend(template.as_object().unwrap().clone());
        }
    }
    serde_json::from_value(Value::Object(config)).map_err(serde::de::Error::custom)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS warmup_plans(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS warmup_primary_groups(serial TEXT PRIMARY KEY,group_id INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS warmup_occurrences(plan INTEGER, day TEXT, slot INTEGER, serial TEXT,
        PRIMARY KEY(plan,day,slot,serial));").map_err(err)
}

#[tauri::command]
pub async fn save_warmup_plan(app: AppHandle, plan: Plan) -> Result<(), String> {
    if plan.name.trim().is_empty()
        || (plan.enabled && plan.devices.is_empty())
        || plan.days.is_empty()
        || plan.days.iter().any(|day| !(1..=7).contains(day))
        || plan.devices.iter().any(|s| s.trim().is_empty())
    {
        return Err("Select days, devices, and template name".into());
    }
    for slot in &plan.slots {
        let (hours, minutes) = slot.time.split_once(':').ok_or("Wrong slot time")?;
        if slot.time.len() != 5
            || !matches!(hours.parse::<u8>(), Ok(0..=23))
            || !matches!(minutes.parse::<u8>(), Ok(0..=59))
        {
            return Err("Wrong slot time".into());
        }
        slot.config.validate()?;
    }
    library(app,move |lib|{
        initialize(&lib.db)?;
        let tx = lib.db.transaction().map_err(err)?;
        if let Some(id) = plan.id.filter(|id| *id < -1) {
            let group = -1 - id;
            let plans = list(&tx)?;
            let previous = plans.iter().find(|p| p.id == Some(id));
            if let Some(previous) = previous {
                for serial in previous.devices.iter().filter(|s| !plan.devices.contains(s)) {
                    let fallback = plans.iter().filter_map(|p| p.id.filter(|other| *other < -1 && *other != id && p.devices.contains(serial))).map(|other| -1-other).min().unwrap_or(0);
                    tx.execute("INSERT OR REPLACE INTO warmup_primary_groups VALUES(?,?)", params![serial,fallback]).map_err(err)?;
                }
            }
            for serial in &plan.devices {
                if !previous.is_some_and(|p| p.devices.contains(serial)) {
                    tx.execute("INSERT OR REPLACE INTO warmup_primary_groups VALUES(?,?)",params![serial,group]).map_err(err)?;
                }
            }
        }
        if let Some(id)=plan.id.filter(|id| *id>0) {
            tx.execute("DELETE FROM warmup_occurrences WHERE plan=?", [id]).map_err(err)?;
        }
        tx.execute("INSERT INTO warmup_plans(id,data) VALUES(coalesce(?,(SELECT coalesce(max(id),0)+1 FROM warmup_plans WHERE id>0)),?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
            params![plan.id,serde_json::to_string(&plan).map_err(err)?]).map_err(err)?;
        tx.commit().map_err(err)
    }).await
}

fn list(db: &Connection) -> Result<Vec<Plan>, String> {
    let mut stmt = db
        .prepare("SELECT id,data FROM warmup_plans ORDER BY id")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?;
    let mut plans = Vec::new();
    for row in rows {
        let (id, data) = row.map_err(err)?;
        let mut plan: Plan = serde_json::from_str(&data).map_err(err)?;
        plan.id = Some(id);
        plans.push(plan);
    }
    Ok(plans)
}
#[tauri::command]
pub async fn list_warmup_plans(app: AppHandle) -> Result<Vec<Plan>, String> {
    library(app, |lib| {
        initialize(&lib.db)?;
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub async fn warmup_set_primary_group(
    app: AppHandle,
    serial: String,
    group: i64,
) -> Result<(), String> {
    library(app, move |lib| {
        initialize(&lib.db)?;
        if group <= 0
            || !list(&lib.db)?
                .iter()
                .any(|p| p.id == Some(-1 - group) && p.devices.contains(&serial))
        {
            return Err("First, keep your device membership in the group".into());
        }
        lib.db
            .execute(
                "INSERT OR REPLACE INTO warmup_primary_groups VALUES(?,?)",
                params![serial, group],
            )
            .map_err(err)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn warmup_primary_groups(
    app: AppHandle,
) -> Result<std::collections::BTreeMap<String, i64>, String> {
    library(app, |lib| {
        initialize(&lib.db)?;
        primary_groups(&lib.db)
    })
    .await
}
pub(crate) fn primary_groups(
    db: &Connection,
) -> Result<std::collections::BTreeMap<String, i64>, String> {
    let mut groups = std::collections::BTreeMap::new();
    // Older installations only stored membership. A single positive group is unambiguous.
    for plan in list(db)? {
        if let Some(id) = plan.id.filter(|id| *id < -1) {
            for serial in plan.devices {
                groups
                    .entry(serial)
                    .and_modify(|v| *v = 0)
                    .or_insert(-1 - id);
            }
        }
    }
    let mut stmt = db
        .prepare("SELECT serial,group_id FROM warmup_primary_groups")
        .map_err(err)?;
    for row in stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
    {
        let (serial, id) = row.map_err(err)?;
        groups.insert(serial, id);
    }
    Ok(groups)
}

pub(super) fn schedule(db: &Connection) -> Result<(), String> {
    let (day,time,dow):(String,String,u8)=db.query_row("SELECT date('now','localtime'),strftime('%H:%M','now','localtime'),CAST(strftime('%w','now','localtime') AS INTEGER)",[],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
    for plan in list(db)? {
        if !plan.enabled || !plan.days.contains(&if dow == 0 { 7 } else { dow }) {
            continue;
        }
        for (index, slot) in plan.slots.into_iter().enumerate() {
            if slot.time != time {
                continue;
            }
            if plan.id.is_some_and(|id| id > 0) && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM warmup_occurrences WHERE plan=? AND day=? AND slot=?)",
                params![plan.id,day,index as i64], |r| r.get::<_,bool>(0)).map_err(err)? {
                continue;
            }
            let now: i64 = db
                .query_row("SELECT unixepoch()/60*60", [], |r| r.get(0))
                .map_err(err)?;
            let mut due = now
                + 60 * super::choose(
                    slot.config.initial_delay_min,
                    slot.config
                        .initial_delay_max
                        .max(slot.config.initial_delay_min),
                ) as i64;
            for serial in &plan.devices {
                let ctx = super::assignment::Context {
                    platform: slot.config.platform,
                    serials: vec![serial.clone()],
                    packages: slot
                        .config
                        .official_packages
                        .clone()
                        .unwrap_or_else(|| vec![slot.config.package.clone()]),
                    prefix: slot.config.clone_package_prefix.clone(),
                    multi: slot.config.enable_multi_account,
                    start_at: None,
                    min_interval: slot.config.min_interval,
                    max_interval: slot.config.max_interval,
                };
                let targets = super::assignment::targets(db, &ctx)?;
                if targets.is_empty() {
                    continue;
                }
                if db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_occurrences WHERE plan=? AND day=? AND slot=? AND serial=?)",params![plan.id,day,index as i64,serial],|r|r.get::<_,bool>(0)).map_err(err)? {
                    continue;
                }
                let mut created = 0;
                for target in targets {
                    let mut config = serde_json::to_value(&slot.config).map_err(err)?;
                    config["username"] = serde_json::json!(target.username);
                    config["expand_clone_packages"] = serde_json::json!(
                        target.package.is_none()
                            && !slot.config.clone_package_prefix.trim().is_empty()
                    );
                    config["package"] = serde_json::json!(target.package.unwrap_or_else(|| slot
                        .config
                        .platform
                        .package()
                        .into()));
                    config["start_at"] = serde_json::json!(due);
                    let group=plan.id.filter(|id|*id<0).map(|id|-1-id);
                    let remark=match group {
                        Some(id) if target.username.is_none() && ctx.multi=>format!("Auto created for unbound device in group {id}"),
                        Some(_)=>"created".into(),
                        None=>"Schedule template auto-created".into(),
                    };
                    config["source"] = serde_json::json!(if group.is_some() {"ui"} else {"schedule"});
                    created+=db.execute(
                        "INSERT INTO warmup_tasks(serial,config,due,message) SELECT ?1,?2,?3,?5 WHERE NOT EXISTS (
                            SELECT 1 FROM task_rows WHERE script='account_warmup' AND serial=?1 AND (CASE WHEN typeof(start)='text' THEN unixepoch(start,'utc') ELSE start END)=?3 AND status IN (0,1)
                            AND (coalesce(?4,'')='' OR json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.username')=?4))",
                        params![serial,config.to_string(),due,target.username,remark],
                    ).map_err(err)?;
                    due += 60
                        * super::choose(
                            slot.config.min_interval,
                            slot.config.max_interval.max(slot.config.min_interval),
                        ) as i64;
                }
                if created > 0 {
                    db.execute("INSERT OR IGNORE INTO warmup_occurrences(plan,day,slot,serial) VALUES(?,?,?,?)",params![plan.id,day,index as i64,serial]).map_err(err)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn threads_slot_loads_the_packaged_profile_format() {
        let slot: Slot = serde_json::from_value(serde_json::json!({"time":"12:15","config":{
            "platform":"threads","task_duration":900,"floow_probable":7,"repost_probable":82,
            "comment":"first\nnext","comment_order":"sequential","comment_mode":"reply_comment",
            "view_duration":[10,18],"task_duration_range":[7,9]
        }}))
        .unwrap();
        assert_eq!(slot.config.package, "com.instagram.barcelona");
        assert_eq!((slot.config.minutes_min, slot.config.minutes_max), (7., 9.));
        assert_eq!((slot.config.view_min, slot.config.view_max), (10, 18));
        assert_eq!((slot.config.follow, slot.config.repost_probable), (7, 82));
        assert!(slot.config.reply && slot.config.sequential);
        assert_eq!(slot.config.messages, "first\nnext");
    }

    #[test]
    fn slot_assigns_once_with_one_initial_delay_and_interval_across_devices() {
        let db = Connection::open_in_memory().unwrap();
        super::super::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER,username TEXT,packagename TEXT,email TEXT,device TEXT,platform TEXT,status INTEGER)").unwrap();
        let time: String = db
            .query_row("SELECT strftime('%H:%M','now','localtime')", [], |r| {
                r.get(0)
            })
            .unwrap();
        let config = serde_json::json!({"minutes_min":5,"minutes_max":5,"view_min":10,"view_max":30,"like":0,"follow":0,"save":0,"comment":0,"messages":"","sequential":false,"emoji":false,"reply":false,"browse":"for_you","topic":"","_source":"slot","initial_delay_min":3,"initial_delay_max":3,"min_interval":2,"max_interval":2});
        let data = serde_json::json!({"id":1,"name":"fixture","description":"","enabled":true,"days":[1,2,3,4,5,6,7],"devices":["A","B"],"slots":[{"time":time,"config":config}]});
        db.execute(
            "INSERT INTO warmup_plans(id,data) VALUES(1,?)",
            [data.to_string()],
        )
        .unwrap();
        schedule(&db).unwrap();
        // Adding another eligible device in the same minute cannot reopen a completed slot.
        db.execute(
            "UPDATE warmup_plans SET data=json_insert(data,'$.devices[#]','C') WHERE id=1",
            [],
        )
        .unwrap();
        schedule(&db).unwrap();
        let (count,first,last):(i64,i64,i64)=db.query_row("SELECT count(*),min(due)-unixepoch()/60*60,max(due)-unixepoch()/60*60 FROM warmup_tasks",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!((count, first, last), (2, 180, 300));
    }
}
