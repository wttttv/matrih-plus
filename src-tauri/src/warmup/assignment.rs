use super::Settings;
use crate::materials::library;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Target {
    pub(crate) serial: String,
    pub(crate) package: Option<String>,
    pub(crate) username: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Context {
    #[serde(default)]
    pub(crate) platform: super::Platform,
    pub(crate) serials: Vec<String>,
    pub(crate) packages: Vec<String>,
    pub(crate) prefix: String,
    pub(crate) multi: bool,
    #[serde(default)]
    pub(crate) start_at: Option<u64>,
    #[serde(default)]
    pub(crate) min_interval: u64,
    #[serde(default)]
    pub(crate) max_interval: u64,
}

pub(crate) fn android_users(
    app: &AppHandle,
    context: &Context,
    online: &[String],
    aliases: &HashMap<String, String>,
) -> Result<HashMap<String, Option<String>>, String> {
    let configured = crate::task_settings::work_users_snapshot(app)?;
    let mut users = HashMap::new();
    for serial in &context.serials {
        let serial = serial.trim();
        let physical = aliases.get(serial).map(String::as_str).unwrap_or(serial);
        if !physical.is_empty() && !users.contains_key(physical) {
            let user = scoped_android_user(physical, online, aliases, &configured)?;
            users.insert(physical.to_owned(), user);
        }
    }
    Ok(users)
}

pub(crate) fn scoped_android_user(
    physical: &str,
    online: &[String],
    aliases: &HashMap<String, String>,
    configured: &HashMap<String, String>,
) -> Result<Option<String>, String> {
    if let Some(user) = configured.get(physical) {
        return Ok(Some(user.clone()));
    }
    let legacy: std::collections::HashSet<_> = online
        .iter()
        .filter(|transport| {
            aliases
                .get(*transport)
                .is_some_and(|serial| serial == physical)
        })
        .filter_map(|transport| configured.get(transport))
        .collect();
    if legacy.len() > 1 {
        return Err(format!(
            "For the device {physical} found different working profiles Android"
        ));
    }
    Ok(legacy.into_iter().next().cloned())
}

pub(crate) fn scoped_targets(
    db: &Connection,
    context: &mut Context,
    online: &[String],
    aliases: &HashMap<String, String>,
) -> Result<(Vec<Target>, Created), String> {
    let app_name = if context.platform == super::Platform::Instagram { "Instagram" } else { "Threads" };
    if context.max_interval > 1440 || context.max_interval < context.min_interval {
        return Err("Check the task interval".into());
    }
    if context
        .packages
        .iter()
        .any(|p| !crate::custom_scripts::package_name(p))
    {
        return Err(format!("The incorrect name of the package {app_name}"));
    }
    let physical = |serial: &str| {
        aliases
            .get(serial)
            .cloned()
            .unwrap_or_else(|| serial.into())
    };
    let mut selected = std::collections::HashSet::new();
    context.serials = context
        .serials
        .iter()
        .map(|serial| physical(serial.trim()))
        .filter(|serial| !serial.is_empty() && selected.insert(serial.clone()))
        .collect();
    if context.serials.is_empty() {
        return Err("Choose at least one device".into());
    }
    let online: std::collections::HashSet<_> =
        online.iter().map(|serial| physical(serial)).collect();
    context.prefix = context.prefix.trim().to_owned();
    let mut created = Created::default();
    context.serials.retain(|serial| {
        let available = online.contains(serial);
        if !available {
            created.unavailable(serial);
        }
        available
    });
    let mut targets = if context.multi {
        assigned_targets(db, context, aliases)?
    } else {
        targets_with_aliases(db, context, aliases)?
    };
    if context.multi {
        targets.retain_mut(|target| {
            target.username = target.username.as_deref().and_then(normalized_handle);
            target.username.is_some()
                && target
                    .package
                    .as_deref()
                    .is_some_and(crate::custom_scripts::package_name)
        });
        for serial in &context.serials {
            if !targets.iter().any(|target| &target.serial == serial) {
                created.failed(
                    serial,
                    &format!("There is no {app_name} linked account in selected packages"),
                );
                continue;
            }
            for package in &context.packages {
                if !targets.iter().any(|target| {
                    &target.serial == serial && target.package.as_ref() == Some(package)
                }) {
                    created.failed(
                        serial,
                        &format!("{package} does not have an attached {app_name} account"),
                    );
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    targets.retain(|target| {
        seen.insert((
            target.serial.clone(),
            target.package.clone(),
            target.username.clone(),
        ))
    });
    Ok((targets, created))
}

pub(crate) fn scoped_targets_for_username(
    db: &Connection, context: &mut Context, online: &[String], aliases: &HashMap<String,String>,
    username: Option<&str>,
) -> Result<(Vec<Target>,Created),String> {
    if username.is_some() && (context.multi || !context.prefix.trim().is_empty()) {
        return Err("The saved account is launched in selected packets without disclosing the clones".into());
    }
    let (mut targets,issues)=scoped_targets(db,context,online,aliases)?;
    if let Some(raw)=username {
        let owner=normalized_handle(raw).ok_or("Incorrect name of saved account")?;
        for target in &mut targets { target.username=Some(owner.clone()); }
    }
    Ok((targets,issues))
}

pub(crate) fn normalized_handle(username: &str) -> Option<String> {
    let username = username.trim();
    let username = username.strip_prefix('@').unwrap_or(username);
    ((1..=30).contains(&username.len())
        && username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._".contains(&byte)))
    .then(|| username.to_ascii_lowercase())
}

pub(crate) fn targets(db: &rusqlite::Connection, context: &Context) -> Result<Vec<Target>, String> {
    targets_with_aliases(db,context,&std::collections::HashMap::new())
}
pub(crate) async fn device_aliases(app:&AppHandle)->std::collections::HashMap<String,String> {
    app.state::<crate::adb::DeviceCache>().0.lock().await.iter()
        .map(|((transport,_),physical)|(transport.clone(),physical.clone())).collect()
}
pub(crate) fn targets_with_aliases(db:&rusqlite::Connection,context:&Context,aliases:&std::collections::HashMap<String,String>)->Result<Vec<Target>,String>{
    targets_for_launch(db,context,aliases,false)
}
pub(crate) fn assigned_targets(db:&rusqlite::Connection,context:&Context,aliases:&std::collections::HashMap<String,String>)->Result<Vec<Target>,String>{
    targets_for_launch(db,context,aliases,true)
}
fn targets_for_launch(db:&rusqlite::Connection,context:&Context,aliases:&std::collections::HashMap<String,String>,require_assignment:bool)->Result<Vec<Target>,String>{
    let mut all = Vec::new();
    let mut stmt=db.prepare("SELECT username,packagename,email FROM account WHERE device=? AND platform=? AND status=0 ORDER BY id DESC").map_err(|e|e.to_string())?;
    for serial in &context.serials {
        if !context.multi {
            let mut packages: Vec<_> = context.packages.iter().cloned().map(Some).collect();
            if packages.is_empty() || !context.prefix.is_empty() {
                packages.push(None);
            }
            for package in packages {
                let target = Target {
                    serial: serial.clone(),
                    package,
                    username: None,
                };
                if !all.contains(&target) {
                    all.push(target);
                }
            }
            continue;
        }
        let accounts = stmt
            .query_map(params![aliases.get(serial).unwrap_or(serial), context.platform.name()], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let platform_default = context.platform.package();
        let package_of = |p: &Option<String>| {
            p.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(platform_default)
                .to_owned()
        };
        let valid = |user: &Option<String>, email: &str| {
            user.as_ref()
                .filter(|u| !u.trim().is_empty() && u.trim() != email.trim())
                .cloned()
        };
        for package in &context.packages {
            let mut found = false;
            for (username, p, email) in &accounts {
                if package_of(p) != *package {
                    continue;
                }
                found = true;
                if let Some(name) = valid(username, email) {
                    all.push(Target {
                        serial: serial.clone(),
                        package: Some(package.clone()),
                        username: Some(name),
                    });
                }
            }
            if !found && !require_assignment {
                all.push(Target {
                    serial: serial.clone(),
                    package: Some(package.clone()),
                    username: None,
                });
            }
        }
        let any = context.packages.is_empty() && context.prefix.trim().is_empty();
        if any && accounts.is_empty() && !require_assignment {
            all.push(Target {
                serial: serial.clone(),
                package: None,
                username: None,
            });
        }
        for (username, p, email) in &accounts {
            let package = package_of(p);

            if !any
                && (context.prefix.trim().is_empty()
                    || !package.starts_with(context.prefix.trim())
                    || super::queue::official_package(&package))
            {
                continue;
            }
            if let Some(name) = valid(username, email) {
                all.push(Target {
                    serial: serial.clone(),
                    package: (!any || require_assignment).then_some(package),
                    username: Some(name),
                });
            }
        }
    }
    Ok(all)
}
pub(crate) fn create_task_clones(
    db: &Connection,
    id: i64,
    session: &str,
    config: &serde_json::Value,
    packages: &[String],
) -> Result<(), String> {
    let snapshot: Option<String> = db
        .query_row(
            "SELECT script_config FROM api_task_params WHERE task_id=?",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error|error.to_string())?;
    let mut child = config
        .as_object()
        .cloned()
        .ok_or("The parameters of the task should be the object")?;

    for package in packages {
        child.insert("package".into(), serde_json::json!(package));
        let raw = serde_json::to_string(&child).map_err(|error|error.to_string())?;
        let added = db.execute(
            "INSERT INTO warmup_tasks(serial,config,due,message)
             SELECT t.serial,?,t.due,'child task' FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
             WHERE t.id=? AND s.token=? AND t.state='running'",
            params![raw,id,session],
        );
        match added {
            Ok(0) => break,
            Err(error) => {
                log::warn!("Failed to create task for clone {package}: {error}");
                continue;
            }
            Ok(_) => {}
        }
        if let Some(snapshot) = snapshot.as_ref() {
            let child_id = db.last_insert_rowid();
            if let Err(error) = db.execute(
                "INSERT OR REPLACE INTO api_task_params(task_id,script_config)
                 SELECT t.id,? FROM warmup_tasks t WHERE t.id=? AND t.config=?
                 AND EXISTS(SELECT 1 FROM activity_session WHERE task=? AND token=?)",
                params![snapshot, child_id, raw, id, session],
            ) {
                log::warn!("Failed to save task params for {child_id}: {error}");
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_warmup_assignment(
    app: AppHandle,
    context: Context,
) -> Result<Vec<serde_json::Value>, String> {
    let aliases=device_aliases(&app).await;
    library(app, move |lib| {
        if context.max_interval > 1440 || context.min_interval > context.max_interval {
            return Err("Check the task interval".into());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let mut due = context.start_at.unwrap_or(now) / 60 * 60;
        targets_with_aliases(&lib.db,&context,&aliases)?
            .into_iter()
            .map(|target| {
                let mut result = serde_json::to_value(target).map_err(|e| e.to_string())?;
                result["due"] = serde_json::json!(due);
                due += 60 * super::choose(context.min_interval, context.max_interval);
                Ok(result)
            })
            .collect()
    })
    .await
}

#[derive(Deserialize)]
pub struct Request {
    #[serde(default)]
    group: Option<u64>,
    target: Target,
    settings: Settings,
}
#[derive(Default, Serialize)]
pub struct Created {
    pub ids: Vec<i64>,
    pub errors: Vec<String>,
    pub failed_devices: Vec<String>,
    pub failure_reasons: Vec<String>,
    pub unavailable_devices: Vec<String>,
}

impl Created {
    pub fn failed(&mut self, serial:&str, reason:&str) {
        self.failed_devices.push(serial.into());
        self.failure_reasons.push(reason.into());
        self.errors.push(format!("{serial}: {reason}"));
    }
    pub fn insert(&mut self, db:&rusqlite::Connection, serial:&str, config:&str, due:u64,
        snapshot:impl FnOnce(&rusqlite::Connection,i64)->Result<(),String>) {
        let Ok(due)=i64::try_from(due) else {self.failed(serial,"Launch time outside the permissible range");return;};
        let inserted=db.execute("INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,'created')",
            params![serial,config,due]);
        match inserted {
            Ok(_) => {
                let id=db.last_insert_rowid();
                self.ids.push(id);
                if let Err(error)=snapshot(db,id){log::warn!("Failed to save task params for {id}: {error}");}
            }
            Err(error)=>self.failed(serial,&error.to_string()),
        }
    }
    fn insert_with_params(&mut self,db:&rusqlite::Connection,serial:&str,config:&str,due:u64,params_json:&str){
        self.insert(db,serial,config,due,|db,id|{
            db.execute("INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",params![id,params_json]).map(|_|()).map_err(|e|e.to_string())
        });
    }
    pub fn unavailable(&mut self, serial:&str) {
        if !self.unavailable_devices.iter().any(|id|id==serial){self.unavailable_devices.push(serial.into());}
        self.errors.push(format!("{serial} : Device disabled"));
    }
}

#[tauri::command]
pub async fn create_warmup_assignment(
    app: AppHandle,
    context: Context,
    requests: Vec<Request>,
) -> Result<Created, String> {
    let online=app.state::<crate::adb::OnlineDevices>().0.lock().await.clone();
    let handle = app.clone();
    let aliases=device_aliases(&app).await;
    library(app, move |lib| {
        super::queue::initialize(&lib.db)?;
        let db = &lib.db;
        let current = targets_with_aliases(db,&context,&aliases)?;
        if current.is_empty()
            || current
                != requests
                    .iter()
                    .map(|r| r.target.clone())
                    .collect::<Vec<_>>()
        {
            return Err("The mission's changed. Prepare to launch again.".into());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let mut due = requests
            .first()
            .and_then(|r| r.settings.start_at)
            .unwrap_or(now)
            / 60
            * 60;
        let groups = super::plans::primary_groups(db)?;
        let mut result=Created::default();
        for request in requests {
            let physical=aliases.get(&request.target.serial).unwrap_or(&request.target.serial);
            if !online.contains(&request.target.serial){result.unavailable(physical);continue;}
            if let Some(expected) = request.group {
                let serial = &request.target.serial;
                let actual = groups.get(serial).copied().unwrap_or(0);
                let issue = if actual <= 0 {
                    Some("device_has_no_group")
                } else if actual as u64 != expected
                    || !crate::task_settings::load_warmup_profile(handle.clone(), Some(expected))
                        .is_ok_and(|v| !v.is_empty())
                {
                    Some("group_config_unavailable")
                } else {
                    None
                };
                if let Some(issue) = issue {
                    result.failed(physical,issue);
                    continue;
                }
            }
            let mut settings = request.settings;
            settings.expand_clone_packages = request.target.package.is_none()
                && !settings.clone_package_prefix.trim().is_empty();
            settings.package = request
                .target
                .package
                .unwrap_or_else(|| settings.platform.package().into());
            settings.username = request.target.username;
            if let Err(issue)=settings.validate(){result.failed(physical,&issue);continue;}
            let start_time:String=if settings.start_at.is_some() {
                db.query_row("SELECT datetime(?,'unixepoch','localtime')",[i64::try_from(due).map_err(|e|e.to_string())?],|r|r.get(0)).map_err(|e|e.to_string())?
            }else{String::new()};
            settings.start_at = Some(due);
            let mut config=serde_json::to_value(&settings).map_err(|e|e.to_string())?;
            config["settings"]=serde_json::json!(if request.group.is_some(){"group"}else{"custom"});
            config["settings_group_id"]=serde_json::json!(request.group);
            config["start_time"]=serde_json::json!(start_time);
            due += 60
                * super::choose(
                    settings.min_interval,
                    settings.max_interval.max(settings.min_interval),
                );
            let serialized=config.to_string();
            result.insert_with_params(db,physical,&serialized,settings.start_at.unwrap_or(0),&serialized);
        }

        Ok(result)
    })
    .await
}

fn missing_accounts(db:&rusqlite::Connection, serials:Vec<String>,platform:&str)->Result<Vec<String>,String>{
    let mut stmt=db.prepare("SELECT username,email FROM account WHERE device=? AND status=0 AND platform=? ORDER BY id DESC").map_err(|e|e.to_string())?;
    let mut seen=std::collections::HashSet::new();
    let mut missing=Vec::new();
    for serial in serials {
        if !seen.insert(serial.clone()) {continue;}
        let mut rows=stmt.query(params![serial,platform]).map_err(|e|e.to_string())?;
        let mut bound=false;
        while let Some(row)=rows.next().map_err(|e|e.to_string())?{
            let username:Option<String>=row.get(0).map_err(|e|e.to_string())?;
            let email:Option<String>=row.get(1).map_err(|e|e.to_string())?;
            let name=username.as_deref().unwrap_or("").trim();
            if !name.is_empty() && name!=email.as_deref().unwrap_or("").trim(){bound=true;break;}
        }
        if !bound{missing.push(serial);}
    }
    Ok(missing)
}

#[tauri::command]
pub async fn get_devices_without_bound_accounts(app:AppHandle,serials:Vec<String>,platform:String)->Result<Vec<String>,String>{
    library(app,move |lib|missing_accounts(&lib.db,serials,&platform)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_keeps_created_rows_when_one_insert_or_snapshot_fails() {
        let db=rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE warmup_tasks(serial TEXT CHECK(serial!='B'),config TEXT,due INTEGER,message TEXT);").unwrap();
        let mut result=Created::default();
        for serial in ["A","B","B","C"] {
            result.insert(&db,serial,"{}",0,|_,_|Err("snapshot unavailable".into()));
        }
        assert_eq!(result.ids,[1,2]);
        assert_eq!(result.failed_devices,["B","B"]);
        let saved:String=db.query_row("SELECT group_concat(serial) FROM warmup_tasks",[],|r|r.get(0)).unwrap();
        assert_eq!(saved,"A,C");
    }

    #[test]
    fn preview_distinguishes_unbound_package_and_filtered_usernames() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,email TEXT,packagename TEXT,device TEXT,platform TEXT,status INTEGER,logined INTEGER);
        INSERT INTO account VALUES(1,' Alice ','alice@example','ig','S','instagram',0,0),(2,'bob','bob','ig','S','instagram',0,1),(3,'','a','clone.a','S','instagram',0,1),(4,'carol','c','clone.b','S','instagram',0,1),(5,'paused','p','ig','S','instagram',1,1);").unwrap();
        let mut ctx = Context {
            platform: super::super::Platform::Instagram,
            serials: vec!["S".into()],
            packages: vec!["ig".into(), "empty".into()],
            prefix: "clone.".into(),
            multi: true,
            start_at: None,
            min_interval: 0,
            max_interval: 0,
        };
        let result = targets(&db, &ctx).unwrap();
        assert_eq!(
            result
                .iter()
                .map(|t| t.username.as_deref())
                .collect::<Vec<_>>(),
            vec![Some(" Alice "), None, Some("carol")]
        );
        ctx.packages.clear();
        ctx.prefix.clear();
        assert!(targets(&db, &ctx)
            .unwrap()
            .iter()
            .all(|t| t.package.is_none()));
        db.execute(
            "INSERT INTO account VALUES(6,'thread_user','t@example',NULL,'S','threads',0,1)",
            [],
        )
        .unwrap();
        ctx.platform = super::super::Platform::Threads;
        ctx.packages.push("com.instagram.barcelona".into());
        let thread_targets = targets(&db, &ctx).unwrap();
        assert_eq!(thread_targets.len(), 1);
        assert_eq!(thread_targets[0].username.as_deref(), Some("thread_user"));
        assert_eq!(
            thread_targets[0].package.as_deref(),
            Some("com.instagram.barcelona")
        );
        ctx.packages.clear();
        ctx.serials = vec!["unbound".into()];
        let unbound = targets(&db, &ctx).unwrap();
        assert_eq!(unbound.len(), 1);
        assert_eq!(unbound[0].username, None);
        ctx.serials = vec!["S".into()];
        ctx.multi = false;
        let result = targets(&db, &ctx).unwrap();
        assert!(result.iter().all(|t| t.username.is_none()));
        assert_eq!(result.last().unwrap().package, None);
    }
}
