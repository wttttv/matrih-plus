use crate::{
    adb,
    feed::Hook,
    materials::library,
    task_settings,
    warmup::{self, assignment, hooks, Platform},
};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

const NAME: &str = "custom_script";
const EXPAND: &str = "expand_custom_script_prefix";

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn script_id(config: &Value) -> Option<i64> {
    config["custom_script_id"].as_i64().filter(|id| *id > 0)
}

pub(crate) fn external_field(key: &str) -> bool {
    matches!(
        key,
        "custom_script_id"
            | "selectedPlatform"
            | "official_packages"
            | "clone_package_prefix"
            | "enable_multi_account"
            | "min_interval"
            | "max_interval"
            | "rotate_proxy"
            | "close_app"
            | "switch_account_method"
            | "before_task_custom_script_id"
            | "before_task_wait_secs"
            | "before_task_continue_on_error"
    )
}

fn available_script(db: &Connection, config: &Value) -> Result<hooks::Script, String> {
    let id = script_id(config).ok_or("Specify the saved user script")?;
    hooks::stored_script(db, id)?
        .filter(|script| script.enabled)
        .ok_or_else(|| "User script removed or turned off".into())
}

pub(crate) fn package_name(package: &str) -> bool {
    !package.is_empty()
        && package.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

#[tauri::command]
pub async fn create_custom_script_assignment(
    app: AppHandle,
    context: assignment::Context,
    options: Map<String, Value>,
) -> Result<assignment::Created, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    let due = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(err)?
        .as_secs()
        / 60
        * 60;
    library(app, move |lib| {
        warmup::queue::initialize(&lib.db)?;
        enqueue(
            &lib.db,
            context,
            Value::Object(options),
            &online,
            &aliases,
            due,
        )
    })
    .await
}

fn enqueue(
    db: &Connection,
    mut context: assignment::Context,
    options: Value,
    online: &[String],
    aliases: &HashMap<String, String>,
    mut due: u64,
) -> Result<assignment::Created, String> {
    if !crate::feed::api::supported_platforms().contains(&context.platform.name()) {
        return Err("Device platform unavailable".into());
    }
    if context.min_interval > context.max_interval || context.max_interval > 1440 {
        return Err("Check the task interval".into());
    }
    if context.packages.iter().any(|name| !package_name(name)) {
        return Err("Incorrect package name".into());
    }
    context.prefix = context.prefix.trim().to_owned();
    let script = available_script(db, &options)?;
    if script.platform != "generic" && script.platform != context.platform.name() {
        return Err("The user scripting platform has changed".into());
    }
    context.multi &= script.platform != "generic";
    let physical = |serial: &str| {
        aliases
            .get(serial)
            .cloned()
            .unwrap_or_else(|| serial.to_owned())
    };
    let devices: HashSet<_> = online.iter().map(|serial| physical(serial)).collect();
    let mut seen = HashSet::new();
    context.serials = context
        .serials
        .into_iter()
        .map(|serial| physical(serial.trim()))
        .filter(|serial| !serial.is_empty() && seen.insert(serial.clone()))
        .collect();
    if context.serials.is_empty() {
        return Err("Choose at least one device".into());
    }
    let mut created = assignment::Created::default();
    context.serials.retain(|serial| {
        let available = devices.contains(serial);
        if !available {
            created.unavailable(serial);
        }
        available
    });
    let targets = assignment::targets_with_aliases(db, &context, aliases)?;
    let hook: Hook = serde_json::from_value(options.clone()).map_err(err)?;
    for (index, target) in targets.into_iter().enumerate() {
        let expand = target.package.is_none() && !context.prefix.is_empty();
        let mut config = json!({
            "script":NAME,"platform":context.platform,"source":"ui",
            "custom_script_id":script.id,"custom_script_name":script.name,"custom_script_platform":script.platform,
            "selectedPlatform":context.platform,"official_packages":context.packages,"clone_package_prefix":context.prefix,
            "enable_multi_account":context.multi,"min_interval":context.min_interval,"max_interval":context.max_interval,
            "close_app":options["close_app"].as_bool().unwrap_or(true),
            "switch_account_method":options["switch_account_method"].as_str().unwrap_or("profile"),
            "package":target.package.as_deref().unwrap_or_else(||context.platform.package()),
            "username":target.username,"job_count":index,
            "rotate_proxy":hook.rotate_proxy,
            "before_task_custom_script_id":hook.before_task_custom_script_id,
            "before_task_wait_secs":hook.before_task_wait_secs.min(600),
            "before_task_continue_on_error":hook.before_task_continue_on_error,
        });
        if expand {
            config[EXPAND] = json!(context.prefix);
        }
        // The manual creator saves launch parameters separately from the queue row.
        let snapshot = config.to_string();
        config["settings_group_id"] = Value::Null;
        config["start_time"] = json!("");
        created.insert(db, &target.serial, &config.to_string(), due, |db, id| {
            db.execute(
                "INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",
                params![id, snapshot],
            )
            .map_err(err)?;
            Ok(())
        });
        due += 60 * warmup::choose(context.min_interval, context.max_interval);
    }
    Ok(created)
}

