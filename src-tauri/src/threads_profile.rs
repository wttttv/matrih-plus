use crate::{
    adb,
    feed::Hook,
    materials::library,
    task_settings,
    warmup::{self, assignment, Platform},
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

const SCRIPT: &str = "profile";

#[tauri::command]
pub async fn create_threads_profile_assignment(
    app: AppHandle,
    context: assignment::Context,
    options: Map<String, Value>,
) -> Result<assignment::Created, String> {
    if context.platform != Platform::Threads {
        return Err("Choose Threads".into());
    }
    create_assignment(app, context, options).await
}

#[tauri::command]
pub async fn create_instagram_profile_assignment(
    app: AppHandle,
    context: assignment::Context,
    options: Map<String, Value>,
) -> Result<assignment::Created, String> {
    if context.platform != Platform::Instagram {
        return Err("Choose Instagram".into());
    }
    create_assignment(app, context, options).await
}

async fn create_assignment(
    app: AppHandle,
    context: assignment::Context,
    options: Map<String, Value>,
) -> Result<assignment::Created, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    let profile = task_settings::load_threads_profile(app.clone())?;
    let due = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(error)?
        .as_secs()
        / 60
        * 60;
    library(app, move |lib| {
        warmup::queue::initialize(&lib.db)?;
        enqueue(&lib.db, &context, options, profile, &online, &aliases, due)
    })
    .await
}

#[tauri::command]
pub async fn preview_threads_profile_assignment(
    app: AppHandle,
    context: assignment::Context,
) -> Result<Vec<Value>, String> {
    if context.platform != Platform::Threads {
        return Err("Choose Threads".into());
    }
    preview_assignment(app, context).await
}

#[tauri::command]
pub async fn preview_instagram_profile_assignment(
    app: AppHandle,
    context: assignment::Context,
) -> Result<Vec<Value>, String> {
    if context.platform != Platform::Instagram {
        return Err("Choose Instagram".into());
    }
    preview_assignment(app, context).await
}

async fn preview_assignment(
    app: AppHandle,
    context: assignment::Context,
) -> Result<Vec<Value>, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    let unavailable = context
        .serials
        .iter()
        .filter(|serial| {
            let physical = aliases.get(*serial).unwrap_or(*serial);
            !online
                .iter()
                .any(|device| device == *serial || aliases.get(device) == Some(physical))
        })
        .cloned()
        .collect::<Vec<_>>();
    if !unavailable.is_empty() {
        return Err(format!(
            "Selected devices not available: {}",
            unavailable.join(", ")
        ));
    }
    assignment::preview_warmup_assignment(app, context).await
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn enqueue(
    db: &Connection,
    context: &assignment::Context,
    options: Map<String, Value>,
    profile: Map<String, Value>,
    online: &[String],
    aliases: &std::collections::HashMap<String, String>,
    mut due: u64,
) -> Result<assignment::Created, String> {
    if context.max_interval > 1440 || context.max_interval < context.min_interval {
        return Err("Check the task interval".into());
    }
    let targets = assignment::targets_with_aliases(db, context, aliases)?;
    let mut created = assignment::Created::default();
    let mut job_count = 0;
    for target in targets {
        let physical = aliases.get(&target.serial).unwrap_or(&target.serial);
        if !online
            .iter()
            .any(|serial| serial == &target.serial || aliases.get(serial) == Some(physical))
        {
            created.unavailable(physical);
            continue;
        }
        let mut initial = options.clone();
        initial.insert("job_count".into(), json!(job_count));
        job_count += 1;
        if let Some(username) = target.username.as_ref() {
            initial.insert("username".into(), json!(username));
        }
        let mut snapshot = profile.clone();
        snapshot.extend(initial.clone());
        let saved = Value::Object(snapshot).to_string();
        let expand = target.package.is_none() && !context.prefix.trim().is_empty();
        initial.insert("script".into(), json!(SCRIPT));
        initial.insert("platform".into(), json!(context.platform));
        initial.insert(
            "package".into(),
            json!(target
                .package
                .as_deref()
                .unwrap_or(context.platform.package())),
        );
        if expand {
            initial.insert("expand_profile_prefix".into(), json!(context.prefix.trim()));
        }
        // The queue's trigger for older tasks must leave this profile snapshot to the creator.
        initial.insert("settings_group_id".into(), Value::Null);
        initial.insert("start_time".into(), json!(""));
        created.insert(
            db,
            physical,
            &Value::Object(initial).to_string(),
            due,
            |db, id| {
                db.execute(
                    "INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",
                    params![id, saved],
                )
                .map(|_| ())
                .map_err(error)
            },
        );
        due += 60 * warmup::choose(context.min_interval, context.max_interval);
    }
    Ok(created)
}

