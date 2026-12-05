pub(crate) mod ledger;

use crate::{
    activity, adb,
    feed::Hook,
    materials::library,
    warmup::{self, assignment, Platform},
};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

const SCRIPT: &str = "delete_reel";
const CLONES: &str = "expand_delete_reel_prefix";

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn threshold(value: &Value) -> Result<i32, String> {
    value
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())
        .ok_or_else(|| "Enter the entire maximum number of views".into())
}

fn require_instagram(platform: Platform) -> Result<(), String> {
    if platform != Platform::Instagram || !crate::feed::api::supported_platforms().contains(&"instagram") {
        return Err("Reels removal is available for Instagram".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_delete_reel_assignment(
    app: AppHandle,
    mut context: assignment::Context,
) -> Result<Value, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    require_instagram(context.platform)?;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    library(app, move |lib| {
        let (targets, issues) = assignment::scoped_targets(&lib.db, &mut context, &online, &aliases)?;
        Ok(json!({"targets":targets,"issues":issues,"android_users":users}))
    })
    .await
}

#[tauri::command]
pub async fn create_delete_reel_assignment(
    app: AppHandle,
    context: assignment::Context,
    options: Map<String, Value>,
    expected: Vec<assignment::Target>,
    expected_android_users: HashMap<String, Option<String>>,
) -> Result<assignment::Created, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    require_instagram(context.platform)?;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    if expected
        .iter()
        .any(|target| users.get(&target.serial) != expected_android_users.get(&target.serial))
    {
        return Err("Android's working profile has changed. Check preview again.".into());
    }
    let due = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(error)?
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
            Some(&expected),
            &users,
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
    expected: Option<&[assignment::Target]>,
    users: &HashMap<String, Option<String>>,
) -> Result<assignment::Created, String> {
    let max_views = threshold(&options["max_views"])?;
    let hook: Hook = serde_json::from_value(options.clone()).map_err(error)?;
    let (targets, mut created) = assignment::scoped_targets(db, &mut context, online, aliases)?;
    if expected.is_some_and(|approved| targets.iter().any(|target| !approved.contains(target))) {
        return Err(
            "Revise the preview and confirm the task again.".into(),
        );
    }
    for (index, target) in targets.into_iter().enumerate() {
        let mut config = json!({
            "script": SCRIPT, "platform": "instagram", "source": "ui",
            "package": target.package.as_deref().unwrap_or_else(||Platform::Instagram.package()),
            "username": target.username, "max_views": max_views,
            "reel_android_user": users.get(&target.serial).and_then(|user|user.as_deref()),
            "selectedPlatform": "instagram", "official_packages": context.packages,
            "clone_package_prefix": context.prefix, "enable_multi_account": context.multi,
            "min_interval": context.min_interval,"max_interval": context.max_interval,"job_count": index,
            "close_app": options["close_app"].as_bool().unwrap_or(true),
            "rotate_proxy": hook.rotate_proxy,
            "before_task_custom_script_id": hook.before_task_custom_script_id,
            "before_task_wait_secs": hook.before_task_wait_secs.min(600),
            "before_task_continue_on_error": hook.before_task_continue_on_error,
        });
        if target.package.is_none() && !context.prefix.is_empty() {
            config[CLONES] = json!(context.prefix);
        }
        // Native task settings are snapshotted by the shared queue trigger.
        created.insert(db, &target.serial, &config.to_string(), due, |_, _| Ok(()));
        due += 60 * warmup::choose(context.min_interval, context.max_interval);
    }
    Ok(created)
}

pub(crate) fn expanding(config: &Value) -> bool {
    config[CLONES].as_str().is_some_and(|p| !p.is_empty())
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    mut config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    if config["platform"] != "instagram" {
        return Err("The Wrong Reels Removal Platform".into());
    }
    let max_views = threshold(&config["max_views"])?;
    let session = activity::session_key()?;
    let host_user = match config.get("reel_android_user") {
        Some(Value::Null) => None,
        Some(Value::String(user))
            if !user.is_empty() && user.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            Some(user.clone())
        }
        _ => return Err("Android profile is not saved for the task. Update the preview.".into()),
    };
    if let Some(prefix) = config[CLONES]
        .as_str()
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
    {
        if config["enable_multi_account"] == true {
            return Err("For assignment by accounts, a tied package is required".into());
        }
        let packages = tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=adb::run_as_user(Some(serial),&["shell","pm","list","packages"],host_user.as_deref())=>result?,
        };
        let packages = warmup::queue::clone_packages(&packages, &prefix)
            .filter(|package| {
                !config["official_packages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|explicit| explicit.as_str() == Some(*package))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        config.as_object_mut().unwrap().remove(CLONES);
        if stop.is_cancelled() {
            return Ok(());
        }
        let stop = stop.clone();
        return library(app.clone(), move |lib| {
            ledger::expand(&mut lib.db, id, &session, &config, &packages, &stop)
        })
        .await;
    }
    let package = config["package"]
        .as_str()
        .unwrap_or_else(|| Platform::Instagram.package());
    if !crate::custom_scripts::package_name(package) {
        return Err("The incorrect name of the Instagram package".into());
    }
    let username = config["username"].as_str().filter(|u| !u.trim().is_empty());
    if config["enable_multi_account"] == true && username.and_then(assignment::normalized_handle).is_none() {
        return Err("The task is not tied to an Instagram account".into());
    }
    let hook: Hook = serde_json::from_value(config.clone()).map_err(error)?;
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
        adb::install_companion(app, serial, agent).await?;
    }
    adb::start_phone_agent_until(serial, stop).await?;
    if stop.is_cancelled() {
        return Ok(());
    }
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect agent port")?;
    let result = async {
        let host_user = host_user.as_deref();
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=prepare(port,app,serial,package,username,host_user,&hook)=>result?,
        }
        let database = app.path().app_data_dir().map_err(error)?.join("materials.sqlite3");
        let request = json!({"action":"instagram_delete_reels","package":package,"username":username,"max_views":max_views});
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=tokio::time::timeout(Duration::from_secs(360),exchange(port,request,database,id,session))=>{
                result.map_err(|_| "Instagram did not return the removal")??;
            }
        }
        if !stop.is_cancelled() && config["close_app"]!=false {
            if let Err(error) = warmup::close::instagram_for_user(serial,package,host_user).await {
                log::warn!("Failed to shut down Instagram: {error}");
            }
        }
        Ok(())
    }.await;
    let _ = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