pub(crate) fn expanding(config: &Value) -> bool {
    config[EXPAND]
        .as_str()
        .is_some_and(|prefix| !prefix.trim().is_empty())
}

async fn expand(
    app: &AppHandle,
    id: i64,
    serial: &str,
    mut config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    let listing = tokio::select! {
        biased;
        _=stop.cancelled()=>return Ok(()),
        result=adb::run(Some(serial),&["shell","pm","list","packages"])=>result?,
    };
    let packages =
        warmup::queue::clone_packages(&listing, config[EXPAND].as_str().unwrap_or_default())
            .map(str::to_owned)
            .collect::<Vec<_>>();
    if let Some(object) = config.as_object_mut() {
        object.remove(EXPAND);
    }
    let key = crate::activity::session_key()?;
    if stop.is_cancelled() {
        return Ok(());
    }
    library(app.clone(), move |lib| {
        assignment::create_task_clones(&lib.db, id, &key, &config, &packages)
    })
    .await
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    if expanding(&config) {
        return expand(app, id, serial, config, stop).await;
    }
    let platform: Platform = serde_json::from_value(config["platform"].clone()).map_err(err)?;
    let package = config["package"]
        .as_str()
        .unwrap_or_else(|| platform.package());
    if !package_name(package) {
        return Err("Incorrect package name".into());
    }
    let username = config["username"]
        .as_str()
        .filter(|name| !name.trim().is_empty());
    let hook: Hook = serde_json::from_value(config.clone()).map_err(err)?;
    if hook.rotate_proxy {
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=crate::feed::rotation::before(app,serial,username)=>result?,
        }
    }
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Ok(());
        }
        // A reinstall may allocate its own temporary forward to stop the old agent.
        adb::install_companion(app, serial, agent).await?;
    }
    adb::start_phone_agent_until(serial, stop).await?;
    if stop.is_cancelled() {
        return Ok(());
    }
    let key = crate::activity::session_key()?;
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect agent port")?;
    let mut entered = false;
    let mut host_user = None;
    let result=async {
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=hooks::before_script(port,app,serial,package,platform.name(),username,
                hook.before_task_custom_script_id,hook.before_task_wait_secs,hook.before_task_continue_on_error)=>result?,
        }
        let script=library(app.clone(),{
            let config=config.clone();
            move|lib|available_script(&lib.db,&config)
        }).await?;
        if stop.is_cancelled(){return Ok(());}
        if script.platform!="generic" {
            host_user=task_settings::work_users(app,serial).await?.1;
            let method=config["switch_account_method"].as_str().unwrap_or("profile");
            let language=config["language"].as_str().unwrap_or("");
            let wait=config["dialog_wait_time"].as_u64().unwrap_or(0);
            let ready=async {
                match platform {
                    Platform::Instagram=>warmup::prepare_instagram_for_user(serial,port,package,wait,language,username,
                        method,false,host_user.as_deref()).await,
                    Platform::Threads=>warmup::threads::prepare_for_user(serial,port,package,wait,language,username,
                        method,host_user.as_deref()).await,
                }
            };
            tokio::select! {biased; _=stop.cancelled()=>return Ok(()), result=ready=>result?}
            entered=true;
        }
        let root=app.path().app_data_dir().map_err(err)?;
        let db=Connection::open(root.join("materials.sqlite3")).map_err(err)?;
        db.busy_timeout(Duration::from_secs(4)).map_err(err)?;
        let db=std::sync::Mutex::new(db);
        let report=|line:&str|{
            if let Err(error)=crate::activity::task_message(&db.lock().unwrap(),id,&key,line){
                log::warn!("Error of logging task {id}: {error}");
            }
        };
        report(&format!("Launch of the script \"{}\"",script.name));
        hooks::run_with_device(&script,app,serial,package,&script.platform,username,false,port,stop,&report).await
    }.await;
    if entered && !stop.is_cancelled() && config["close_app"].as_bool().unwrap_or(true) {
        if let Err(error) =
            warmup::close::instagram_for_user(serial, package, host_user.as_deref()).await
        {
            log::warn!("Failed to close the application in {id} : {error}");
        }
    }
    let _ = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_script_looks_up_latest_enabled_definition_and_never_reuses_id() {
        let mut db = Connection::open_in_memory().unwrap();
        let mut script = hooks::Script {
            name: "fixture".into(),
            command: "/bin/echo original".into(),
            ..Default::default()
        };
        let id = hooks::save_script(&mut db, script.clone()).unwrap();
        let options = json!({"custom_script_id":id});
        assert_eq!(
            available_script(&db, &options)
                .unwrap()
                .command,
            "/bin/echo original"
        );
        script.id = Some(id);
        script.command = "/bin/echo edited".into();
        hooks::save_script(&mut db, script.clone()).unwrap();
        assert_eq!(
            available_script(&db, &options)
                .unwrap()
                .command,
            "/bin/echo edited"
        );
        script.enabled = false;
        hooks::save_script(&mut db, script.clone()).unwrap();
        assert!(available_script(&db, &options).is_err());
        db.execute("DELETE FROM warmup_custom_scripts WHERE id=?", [id])
            .unwrap();
        assert!(available_script(&db, &options).is_err());
        assert!(hooks::save_script(&mut db, script.clone()).is_err());
        script.id = None;
        assert!(hooks::save_script(&mut db, script).unwrap() > id);
        assert!(script_id(&json!({"custom_script_id":"1"})).is_none());
        assert!(script_id(&json!({"custom_script_id":1.0})).is_none());
    }

    #[test]
    fn generic_assignment_keeps_physical_targets_partial_failure_and_safe_parameters() {
        let mut db = Connection::open_in_memory().unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(device,platform,status,username,packagename,email,id);
            INSERT INTO account VALUES('A','threads',0,'account','com.instagram.barcelona','account@example.test',1);
            CREATE TRIGGER reject_fixture BEFORE INSERT ON warmup_tasks WHEN NEW.serial='B'
            BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        let script = hooks::Script {
            name: "fixture".into(),
            command: "/bin/echo example".into(),
            env_json: r#"{"EXAMPLE":"value"}"#.into(),
            ..Default::default()
        };
        let id = hooks::save_script(&mut db, script).unwrap();
        let context = assignment::Context {
            platform: Platform::Threads,
            serials: vec![
                " TCP ".into(),
                "A".into(),
                "B".into(),
                "C".into(),
                "off".into(),
            ],
            packages: vec!["com.instagram.barcelona".into()],
            prefix: "\u{00a0} ".into(),
            multi: true,
            start_at: None,
            min_interval: 3,
            max_interval: 3,
        };
        let posted = enqueue(
            &db,
            context,
            json!({"custom_script_id":id,"rotate_proxy":true}),
            &["TCP".into(), "B".into(), "C".into()],
            &HashMap::from([("TCP".into(), "A".into())]),
            120,
        )
        .unwrap();
        assert_eq!(posted.ids.len(), 2);
        assert_eq!(posted.failed_devices, ["B"]);
        assert_eq!(posted.unavailable_devices, ["off"]);
        let mut stmt = db
            .prepare("SELECT serial,due,config FROM warmup_tasks ORDER BY id")
            .unwrap();
        let mut cursor = stmt.query([]).unwrap();
        for (serial, at, position) in [("A", 120, 0), ("C", 480, 2)] {
            let row = cursor.next().unwrap().unwrap();
            assert_eq!(row.get::<_, String>(0).unwrap(), serial);
            assert_eq!(row.get::<_, i64>(1).unwrap(), at);
            let config: Value = serde_json::from_str(&row.get::<_, String>(2).unwrap()).unwrap();
            assert_eq!(config["job_count"], position);
            assert_eq!(config["platform"], "threads");
            assert_eq!(config["custom_script_platform"], "generic");
            assert_eq!(config["rotate_proxy"], true);
            assert_eq!(config["enable_multi_account"], false);
            assert!(config["username"].is_null());
            assert_eq!(config["clone_package_prefix"], "");
            assert!(!expanding(&config));
            assert!(config.get("command").is_none() && config.get("env_json").is_none());
        }
    }
}