pub(crate) fn get_string(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn pick<'a>(v: &'a Value, singular: &str, plural: &str) -> &'a str {
    let one = get_string(&v[singular]);
    if !one.trim().is_empty() {
        return one;
    }
    let items: Vec<_> = get_string(&v[plural])
        .lines()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    if items.is_empty() {
        return "";
    }
    let idx = if v["profile_order"] == "sequential" {
        v["job_count"]
            .as_u64()
            .or_else(|| v["job_count"].as_str()?.parse::<u64>().ok())
            .unwrap_or(0)
    } else {
        rand::random::<u64>()
    };
    items[(idx % items.len() as u64) as usize]
}

async fn settings(app: &AppHandle, id: i64, config: &Value) -> Result<Value, String> {
    let data = library(app.clone(), move |lib| {
        lib.db
            .query_row(
                "SELECT script_config FROM api_task_params WHERE task_id=?",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(error)
    })
    .await?;
    let mut merged = config
        .as_object()
        .cloned()
        .ok_or("Profile parameters should be the object")?;
    if let Some(snapshot) = data
        .as_deref()
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(s).ok())
    {
        merged.extend(snapshot);
    } else if matches!(config["settings"].as_str(), Some("group" | "group_file")) {
        if let Some(group) = config["settings_group_id"].as_u64().filter(|n| *n > 0) {
            if let Ok(mut live) = task_settings::load_threads_profile_group(app, group) {
                live.extend(merged);
                merged = live;
            }
        }
    }
    Ok(Value::Object(merged))
}

async fn expand_clones(
    app: &AppHandle,
    id: i64,
    serial: &str,
    config: Value,
    prefix: &str,
) -> Result<(), String> {
    let listing = adb::run(Some(serial), &["shell", "pm", "list", "packages"]).await?;
    let packages = listing
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .filter(|p| p.starts_with(prefix) && !warmup::queue::official_package(p))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let session = crate::activity::session_key()?;
    library(app.clone(), move |lib| {
        create_clone_rows(&lib.db, id, &session, &config, &packages)
    })
    .await
}

fn create_clone_rows(
    db:&Connection,id:i64,session:&str,config:&Value,packages:&[String],
)->Result<(),String>{
    let mut child=config.clone();
    if let Some(object)=child.as_object_mut(){object.remove("expand_profile_prefix");}
    assignment::create_task_clones(db,id,session,&child,packages)
}

async fn step(port: u16, package: &str, step: &str) -> Result<(), String> {
    warmup::rpc_with_timeout(
        port,
        json!({
            "action":"threads_profile_edit","package":package,"step":step
        }),
        35,
    )
    .await
    .map(|_| ())
}

pub(crate) async fn prepare_ime(serial: &str, user: Option<&str>) -> Result<(), String> {
    const IME: &str = "local.matrih.plus/.FastInputIME";
    let mut read = vec!["shell", "settings"];
    if let Some(user) = user {
        read.extend(["--user", user]);
    }
    read.extend(["get", "secure", "default_input_method"]);
    if adb::run(Some(serial), &read).await? == IME {
        return Ok(());
    }
    for action in ["enable", "set"] {
        let mut args = vec!["shell", "ime", action];
        if let Some(user) = user {
            args.extend(["--user", user]);
        }
        args.push(IME);
        adb::run(Some(serial), &args).await?;
    }
    if adb::run(Some(serial), &read).await? == IME {
        Ok(())
    } else {
        Err("Android did not choose FastInputIME".into())
    }
}