async fn prepare(
    port: u16,
    app: &AppHandle,
    serial: &str,
    package: &str,
    username: Option<&str>,
    host_user: Option<&str>,
    hook: &Hook,
) -> Result<(), String> {
    let version =
        warmup::rpc_with_timeout(port, json!({"action":"instagram_delete_reels_version"}), 6)
            .await?;
    if version != 1 {
        return Err("Established Agent Does Not Support Reels Deletion".into());
    }
    warmup::hooks::before_script(
        port,
        app,
        serial,
        package,
        "instagram",
        username,
        hook.before_task_custom_script_id,
        hook.before_task_wait_secs,
        hook.before_task_continue_on_error,
    )
    .await?;
    if host_user.is_some() {
        let target = format!("{package}/com.instagram.mainactivity.LauncherActivity");
        let output = adb::run_as_user(
            Some(serial),
            &["shell", "am", "start", "-n", &target],
            host_user,
        )
        .await?;
        if output.contains("Error") || output.contains("Exception") {
            return Err("Instagram's work profile is not open".into());
        }
    }
    warmup::prepare_instagram_for_user(
        serial, port, package, 0, "", username, "profile", false, host_user,
    )
    .await
}

async fn database_call<T: Send + 'static>(
    path: PathBuf,
    work: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(move || {
        let mut db = Connection::open(path).map_err(error)?;
        db.busy_timeout(Duration::from_secs(4)).map_err(error)?;
        work(&mut db)
    })
    .await
    .map_err(error)?
}

