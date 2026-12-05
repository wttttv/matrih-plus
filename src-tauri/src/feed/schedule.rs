use super::{assignment::Launch, Task};
use crate::{
    materials::library,
    warmup::{
        assignment::{targets, Context},
        plans,
    },
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Deserialize, Serialize)]
pub struct Plan {
    id: Option<i64>,
    name: String,
    enabled: bool,
    #[serde(default)]
    slots: Vec<Slot>,
    #[serde(flatten)]
    base: Slot,
    #[serde(default)]
    group_id: Option<i64>,
}

#[derive(Deserialize, Serialize)]
struct Slot {
    days: Vec<u8>,
    times: Vec<String>,
    context: Context,
    launch: Launch,
    initial_delay_min: u64,
    initial_delay_max: u64,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    super::access::initialize(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS feed_plans(id INTEGER PRIMARY KEY,data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS feed_occurrence_tasks(task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,plan INTEGER,day TEXT,slot INTEGER,serial TEXT,username TEXT,package TEXT);
        CREATE INDEX IF NOT EXISTS feed_occurrence_lookup ON feed_occurrence_tasks(plan,day,slot,serial);
        CREATE TABLE IF NOT EXISTS feed_occurrences(plan INTEGER,day TEXT,slot INTEGER,PRIMARY KEY(plan,day,slot))").map_err(err)
}

fn list(db: &Connection) -> Result<Vec<Plan>, String> {
    let mut stmt = db
        .prepare("SELECT id,data FROM feed_plans ORDER BY id")
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut plans = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        let mut p: Plan =
            serde_json::from_str(&row.get::<_, String>(1).map_err(err)?).map_err(err)?;
        p.id = Some(row.get(0).map_err(err)?);
        plans.push(p);
    }
    Ok(plans)
}

#[tauri::command]
pub async fn feed_plans(app: AppHandle) -> Result<Vec<Plan>, String> {
    library(app, move |lib| {
        initialize(&lib.db)?;
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub async fn save_feed_plan(app: AppHandle, plan: Plan) -> Result<i64, String> {
    let group_plan = plan.group_id.is_some_and(|g| g > 0 && plan.id == Some(-g));
    for slot in std::iter::once(&plan.base).chain(&plan.slots) {
        super::assignment::validate_source(&slot.context, &slot.launch, group_plan)?;
        if slot.initial_delay_min > slot.initial_delay_max
            || slot.initial_delay_max > 1440
            || slot.days.is_empty()
            || slot.days.iter().any(|d| !(1..=7).contains(d))
            || slot.times.is_empty()
            || slot.times.iter().any(|t| {
                let Some((h, m)) = t.split_once(':') else {
                    return true;
                };
                h.len() != 2
                    || m.len() != 2
                    || h.parse::<u8>().map_or(true, |h| h > 23)
                    || m.parse::<u8>().map_or(true, |m| m > 59)
            })
        {
            return Err("Check the days, time and initial delay".into());
        }
    }
    library(app, move |lib| {
        initialize(&lib.db)?;
        let data = serde_json::to_string(&plan).map_err(err)?;
        let tx = lib.db.transaction().map_err(err)?;
        let id = if let Some(id) = plan.id {
            tx.execute("INSERT INTO feed_plans(id,data) VALUES(?,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data", params![id,data]).map_err(err)?;
            tx.execute("DELETE FROM feed_occurrences WHERE plan=?", [id]).map_err(err)?;
            id
        } else {
            tx.execute("INSERT INTO feed_plans(id,data) SELECT coalesce(max(id),0)+1,? FROM feed_plans WHERE id>0", [data]).map_err(err)?;
            tx.last_insert_rowid()
        };
        tx.commit().map_err(err)?;
        Ok(id)
    }).await
}

fn group_profile(
    db: &Connection,
    group: i64,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let root = db
        .path()
        .and_then(|path| std::path::Path::new(path).parent())
        .ok_or("No profile directory")?;
    crate::task_settings::read_post(
        &root
            .join("data")
            .join(format!("group_{group}_post_settings.json")),
    )
}

fn group_members(db: &Connection, group: i64) -> Result<Vec<String>, String> {
    let mut q=db.prepare("SELECT value FROM warmup_plans,json_each(warmup_plans.data,'$.devices')
        WHERE warmup_plans.id=? UNION SELECT serial FROM warmup_primary_groups WHERE group_id=? ORDER BY 1").map_err(err)?;
    let rows = q
        .query_map(params![-1 - group, group], |r| r.get(0))
        .map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

fn scheduled_plans(db: &Connection) -> Result<Vec<Plan>, String> {
    let mut plans = list(db)?;
    let mut groups=db.prepare("SELECT group_id FROM warmup_primary_groups WHERE group_id>0 UNION SELECT -1-id FROM warmup_plans WHERE id < -1").map_err(err)?;
    let rows = groups.query_map([], |r| r.get::<_, i64>(0)).map_err(err)?;
    for row in rows {
        let group = row.map_err(err)?;
        if plans.iter().any(|p| p.id == Some(-group)) {
            continue;
        }
        let Ok(settings) = group_profile(db, group) else {
            continue;
        };
        if settings.get("auto_publish").and_then(|v| v.as_i64()) != Some(1) {
            continue;
        }
        let Ok(platform) =
            super::api::resolve_platform(settings.get("platform").and_then(|v| v.as_str()))
        else {
            continue;
        };
        plans.push(Plan {
            id: Some(-group),
            name: String::new(),
            enabled: true,
            group_id: Some(group),
            slots: vec![],
            base: Slot {
                days: (1..=7).collect(),
                times: vec![],
                initial_delay_min: 0,
                initial_delay_max: 0,
                context: Context {
                    platform,
                    serials: vec![],
                    packages: vec![platform.package().into()],
                    prefix: String::new(),
                    multi: true,
                    start_at: None,
                    min_interval: 0,
                    max_interval: 0,
                },
                launch: Launch {
                    group_zero_overrides:None,
                    profile: Default::default(),
                    tasks_per_account: 1,
                    group_settings: true,
                    close_app: true,
                    hook: Default::default(),
                    switch_account_method: "profile".into(),
                },
            },
        });
    }
    Ok(plans)
}

pub(crate) fn schedule(db: &Connection) -> Result<(), String> {
    let (day,time,dow,now):(String,String,u8,i64)=db.query_row("SELECT date('now','localtime'),strftime('%H:%M','now','localtime'),CAST(strftime('%w','now','localtime') AS INTEGER),unixepoch()/60*60",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)?;
    let weekday = if dow == 0 { 7 } else { dow };
    for plan in scheduled_plans(db)? {
        let scheduled_group = plan.group_id.filter(|g| plan.id == Some(-g) && *g > 0);
        if !plan.enabled && scheduled_group.is_none() {
            continue;
        }
        let mut offset = 0;
        for mut entry in std::iter::once(plan.base).chain(plan.slots) {
            let start = offset;
            offset += entry.times.len();
            if !entry.days.contains(&weekday) {
                continue;
            }
            if let Some(group) = scheduled_group {
                let Ok(current) = group_profile(db, group) else {
                    continue;
                };
                if current.get("auto_publish").and_then(|v| v.as_i64()) != Some(1) {
                    continue;
                }
                entry.times = current
                    .get("publish_start_time")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .collect();
                if !entry.times.contains(&time) {
                    continue;
                }
                entry.context.serials = group_members(db, group)?;
                if entry.context.serials.is_empty() {
                    continue;
                }
                let Ok(assignment) = group_profile(db, group) else {
                    continue;
                };
                if let Some(value) = assignment.get("close_app").and_then(|v| v.as_bool()) {
                    entry.launch.close_app = value;
                }
                if let Some(value) = assignment
                    .get("switch_account_method")
                    .and_then(|v| v.as_str())
                {
                    entry.launch.switch_account_method = value.into();
                }
                if assignment.contains_key("before_task_custom_script_id") || assignment.contains_key("rotate_proxy") {
                    if let Ok(hook) =
                        serde_json::from_value(serde_json::Value::Object(assignment.clone()))
                    {
                        entry.launch.hook = hook;
                    }
                }
                if let Some(p) = assignment.get("platform").and_then(|v| v.as_str()) {
                    entry.context.platform = super::api::resolve_platform(Some(p))?;
                }
                if let Some(v) = assignment
                    .get("enable_multi_account")
                    .and_then(|v| v.as_bool())
                {
                    entry.context.multi = v;
                }
                if let Some(v) = assignment.get("official_packages") {
                    entry.context.packages = serde_json::from_value(v.clone()).map_err(err)?;
                }
                if let Some(v) = assignment
                    .get("clone_package_prefix")
                    .and_then(|v| v.as_str())
                {
                    entry.context.prefix = v.into();
                }
                let pair = assignment.get("task_interval").and_then(|v| v.as_array());
                let bound = |key: &str, index: usize, default: u64| {
                    assignment
                        .get(key)
                        .and_then(|v| v.as_u64())
                        .or_else(|| pair.and_then(|v| v.get(index)).and_then(|v| v.as_u64()))
                        .unwrap_or(default)
                        .min(1440)
                };
                entry.context.min_interval = bound("min_interval", 0, entry.context.min_interval);
                entry.context.max_interval = bound("max_interval", 1, entry.context.max_interval)
                    .max(entry.context.min_interval);
            }
            for (slot, _) in entry.times.iter().enumerate().filter(|(_, t)| **t == time) {
                let slot_id = (start + slot) as i64;
                let already_run: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM feed_occurrences WHERE plan=? AND day=? AND slot=?)",
                    params![plan.id, day, slot_id], |row| row.get(0)
                ).map_err(err)?;
                if already_run {
                    continue;
                }
                let mut created = false;
                let groups = plans::primary_groups(db)?;
                let mut due = now
                    + 60 * crate::warmup::choose(entry.initial_delay_min, entry.initial_delay_max)
                        as i64;
                for target in targets(db, &entry.context)? {
                    let group = scheduled_group
                        .or_else(|| groups.get(&target.serial).copied())
                        .unwrap_or_default();
                    if plan.group_id.is_some_and(|id| id != group) {
                        continue;
                    }
                    let protected:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM feed_occurrence_tasks f JOIN publication_attempt a ON a.task=f.task WHERE f.plan=? AND f.day=? AND f.slot=? AND f.serial=? AND f.username IS ? AND f.package IS ?)",params![plan.id,day,slot_id,target.serial,target.username,target.package],|r|r.get(0)).map_err(err)?;
                    if protected{continue;}
                    let occupied:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks WHERE serial=? AND (CASE WHEN typeof(due)='text' THEN unixepoch(due,'utc') ELSE due END)=? AND state IN ('pending','running','uncertain','cancelling') AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='post' AND (? IS NULL OR json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.username')=?))",params![target.serial,due,target.username,target.username],|r|r.get(0)).map_err(err)?;
                    if occupied {
                        continue;
                    }
                    let remark=if scheduled_group.is_some() {
                        if entry.context.multi && target.username.is_none(){format!("Auto created for unbound device in group {group}")}else{"created".into()}
                    }else{"Schedule template auto-created".into()};
                    let task = Task {
                        platform: entry.context.platform,
                        script: "post".into(),
                        package: target
                            .package
                            .clone()
                            .unwrap_or_else(|| entry.context.platform.package().into()),
                        expand_prefix: target
                            .package
                            .is_none()
                            .then(|| entry.context.prefix.clone())
                            .filter(|s| !s.trim().is_empty()),
                        username: target.username,
                        group,
                        launch_options: serde_json::json!({"source":if scheduled_group.is_some(){"ui"}else{"schedule"},"_source":if scheduled_group.is_some(){"group"}else{"slot"},"start_time":time,"tasks_per_account":entry.launch.tasks_per_account,
                        "official_packages":entry.context.packages,"clone_package_prefix":entry.context.prefix,
                        "enable_multi_account":entry.context.multi,"min_interval":entry.context.min_interval,"max_interval":entry.context.max_interval}).as_object().cloned().unwrap_or_default(),
                    job_count: 0,
                        close_app: entry.launch.close_app,
                        hook: entry.launch.hook.clone(),
                        switch_account_method: entry.launch.switch_account_method.clone(),
                        profile: if let Some(group)=scheduled_group {entry.launch.overlay_profile(group_profile(db,group)?,entry.context.platform)?}else{entry.launch.profile.clone()},
                    };
                    db.execute(
                        "INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,?)",
                        params![
                            target.serial,
                            serde_json::to_string(&task).map_err(err)?,
                            due, remark
                        ],
                    )
                    .map_err(err)?;
                    let task_id=db.last_insert_rowid();
                    task.save_snapshot(db,task_id)?;
                    db.execute("INSERT INTO feed_occurrence_tasks(task,plan,day,slot,serial,username,package) VALUES(?,?,?,?,?,?,?)",params![task_id,plan.id,day,slot_id,target.serial,task.username,target.package]).map_err(err)?;
                    created = true;
                    due += 60
                        * crate::warmup::choose(
                            entry.context.min_interval,
                            entry.context.max_interval,
                        ) as i64;
                }
                if created {
                    db.execute(
                        "INSERT INTO feed_occurrences(plan,day,slot) VALUES(?,?,?)",
                        params![plan.id, day, slot_id],
                    )
                    .map_err(err)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn group_tick_rereads_profile_and_preserves_queued_snapshot() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(root.join("data")).unwrap();
        let db = Connection::open(root.join("materials.sqlite3")).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,packagename TEXT,email TEXT,device TEXT,platform TEXT,status INTEGER);
            INSERT INTO warmup_primary_groups VALUES('fixture',3);
            INSERT INTO warmup_plans(id,data) VALUES(-10,'{}')").unwrap();
        let members: Vec<_> = group_members(&db, 9).unwrap();
        assert!(members.is_empty());
        // The same device belongs to two groups. Its primary group is 3.
        let membership = json!({"name":"member","description":"","enabled":false,"days":[],"devices":["fixture"],"slots":[]});
        db.execute(
            "UPDATE warmup_plans SET data=? WHERE id=-10",
            [membership.to_string()],
        )
        .unwrap();
        let time: String = db
            .query_row("SELECT strftime('%H:%M','now','localtime')", [], |r| {
                r.get(0)
            })
            .unwrap();
        let plan = json!({"name":"Threads","enabled":true,"group_id":9,"days":[1,2,3,4,5,6,7],"times":["00:00"],
            "context":{"platform":"threads","serials":[],"packages":["com.instagram.barcelona"],"prefix":"","multi":false,"min_interval":0,"max_interval":0},
            "launch":{"profile":{"captions":"old"},"group_settings":false,"tasks_per_account":1,"close_app":true,"switch_account_method":"profile"},
            "initial_delay_min":0,"initial_delay_max":0});
        db.execute(
            "INSERT INTO feed_plans(id,data) VALUES(-9,?)",
            [plan.to_string()],
        )
        .unwrap();
        for caption in ["first", "second"] {
            std::fs::write(
                root.join("data/group_9_post_settings.json"),
                json!({"auto_publish":1,"publish_start_time":time,
                "title":caption,"publish_type":2,"save_draft":true,"platform":"threads"})
                .to_string(),
            )
            .unwrap();
            schedule(&db).unwrap();
            db.execute_batch(
                "UPDATE warmup_tasks SET state='completed'; DELETE FROM feed_occurrences; DELETE FROM feed_plans WHERE id=-9",
            )
            .unwrap();
        }
        let mut q=db.prepare("SELECT json_extract(config,'$.group'),json_extract(config,'$.profile.captions') FROM warmup_tasks ORDER BY id").unwrap();
        let rows = q
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows, vec![(9, "first".into()), (9, "second".into())]);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn weekly_tick_creates_snapshot_once_and_keeps_device_spacing() {
        let db = Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,packagename TEXT,email TEXT,device TEXT,platform TEXT,status INTEGER)").unwrap();
        let time: String = db
            .query_row("SELECT strftime('%H:%M','now','localtime')", [], |r| {
                r.get(0)
            })
            .unwrap();
        let mut data = json!({"name":"Feed","enabled":true,"days":[1,2,3,4,5,6,7],"times":[time],
            "context":{"platform":"instagram","serials":["fixture-A","fixture-B"],"packages":["com.instagram.android"],"prefix":"","multi":false,"min_interval":2,"max_interval":2},
            "launch":{"profile":{"captions":"snapshot","post_ratio":"portrait"},"group_settings":false,"tasks_per_account":1,"close_app":true,"switch_account_method":"profile"},
            "initial_delay_min":0,"initial_delay_max":0});
        let mut second = data.clone();
        second["context"]["serials"] = json!(["fixture-C"]);
        second["launch"]["profile"]["captions"] = json!("evening");
        data["slots"] = json!([second]);
        db.execute("INSERT INTO feed_plans(data) VALUES(?)", [data.to_string()])
            .unwrap();
        schedule(&db).unwrap();
        schedule(&db).unwrap();
        let (count,span,caption):(i64,i64,String)=db.query_row("SELECT count(*),max(due)-min(due),min(json_extract(config,'$.profile.captions')) FROM warmup_tasks",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!((count, span, caption), (3, 120, "evening".into()));
        let separate_caption: String = db.query_row(
            "SELECT json_extract(config,'$.profile.captions') FROM warmup_tasks WHERE serial='fixture-C'",
            [], |row| row.get(0)
        ).unwrap();
        assert_eq!(separate_caption, "evening");
    }
}