pub(crate) async fn enter_text(
    serial: &str,
    user: Option<&str>,
    value: &str,
) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let clear = adb::run_as_user(
        Some(serial),
        &[
            "shell",
            "am",
            "broadcast",
            "-a",
            "ADB_CLEAR_TEXT",
            "-p",
            "local.matrih.plus",
        ],
        user,
    )
    .await?;
    if !clear.contains("Broadcast completed: result=-1") {
        return Err("The keyboard did not confirm the cleanup of the profile field".into());
    }
    let encoded = STANDARD.encode(value.as_bytes());
    let args = [
        "shell",
        "am",
        "broadcast",
        "-a",
        "ADB_INPUT_TEXT",
        "-p",
        "local.matrih.plus",
        "--es",
        "text",
        &encoded,
    ];
    let typed =
        adb::run_as_user_timeout(Some(serial), &args, user, Duration::from_secs(30)).await?;
    if !typed.contains("Broadcast completed: result=-1") {
        return Err("The keyboard did not confirm the entry of the profile text".into());
    }
    Ok(())
}

pub(crate) fn avatar_file(settings: &Value) -> Result<Option<std::path::PathBuf>, String> {
    let path = get_string(&settings["avatars_path"]);
    if path.is_empty() {
        return Ok(None);
    }
    let mut files = std::fs::read_dir(path)
        .map_err(error)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    if files.is_empty() {
        return Err("No avatar files found".into());
    }
    let index = rand::random_range(0..files.len());
    Ok(Some(files.swap_remove(index)))
}