async fn exchange(
    port: u16,
    request: Value,
    database: PathBuf,
    id: i64,
    session: String,
) -> Result<(), String> {
    let mut socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(error)?;
    socket
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(error)?;
    let (reader, mut writer) = socket.split();
    let mut reader = BufReader::new(reader);
    let mut issued = None::<String>;
    loop {
        let mut frame = Vec::new();
        (&mut reader)
            .take(16384)
            .read_until(b'\n', &mut frame)
            .await
            .map_err(error)?;
        if frame.last() != Some(&b'\n') {
            return Err("Android connection interrupted or response corrupted".into());
        }
        let response: Value = serde_json::from_slice(&frame).map_err(error)?;
        let key = session.clone();
        let reply = match response["event"].as_str() {
            Some("reel_delete_permit") if issued.is_none() => {
                let target = response["target"]
                    .as_str()
                    .ok_or("No roller ID")?
                    .to_owned();
                let views = response["views"]
                    .as_i64()
                    .ok_or("No proven view counter")?;
                let permit = database_call(database.clone(), move |db| {
                    ledger::arm(db, id, &key, &target, views)
                })
                .await?;
                issued = Some(permit.clone());
                permit
            }
            Some("reel_delete_confirmed")
                if response["permit"]
                    .as_str()
                    .is_some_and(|t| Some(t) == issued.as_deref()) =>
            {
                let permit = issued.take().unwrap();
                database_call(database.clone(), move |db| {
                    ledger::acknowledge(db, id, &key, &permit)
                })
                .await?;
                "ok".into()
            }
            Some("reel_delete_final")
                if response["permit"]
                    .as_str()
                    .is_some_and(|t| Some(t) == issued.as_deref()) =>
            {
                let permit = issued.as_ref().unwrap().clone();
                database_call(database.clone(), move |db| {
                    ledger::authorize_final(db, id, &key, &permit)
                })
                .await?;
                "ok".into()
            }
            Some("reel_delete_log") => {
                let text = response["message"]
                    .as_str()
                    .ok_or("Incorrect agent log")?
                    .to_owned();
                database_call(database.clone(), move |db| {
                    if activity::task_message(db, id, &key, &text)? == 0 {
                        return Err("Task closed".into());
                    }
                    Ok(())
                })
                .await?;
                "ok".into()
            }
            Some(_) => return Err("Incorrect Deletion Agent Event".into()),
            None => {
                if let Some(message) = response["error"].as_str() {
                    return Err(message.into());
                }
                if response["result"] == "complete" && issued.is_none() {
                    return Ok(());
                }
                return Err("Removal result unconfirmed".into());
            }
        };
        writer
            .write_all(format!("{reply}\n").as_bytes())
            .await
            .map_err(error)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warmup::assignment::scoped_android_user;

    #[test]
    fn physical_target_keeps_a_legacy_profile_from_its_active_transport() {
        let mut configured =
            HashMap::from([("TCP".into(), "10".into()), ("old".into(), "14".into())]);
        let aliases = HashMap::from([
            ("TCP".into(), "REAL".into()),
            ("second".into(), "REAL".into()),
            ("old".into(), "REAL".into()),
        ]);
        let online = vec!["TCP".into(), "second".into()];
        assert_eq!(
            scoped_android_user("REAL", &online, &aliases, &configured)
                .unwrap()
                .as_deref(),
            Some("10")
        );
        configured.insert("second".into(), "12".into());
        assert!(scoped_android_user("REAL", &online, &aliases, &configured).is_err());
        configured.insert("REAL".into(), "13".into());
        assert_eq!(
            scoped_android_user("REAL", &online, &aliases, &configured)
                .unwrap()
                .as_deref(),
            Some("13")
        );
    }

    #[test]
    fn multi_preview_uses_bound_accounts_with_their_own_packages() {
        let db = Connection::open_in_memory().unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(device,platform,status,username,packagename,email,id);
            INSERT INTO account VALUES('A','instagram',0,'Alice','fixture.clone','fixture@example.test',1);").unwrap();
        let mut context = assignment::Context {
            platform: Platform::Instagram,
            serials: vec!["A".into()],
            packages: vec!["fixture.clone".into(), "com.instagram.android".into()],
            prefix: String::new(),
            multi: true,
            start_at: None,
            min_interval: 0,
            max_interval: 0,
        };
        let aliases = HashMap::new();
        let online = vec!["A".into()];
        let (targets, issues) = assignment::scoped_targets(&db, &mut context, &online, &aliases).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].package.as_deref(), Some("fixture.clone"));
        assert_eq!(targets[0].username.as_deref(), Some("alice"));
        assert_eq!(issues.failed_devices, ["A"]);
        context.packages.clear();
        let (without_filter, issues) =
            assignment::scoped_targets(&db, &mut context, &online, &aliases).unwrap();
        assert!(targets == without_filter);
        assert!(issues.failed_devices.is_empty());
        db.execute("UPDATE account SET username='different'", [])
            .unwrap();
        assert!(enqueue(
            &db,
            context,
            json!({"max_views":0}),
            &online,
            &aliases,
            100,
            Some(&targets),
            &HashMap::new()
        )
        .is_err());
        let count: i64 = db
            .query_row("SELECT count(*) FROM warmup_tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn no_reply_after_a_permit_survives_a_database_reopen() {
        let path =
            std::env::temp_dir().join(format!("matrih-delete-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Connection::open(&path).unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state)
            VALUES(9,'fixture','{\"script\":\"delete_reel\",\"platform\":\"instagram\",\"max_views\":0}',0,'running')",
            []).unwrap();
        let session: String = db
            .query_row("SELECT token FROM activity_session WHERE task=9", [], |r| {
                r.get(0)
            })
            .unwrap();
        drop(db);

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            assert!(lines
                .next_line()
                .await
                .unwrap()
                .unwrap()
                .contains("instagram_delete_reels"));
            writer.write_all(b"{\"event\":\"reel_delete_permit\",\"target\":\"verified-reel-a\",\"views\":0}\n").await.unwrap();
            let permit = lines.next_line().await.unwrap().unwrap();
            assert!(uuid::Uuid::parse_str(&permit).is_ok());
            writer
                .write_all(
                    format!("{{\"event\":\"reel_delete_final\",\"permit\":\"{permit}\"}}\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("ok"));
            // Disappear after receiving the one-time final permission.
        });
        let request = json!({"action":"instagram_delete_reels"});
        assert!(exchange(port, request, path.clone(), 9, session.clone())
            .await
            .is_err());
        mock.await.unwrap();
        let mut restarted = Connection::open(&path).unwrap();
        ledger::recover(&mut restarted, &[]).unwrap();
        let state: String = restarted
            .query_row("SELECT state FROM warmup_tasks WHERE id=9", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(state, "uncertain");
        assert!(ledger::arm(&mut restarted, 9, &session, "verified-reel-b", 0).is_err());
        drop(restarted);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn manual_assignment_freezes_threshold_for_each_physical_target() {
        let db = Connection::open_in_memory().unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch(
            "CREATE TABLE account(device,platform,status,username,packagename,email,id);",
        )
        .unwrap();
        let aliases = HashMap::from([("TCP".into(), "A".into())]);
        let context = assignment::Context {
            platform: Platform::Instagram,
            serials: vec!["TCP".into(), " A ".into(), "off".into()],
            packages: vec!["com.instagram.android".into()],
            prefix: "\u{00a0} ".into(),
            multi: false,
            start_at: None,
            min_interval: 0,
            max_interval: 0,
        };
        let created = enqueue(
            &db,
            context,
            json!({"max_views":23}),
            &["TCP".into()],
            &aliases,
            100,
            None,
            &HashMap::from([("A".into(), Some("10".into()))]),
        )
        .unwrap();
        assert_eq!(created.ids.len(), 1);
        assert_eq!(created.unavailable_devices, ["off"]);
        let (serial,config,snapshot):(String,String,String)=db.query_row(
            "SELECT serial,config,script_config FROM warmup_tasks JOIN api_task_params ON task_id=id",[],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).unwrap();
        assert_eq!(serial, "A");
        assert_eq!(snapshot, config);
        let config: Value = serde_json::from_str(&config).unwrap();
        assert_eq!(config["max_views"], 23);
        assert_eq!(config["reel_android_user"], "10");
        assert!(!expanding(&config));
    }
}