pub(crate) async fn upload_avatar(
    serial: &str,
    local: &std::path::Path,
    work_user: Option<&str>,
    host_user: Option<&str>,
    report: &impl Fn(&str),
) -> Result<(), String> {
    let user = work_user.unwrap_or("0");
    let directory = format!("/storage/emulated/{user}/DCIM");
    let extension = local
        .extension()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .map(|value| format!(".{value}"))
        .unwrap_or_default();
    let remote = format!("{directory}/avatar-{}{extension}", uuid::Uuid::new_v4());
    let local = local.to_str().ok_or("Incorrect image name")?;
    match crate::feed::media::clean_dcim_at(serial, &directory, host_user).await {
        Ok(warnings) => {
            for warning in warnings {
                report(&warning);
            }
        }
        Err(err) => report(&err),
    }
    let upload = tokio::process::Command::new(adb::executable())
        .args(["-s", serial, "push", local, &remote])
        .kill_on_drop(true)
        .output();
    let uploaded = tokio::time::timeout(Duration::from_secs(660), upload)
        .await
        .map_err(|_| "Avatar transfer time is over")?
        .map_err(error)?;
    if !uploaded.status.success() {
        return Err(String::from_utf8_lossy(&uploaded.stderr).into_owned());
    }
    let quoted = crate::feed::media::shell_arg(&remote);
    if let Err(error) = adb::run(Some(serial), &["shell", "touch", &quoted]).await {
        report(&format!("Failed to update file time: {error}"));
    }
    crate::feed::media::scan(serial, &remote, host_user).await
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    let platform: Platform = serde_json::from_value(config["platform"].clone()).map_err(error)?;
    if let Some(prefix) = config["expand_profile_prefix"]
        .as_str()
        .filter(|p| !p.is_empty())
    {
        return tokio::select! {
            biased;
            _ = stop.cancelled() => Ok(()),
            result = expand_clones(app, id, serial, config.clone(), prefix) => result,
        };
    }
    let package = get_string(&config["package"]);
    if package.is_empty()
        || !package.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
    {
        return Err("Incorrect package name".into());
    }
    let config_data = settings(app, id, &config).await?;
    let username = config["username"]
        .as_str()
        .or(config_data["username"].as_str());
    let (work_user, host_user) = task_settings::work_users(app, serial).await?;
    let hook: Hook = serde_json::from_value(config_data.clone()).map_err(error)?;
    let session_key = crate::activity::session_key()?;
    let root = app.path().app_data_dir().map_err(error)?;
    let db = Connection::open(root.join("materials.sqlite3")).map_err(error)?;
    db.busy_timeout(Duration::from_secs(15)).map_err(error)?;
    let db = std::sync::Mutex::new(db);
    let report = |message: &str| {
        if let Err(error) =
            crate::activity::task_message(&db.lock().unwrap(), id, &session_key, message)
        {
            log::warn!("Error of logging task {id}: {error}");
        }
    };
    if hook.rotate_proxy {
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            result = crate::feed::rotation::before(app,serial,username) => result?,
        }
    }
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Ok(());
        }
        adb::install_companion(app, serial, agent).await?;
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    adb::start_phone_agent(serial).await?;
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect agent port")?;
    let mut entered = false;
    let edit = async {
        let (version_action, expected_version) = match platform {
            Platform::Threads => ("threads_profile_version", 2),
            Platform::Instagram => ("instagram_profile_version", 2),
        };
        let version = || warmup::rpc_with_timeout(port, json!({"action":version_action}), 6);
        if version().await != Ok(json!(expected_version)) {
            let _ = warmup::rpc_with_timeout(port, json!({"action":"stop"}), 6).await;
            for _ in 0..24 {
                if warmup::rpc_with_timeout(port, json!({"action":"ping"}), 2)
                    .await
                    .is_err()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            adb::start_phone_agent(serial).await?;
            if version().await != Ok(json!(expected_version)) {
                return Err(format!(
                    "The installed agent does not support filling in the {} profile",
                    platform.name()
                ));
            }
        }
        warmup::hooks::before_script(
            port,
            app,
            serial,
            package,
            platform.name(),
            username,
            hook.before_task_custom_script_id,
            hook.before_task_wait_secs,
            hook.before_task_continue_on_error,
        )
        .await?;
        if platform == Platform::Instagram {
            warmup::prepare_instagram_for_user(
                serial,
                port,
                package,
                config_data["dialog_wait_time"].as_u64().unwrap_or(0),
                get_string(&config_data["language"]),
                username,
                get_string(&config_data["switch_account_method"]),
                false,
                host_user.as_deref(),
            )
            .await?;
            entered = true;
            return crate::instagram_profile::run(
                crate::instagram_profile::Context {
                    app,
                    serial,
                    package,
                    port,
                    work_user: work_user.as_deref(),
                    host_user: host_user.as_deref(),
                    settings: &config_data,
                    stop,
                },
                &report,
            )
            .await;
        }
        warmup::threads::prepare(
            serial,
            port,
            package,
            config_data["dialog_wait_time"].as_u64().unwrap_or(0),
            get_string(&config_data["language"]),
            username,
            get_string(&config_data["switch_account_method"]),
        )
        .await?;
        entered = true;
        let ignored_username = pick(&config_data, "username_to", "usernames");
        if !ignored_username.is_empty() {
            report(&format!("[profile][threads] username '{ignored_username}' ignored: Threads usernames are owned by the linked Instagram account"));
        }
        step(port, package, "open").await.map_err(|error| {
            if error == "click profile tab failed" {
                format!("{serial} :{error}")
            } else {
                error
            }
        })?;
        let path = match avatar_file(&config_data) {
            Ok(path) => path,
            Err(e) => {
                report(&format!("[profile][threads] avatar skipped: {e}"));
                None
            }
        };
        if let Some(path) = path {
            upload_avatar(
                serial,
                &path,
                work_user.as_deref(),
                host_user.as_deref(),
                &report,
            )
            .await?;
            step(port, package, "avatar").await?;
            report("Threads avatar selected");
        }
        for (name, singular, plural, message) in [
            ("name", "nickname", "nicknames", "Name introduced"),
            ("bio", "bio", "bios", "Biography introduced"),
            ("link", "link_url", "link_urls", "Reference introduced"),
        ] {
            let value = pick(&config_data, singular, plural);
            if !value.is_empty() {
                prepare_ime(serial, host_user.as_deref()).await?;
                step(port, package, &format!("open_{name}")).await?;
                enter_text(serial, host_user.as_deref(), value).await?;
                let save = format!("save_{name}");
                // Keep the save separate so cancellation during text input never submits it.
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => return Ok(()),
                    result = step(port, package, &save) => result?,
                }
                report(message);
            }
        }
        step(port, package, "done").await?;
        report("[profile][threads] profile update completed");
        Ok(())
    };
    let result = tokio::select! {biased; _=stop.cancelled()=>Ok(()),result=edit=>result};
    if entered && !stop.is_cancelled() && config_data["close_app"] != Value::Bool(false) {
        if let Err(error) =
            warmup::close::instagram_for_user(serial, package, host_user.as_deref()).await
        {
            report(&format!("Failed to close the application: {error}"));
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
    fn variants_preserve_scalars_and_index_trimmed_lines() {
        let config = json!({
            "profile_order":"sequential","job_count":"+1",
            "nickname":"  X\nY  ","nicknames":"one\n two ",
            "bios":"\nOne\r\n  \t\nA###B\nC","link_urls":"https://example.org"
        });
        assert_eq!(pick(&config, "nickname", "nicknames"), "  X\nY  ");
        assert_eq!(pick(&config, "bio", "bios"), "A###B");
        assert_eq!(
            pick(&config, "link_url", "link_urls"),
            "https://example.org"
        );
        let config = json!({"profile_order":"sequential","job_count":" 1 ","bios":"one\ntwo"});
        assert_eq!(pick(&config, "bio", "bios"), "one");
    }

    #[test]
    fn assignment_keeps_profile_snapshot_and_counts_failed_attempt() {
        let db = Connection::open_in_memory().unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY, username TEXT, packagename TEXT, email TEXT, device TEXT, platform TEXT, status INTEGER);
            CREATE TRIGGER reject_fixture BEFORE INSERT ON warmup_tasks
            WHEN NEW.serial='B' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        let context = assignment::Context {
            platform: Platform::Threads,
            serials: vec!["A".into(), "offline".into(), "B".into(), "C".into()],
            packages: vec![Platform::Threads.package().into()],
            prefix: String::new(),
            multi: false,
            start_at: None,
            min_interval: 2,
            max_interval: 2,
        };
        let profile = json!({"bios":"one\ntwo\nthree"});
        let result = enqueue(
            &db,
            &context,
            Map::new(),
            profile.as_object().unwrap().clone(),
            &["wireless".into(), "B".into(), "C".into()],
            &[("wireless".into(), "A".into())].into_iter().collect(),
            600,
        )
        .unwrap();
        assert_eq!(result.failed_devices, ["B"]);
        assert_eq!(result.unavailable_devices, ["offline"]);
        let mut stmt=db.prepare("SELECT t.serial,t.due,p.script_config FROM warmup_tasks t JOIN api_task_params p ON p.task_id=t.id ORDER BY t.id").unwrap();
        let rows: Vec<(String, i64, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!((&*rows[0].0, rows[0].1), ("A", 600));
        assert_eq!((&*rows[1].0, rows[1].1), ("C", 840));
        let cfg: Value = serde_json::from_str(&rows[1].2).unwrap();
        assert_eq!(cfg["job_count"], 2);
        assert_eq!(cfg["bios"], "one\ntwo\nthree");
    }
    #[test]
    fn one_clone_rollback_does_not_undo_other_children() {
        let db = Connection::open_in_memory().unwrap();
        warmup::queue::initialize(&db).unwrap();
        let cfg = json!({"script":"profile","platform":"threads","job_count":4,"expand_profile_prefix":"com.clone","settings_group_id":null,"start_time":""});
        db.execute(
            "INSERT INTO warmup_tasks(serial,config,due,state) VALUES('A',?,600,'running')",
            [cfg.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(1,?)",
            [json!({"nicknames":"Saved"}).to_string()],
        )
        .unwrap();
        let session: String = db
            .query_row("SELECT token FROM activity_session WHERE task=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        db.execute_batch(
            "CREATE TRIGGER reject_clone BEFORE INSERT ON warmup_tasks
          WHEN json_extract(NEW.config,'$.package')='com.clone.B'
          BEGIN SELECT RAISE(ROLLBACK,'fixture'); END;",
        )
        .unwrap();
        create_clone_rows(
            &db,
            1,
            &session,
            &cfg,
            &[
                "com.clone.A".into(),
                "com.clone.B".into(),
                "com.clone.C".into(),
            ],
        )
        .unwrap();
        let mut query = db.prepare("SELECT json_extract(t.config,'$.package'),json_extract(t.config,'$.job_count'),json_extract(p.script_config,'$.nicknames')
          FROM warmup_tasks t JOIN api_task_params p ON p.task_id=t.id WHERE t.id>1 ORDER BY t.id").unwrap();
        let rows: Vec<(String, i64, String)> = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [
                ("com.clone.A".into(), 4, "Saved".into()),
                ("com.clone.C".into(), 4, "Saved".into())
            ]
        );
    }
}
