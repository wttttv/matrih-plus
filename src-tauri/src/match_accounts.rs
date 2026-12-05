mod review;

use crate::{
    activity, adb,
    materials::library,
    task_settings,
    warmup::{self, assignment, Platform},
};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

pub(crate) use review::initialize;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Destination {
    serial: String,
    platform: Platform,
    package: String,
}

#[derive(Deserialize)]
struct Found {
    handles: BTreeSet<String>,
    complete: bool,
}

pub(crate) fn parse_user(input: &str) -> Result<u32, String> {
    input
        .trim()
        .parse()
        .map_err(|_| "Unable to confirm Android profile".into())
}

fn physical(serial: &str) -> bool {
    !serial.is_empty() && !serial.contains(':') && !serial.contains("._adb-")
}

pub(crate) async fn assignment_scope(
    app: &AppHandle,
    transport: &str,
    expected: &str,
) -> Result<Option<String>, String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(app).await;
    let actual = aliases.get(transport).map_or(transport, String::as_str);
    if !online.iter().any(|serial| serial == transport) || !physical(actual) || actual != expected {
        return Err("Physical device changed or unavailable".into());
    }
    if !physical(transport) && adb::wireless_identity(transport).await?.as_deref() != Some(expected)
    {
        return Err("The hardware identifier of the wireless device has changed".into());
    }
    assignment::scoped_android_user(
        actual,
        &online,
        &aliases,
        &task_settings::work_users_snapshot(app)?,
    )
}

pub(crate) fn foreground_matches(activity: &str, package: &str, user: u32) -> bool {
    let key = format!("u{user}");
    for marker in ["topResumedActivity", "mResumedActivity", "ResumedActivity:"] {
        let mut records = activity
            .lines()
            .map(str::trim_start)
            .filter(|line| line.starts_with(marker))
            .peekable();
        if records.peek().is_some() {
            return records.all(|line| {
                let mut columns = line.split_ascii_whitespace();
                columns.find(|value| {
                    value.starts_with('u') && value[1..].bytes().all(|b| b.is_ascii_digit())
                }) == Some(&key)
                    && columns
                        .next()
                        .and_then(|component| component.split_once('/'))
                        .is_some_and(|(name, _)| name == package)
            });
        }
    }
    false
}

pub(crate) async fn verify_foreground(serial: &str, package: &str, user: u32) -> Result<(), String> {
    let output = adb::run(Some(serial), &[
        "shell", "dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'"
    ]).await?;
    if !foreground_matches(&output, package, user) {
        return Err("Open package not confirmed in selected Android profile".into());
    }
    Ok(())
}

fn task_options(options: &Value) -> Result<Value, String> {
    if !options.is_object() {
        return Err("Incorrect comparison parameters".into());
    }
    let mut result = json!({
        "rotate_proxy":options["rotate_proxy"] == true,
        "close_app":options["close_app"] != false,
    });
    if let Some(id) = options["before_task_custom_script_id"]
        .as_i64()
        .filter(|id| *id > 0)
    {
        result["before_task_custom_script_id"] = json!(id);
        result["before_task_wait_secs"] = json!(options["before_task_wait_secs"]
            .as_u64()
            .unwrap_or(0)
            .min(600));
        result["before_task_continue_on_error"] =
            json!(options["before_task_continue_on_error"] == true);
    }
    Ok(result)
}

#[tauri::command]
pub async fn account_match_review(
    app: AppHandle,
    id: i64,
) -> Result<Option<review::Review>, String> {
    library(app, move |lib| review::get(&lib.db, id)).await
}

#[tauri::command]
pub async fn confirm_account_match(
    app: AppHandle,
    id: i64,
    token: String,
    selected: BTreeSet<String>,
) -> Result<(), String> {
    library(app.clone(), move |lib| {
        review::request(&mut lib.db, id, &token, selected)
    })
    .await?;
    let _ = app.emit("reload_tasks", ());
    Ok(())
}

fn check_task(
    db: &Connection,
    id: i64,
    session: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    let running = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
          WHERE t.id=?1 AND t.state='running' AND s.token=?2)",
            params![id, session],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)?;
    if running && !stop.is_cancelled() {
        Ok(())
    } else {
        Err("Comparison stopped".into())
    }
}

fn save_child(
    db: &mut Connection,
    id: i64,
    session: &str,
    destination: &Destination,
    config: &Value,
    package: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    check_task(&tx, id, session, stop)?;
    let exists = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM account_match_child WHERE parent=?1 AND package=?2)",
            params![id, package],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)?;
    if exists {
        return Ok(());
    }
    let mut child = config.clone();
    child["package"] = json!(package);
    child["match_expand_prefix"] = Value::Null;
    child["match_parent"] = json!(id);
    let snapshot = child.to_string();
    tx.execute(
        "INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?1,?2,0,'child task')",
        params![destination.serial, snapshot],
    )
    .map_err(err)?;
    let child_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO api_task_params(task_id,script_config) VALUES(?1,?2)",
        params![child_id, snapshot],
    )
    .map_err(err)?;
    tx.execute(
        "INSERT INTO account_match_child VALUES(?1,?2,?3)",
        params![id, package, child_id],
    )
    .map_err(err)?;
    check_task(&tx, id, session, stop)?;
    tx.commit().map_err(err)
}

fn save_children(
    db: &mut Connection,
    id: i64,
    session: &str,
    destination: &Destination,
    config: &Value,
    packages: BTreeSet<String>,
    stop: &CancellationToken,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for package in packages {
        check_task(db, id, session, stop)?;
        if let Err(error) = save_child(db, id, session, destination, config, &package, stop) {
            errors.push(format!("{package} · {error}"));
        }
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    check_task(&tx, id, session, stop)?;
    for issue in errors {
        activity::task_message(
            &tx,
            id,
            session,
            &format!("The clone task is not created {issue}"),
        )?;
    }
    activity::task_message(&tx, id, session, "expanded to child tasks")?;
    tx.execute("UPDATE warmup_tasks SET state='completed',finished=unixepoch(),message='expanded to child tasks' WHERE id=?1",
        [id]).map_err(err)?;
    tx.commit().map_err(err)
}

async fn android_scan(
    port: u16,
    target: &Destination,
    user: u32,
    keep_app_open: bool,
) -> Result<Found, String> {
    let socket = TcpStream::connect(("127.0.0.1", port)).await.map_err(err)?;
    let (reader, mut writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    let request = json!({
        "action": "match_accounts_scan",
        "platform": target.platform.name(),
        "package": target.package,
        "android_user": user,
        "keep_app_open": keep_app_open,
    });
    writer
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(err)?;
    loop {
        let mut line = Vec::new();
        (&mut reader)
            .take(8192)
            .read_until(b'\n', &mut line)
            .await
            .map_err(err)?;
        if line.last() != Some(&b'\n') {
            return Err("Lost answer from Android".into());
        }
        let event: Value = serde_json::from_slice(&line).map_err(err)?;
        if event["event"] == "match_accounts_continue" {
            writer.write_all(b"ok\n").await.map_err(err)?;
        } else if let Some(error) = event["error"].as_str() {
            return Err(error.to_owned());
        } else {
            return serde_json::from_value(event["result"].clone()).map_err(err);
        }
    }
}

async fn scan(
    app: &AppHandle,
    transport: &str,
    target: &Destination,
    user: u32,
    config: &Value,
    apply: bool,
    stop: &CancellationToken,
) -> Result<Found, String> {
    let package = target.package.as_str();
    if !apply && config["rotate_proxy"] == true {
        tokio::select! { biased;
            _ = stop.cancelled() => return Err("Comparison stopped".into()),
            result = crate::feed::rotation::before(app,transport,None) => result?,
        }
    }
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Err("Comparison stopped".into());
        }
        adb::install_companion(app, transport, agent).await?;
    }
    adb::start_phone_agent_until(transport, stop).await?;
    if stop.is_cancelled() {
        return Err("Comparison stopped".into());
    }
    let port: u16 = adb::run(
        Some(transport),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect port of Android agent")?;
    let scope_user = user.to_string();
    let mut opened = false;
    let result = tokio::select! { biased;
        _ = stop.cancelled() => Err("Comparison stopped".into()),
        result = async {
            if warmup::rpc_with_timeout(port,json!({"action":"match_accounts_version"}),6).await? != 9 {
                return Err("Update your Android agent for matching".into());
            }
            if !apply {
                warmup::hooks::before_script(port,app,transport,package,target.platform.name(),None,
                    config["before_task_custom_script_id"].as_i64(),
                    config["before_task_wait_secs"].as_u64().unwrap_or(0),
                    config["before_task_continue_on_error"] == true).await?;
            }
            let activity = match target.platform {
                Platform::Instagram => "com.instagram.mainactivity.LauncherActivity",
                Platform::Threads => "com.instagram.barcelona.mainactivity.BarcelonaActivity",
            };
            let launch = adb::run_as_user(Some(transport), &["shell","am","start","-n",&format!("{package}/{activity}")],Some(&scope_user)).await?;
            if ["Error", "Exception", "Permission Denial"].iter().any(|message| launch.contains(message)) {
                return Err("Cannot open the selected package".into());
            }
            opened = true;
            for attempt in 0..10 {
                if verify_foreground(transport,package,user).await.is_ok() { break; }
                if attempt == 9 { return Err("The app is not open in the selected Android profile".into()); }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            let found=tokio::time::timeout(Duration::from_secs(83), android_scan(port,target,user,config["close_app"] == false)).await
                .map_err(|_| "It's time to read the account selector")??;
            verify_foreground(transport,package,user).await?;
            if found.handles.is_empty() || found.handles.len() > 100 ||
                found.handles.iter().any(|handle| assignment::normalized_handle(handle).as_ref() != Some(handle)) {
                return Err("I was unable to confirm the list of accounts".into());
            }
            Ok(found)
        } => result,
    };
    if opened
        && !stop.is_cancelled()
        && config["close_app"] != false
        && assignment_scope(app, transport, &target.serial)
            .await
            .is_ok()
    {
        if let Err(error) = adb::run_as_user(
            Some(transport),
            &["shell", "am", "force-stop", package],
            Some(&scope_user),
        )
        .await
        {
            log::warn!("Account comparison: {error}");
        }
    }
    let _ = adb::run(
        Some(transport),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    transport: &str,
    mut config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    let platform: Platform = serde_json::from_value(config["platform"].clone()).map_err(err)?;
    if !crate::feed::api::supported_platforms().contains(&platform.name()) {
        return Err("Platform unavailable".into());
    }
    let session = activity::session_key()?;
    let serial = library(app.clone(), move |lib| {
        lib.db
            .query_row("SELECT serial FROM warmup_tasks WHERE id=?", [id], |row| {
                row.get::<_, String>(0)
            })
            .map_err(err)
    })
    .await?;
    let aliases = assignment::device_aliases(app).await;
    let serial = aliases.get(&serial).cloned().unwrap_or(serial);
    if config["match_physical"]
        .as_str()
        .is_some_and(|expected| expected != serial)
    {
        return Err("The physical purpose of the task has changed".into());
    }
    let configured = assignment_scope(app, transport, &serial).await?;
    if config.get("match_android_user").is_some()
        && config["match_android_user"].as_str() != configured.as_deref()
    {
        return Err("Android's working profile has changed. Create a new mapping.".into());
    }
    config["match_android_user"] = json!(configured);
    let user = match configured.as_deref() {
        Some(id) => parse_user(id)?,
        None => {
            parse_user(&adb::run(Some(transport), &["shell", "am", "get-current-user"]).await?)?
        }
    };
    if config["match_effective_user"]
        .as_u64()
        .is_some_and(|expected| expected != u64::from(user))
    {
        return Err("Android Profile Changed After Clone Disclosure".into());
    }
    config["match_effective_user"] = json!(user);
    let package = config["package"]
        .as_str()
        .filter(|package| !package.is_empty())
        .unwrap_or_else(|| platform.package());
    if !crate::custom_scripts::package_name(package) {
        return Err("Incorrect package name".into());
    }
    let target = Destination {
        serial,
        platform,
        package: package.into(),
    };
    let prefix = config["match_expand_prefix"]
        .as_str()
        .or_else(|| {
            (config.get("match_expand_prefix").is_none() && config["package"].is_null())
                .then(|| config["clone_package_prefix"].as_str())
                .flatten()
        })
        .unwrap_or("");
    if !prefix.is_empty() {
        let scoped_user = user.to_string();
        let output = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err("Comparison stopped".into()),
            result=adb::run_as_user(Some(transport), &["shell","pm","list","packages"],Some(&scoped_user)) => result?,
        };
        let packages = warmup::queue::clone_packages(&output, prefix)
            .filter(|package| {
                !config["official_packages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|official| official.as_str() == Some(*package))
            })
            .filter(|package| crate::custom_scripts::package_name(package))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let stop = stop.clone();
        return library(app.clone(), move |lib| {
            save_children(&mut lib.db, id, &session, &target, &config, packages, &stop)
        })
        .await;
    }
    let review = library(app.clone(), {
        let session = session.clone();
        let stop = stop.clone();
        move |lib| review::start(&mut lib.db, id, &session, &stop)
    })
    .await?;
    let evidence = scan(
        app,
        transport,
        &target,
        user,
        &config,
        review.is_some(),
        stop,
    )
    .await?;
    if assignment_scope(app, transport, &target.serial).await? != configured
        || (configured.is_none()
            && parse_user(&adb::run(Some(transport), &["shell", "am", "get-current-user"]).await?)?
                != user)
    {
        return Err("Android Profile Changed During Reading".into());
    }
    let stop = stop.clone();
    library(app.clone(), move |lib| {
        if let Some(review) = review {
            review::apply(
                &mut lib.db,
                id,
                &session,
                &review,
                &target,
                user,
                &evidence.handles,
                evidence.complete,
                &stop,
            )
        } else {
            review::stage(
                &mut lib.db,
                id,
                &session,
                target,
                user,
                evidence.handles,
                evidence.complete,
                &stop,
            )
        }
    })
    .await?;
    let _ = app.emit("reload_tasks", ());
    Ok(())
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    serial: String,
    package: Option<String>,
    prefix: String,
    user: Option<String>,
}

#[derive(Serialize)]
pub struct Preview {
    targets: Vec<Assignment>,
    issues: assignment::Created,
}

async fn plan(app: &AppHandle, mut context: assignment::Context) -> Result<Preview, String> {
    if !crate::feed::api::supported_platforms().contains(&context.platform.name()) {
        return Err("Platform unavailable".into());
    }
    context.multi = false;
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(app).await;
    let users = task_settings::work_users_snapshot(app)?;
    library(app.clone(), move |lib| {
        let (targets, mut issues) =
            assignment::scoped_targets(&lib.db, &mut context, &online, &aliases)?;
        let mut planned = Vec::new();
        for target in targets {
            if !physical(&target.serial) {
                issues.failed(&target.serial, "Hardware identifier not confirmed");
                continue;
            }
            let user =
                match assignment::scoped_android_user(&target.serial, &online, &aliases, &users) {
                    Ok(user) => user,
                    Err(error) => {
                        issues.failed(&target.serial, &error);
                        continue;
                    }
                };
            let prefix = if target.package.is_none() {
                context.prefix.clone()
            } else {
                String::new()
            };
            let package = if prefix.is_empty() {
                Some(
                    target
                        .package
                        .unwrap_or_else(|| context.platform.package().into()),
                )
            } else {
                None
            };
            planned.push(Assignment {
                serial: target.serial,
                package,
                prefix,
                user,
            });
        }
        Ok(Preview {
            targets: planned,
            issues,
        })
    })
    .await
}

fn context(serials: Vec<String>, platform: Platform, options: &Value) -> assignment::Context {
    let min = options["min_interval"].as_u64().unwrap_or(0);
    assignment::Context {
        platform,
        serials,
        packages: options["official_packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
        prefix: options["clone_package_prefix"]
            .as_str()
            .unwrap_or("")
            .trim()
            .into(),
        multi: false,
        start_at: None,
        min_interval: min,
        max_interval: options["max_interval"].as_u64().unwrap_or(0).max(min),
    }
}

#[tauri::command]
pub async fn preview_match_tasks(
    app: AppHandle,
    serials: Vec<String>,
    platform: Platform,
    options: Value,
) -> Result<Preview, String> {
    plan(&app, context(serials, platform, &options)).await
}

#[tauri::command]
pub async fn create_match_tasks(
    app: AppHandle,
    serials: Vec<String>,
    platform: Platform,
    options: Value,
    expected: Option<Vec<Assignment>>,
) -> Result<assignment::Created, String> {
    let ctx = context(serials, platform, &options);
    let mut config = task_options(&options)?;
    let Preview {
        targets,
        issues: mut created,
    } = plan(&app, context(ctx.serials.clone(), platform, &options)).await?;
    if expected.is_some_and(|previous| previous != targets) {
        return Err("Appointments have changed.".into());
    }
    config["script"] = json!("match_accounts");
    config["platform"] = json!(platform);
    config["selectedPlatform"] = json!(platform);
    config["official_packages"] = json!(ctx.packages);
    config["clone_package_prefix"] = json!(ctx.prefix);
    config["enable_multi_account"] = json!(false);
    config["min_interval"] = json!(ctx.min_interval);
    config["max_interval"] = json!(ctx.max_interval);
    library(app, move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let mut due = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_secs()
            / 60
            * 60;
        for target in targets {
            config["package"] = json!(target.package);
            config["match_expand_prefix"] = json!(target.prefix);
            config["match_android_user"] = json!(target.user);
            config["match_physical"] = json!(target.serial);
            let serialized = config.to_string();
            created.insert(&lib.db, &target.serial, &serialized, due, |db, id| {
                db.execute(
                    "INSERT INTO api_task_params(task_id,script_config) VALUES(?1,?2)",
                    params![id, serialized],
                )
                .map(|_| ())
                .map_err(err)
            });
            due += 60 * warmup::choose(ctx.min_interval, ctx.max_interval);
        }
        Ok(created)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(
        db: &mut Connection,
        platform: Platform,
        package: &str,
    ) -> (i64, String, Destination) {
        crate::accounts::migrate(db).unwrap();
        warmup::queue::initialize(db).unwrap();
        let target = Destination {
            serial: "hardware".into(),
            platform,
            package: package.into(),
        };
        db.execute(
            "INSERT INTO warmup_tasks(serial,config,due,state) VALUES(?1,?2,0,'running')",
            params![
                target.serial,
                json!({"script":"match_accounts","platform":platform.name(),"package":package})
                    .to_string()
            ],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        let session = db
            .query_row(
                "SELECT token FROM activity_session WHERE task=?",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        (id, session, target)
    }

    fn handles(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|h| h.to_string()).collect()
    }

    #[test]
    fn foreground_checks_the_top_activity_and_android_user() {
        let output="topResumedActivity=ActivityRecord{123 u10 com.instagram.android/.Main t1}\nmResumedActivity=ActivityRecord{98 u0 wrong/.Main t2}";
        assert!(foreground_matches(output, "com.instagram.android", 10));
        assert!(!foreground_matches(output, "com.instagram.android", 0));
        assert!(!foreground_matches(output, "wrong", 0));
        assert!(!foreground_matches(
            "topResumedActivity=ActivityRecord{123 u10 com.instagram.android.evil/.Main t1}",
            "com.instagram.android",
            10
        ));
    }

    #[test]
    fn preview_confirmation_updates_selected_rows_without_touching_other_platforms() {
        let mut db = Connection::open_in_memory().unwrap();
        let (id, session, destination) =
            fixture(&mut db, Platform::Instagram, "com.instagram.android");
        let stop = CancellationToken::new();
        db.execute_batch("INSERT INTO account(id,email,pwd,username,platform,device,packagename)
            VALUES(11,'user@example.test','fixture-pass','alias_owner','instagram','past','old.package'),
                  (12,'','','alias_name','threads','past_threads',NULL),
                  (13,'','','different','instagram','hardware','com.instagram.android');
            INSERT INTO account_extra_usernames VALUES(11,'alias_name');").unwrap();
        let found = handles(&["alias_name", "unknown"]);
        review::stage(
            &mut db,
            id,
            &session,
            destination.clone(),
            10,
            found.clone(),
            false,
            &stop,
        )
        .unwrap();
        let value: String = db
            .query_row("SELECT device FROM account WHERE id=11", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(value, "past");
        let saved = review::get(&db, id).unwrap().unwrap();
        let token = serde_json::to_value(saved).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(review::request(&mut db, id, "unrelated", handles(&["alias_name"])).is_err());
        review::request(&mut db, id, &token, handles(&["alias_name", "unknown"])).unwrap();
        assert!(review::request(&mut db, id, &token, handles(&["alias_name"])).is_err());
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [id])
            .unwrap();
        let apply = review::start(&mut db, id, &session, &stop)
            .unwrap()
            .unwrap();
        assert!(review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            12,
            &found,
            false,
            &stop
        )
        .is_err());
        assert!(review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            10,
            &handles(&["unknown"]),
            false,
            &stop
        )
        .is_err());
        review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            10,
            &found,
            false,
            &stop,
        )
        .unwrap();
        let scoped:Vec<(String, String, i64)>=db.prepare("SELECT a.username,b.serial,b.android_user FROM account a JOIN account_match_binding b ON a.id=b.account ORDER BY a.id").unwrap()
            .query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(
            scoped,
            [
                ("alias_owner".into(), "hardware".into(), 10),
                ("unknown".into(), "hardware".into(), 10)
            ]
        );
        let unchanged: Vec<String> = db
            .prepare("SELECT device FROM account WHERE id IN (12,13) ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(unchanged, ["past_threads", "hardware"]);
        assert!(review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            10,
            &found,
            false,
            &stop
        )
        .is_err());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM activity_log WHERE task_id=? AND status='success'",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
    }

    #[test]
    fn stale_database_cancellation_and_duplicate_handles_protect_bindings() {
        let mut db = Connection::open_in_memory().unwrap();
        let (id, session, destination) =
            fixture(&mut db, Platform::Threads, "com.instagram.barcelona");
        let stop = CancellationToken::new();
        db.execute_batch("INSERT INTO account(id,email,pwd,username,platform,device)
            VALUES(11,'','','seen','threads','past'),(12,'','','DUP','threads',NULL),(13,'','','dup','threads',NULL);").unwrap();
        let found = handles(&["seen", "dup"]);
        review::stage(
            &mut db,
            id,
            &session,
            destination.clone(),
            0,
            found.clone(),
            true,
            &stop,
        )
        .unwrap();
        let saved = serde_json::to_value(review::get(&db, id).unwrap().unwrap()).unwrap();
        let token = saved["token"].as_str().unwrap();
        assert!(review::request(&mut db, id, token, handles(&["dup"])).is_err());
        review::request(&mut db, id, token, handles(&["seen"])).unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [id])
            .unwrap();
        let apply = review::start(&mut db, id, &session, &stop)
            .unwrap()
            .unwrap();
        db.execute("UPDATE account SET device='changed' WHERE id=11", [])
            .unwrap();
        assert!(review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            0,
            &found,
            true,
            &stop
        )
        .is_err());
        db.execute("UPDATE account SET device='past' WHERE id=11", [])
            .unwrap();
        stop.cancel();
        assert!(review::apply(
            &mut db,
            id,
            &session,
            &apply,
            &destination,
            0,
            &found,
            true,
            &stop
        )
        .is_err());
        db.execute("UPDATE warmup_tasks SET state='cancelled' WHERE id=?", [id])
            .unwrap();
        assert!(review::request(&mut db, id, token, handles(&["seen"])).is_err());
    }
    #[test]
    fn only_a_complete_observation_can_propose_sign_out_in_the_same_android_profile() {
        let mut db = Connection::open_in_memory().unwrap();
        let (task, session, target) =
            fixture(&mut db, Platform::Instagram, "com.instagram.android");
        db.execute_batch(
            "INSERT INTO account(id,email,pwd,username,device,packagename,platform,logined)
            VALUES (41,'','','missing','hardware','com.instagram.android','instagram',1),
                   (42,'','','elsewhere','hardware','com.instagram.android','instagram',1),
                   (43,'','','old_scope','hardware','com.instagram.android','instagram',1);
            INSERT INTO account_match_binding VALUES (41,'hardware','com.instagram.android',10),
                (42,'hardware','com.instagram.android',11);",
        )
        .unwrap();
        let stop = CancellationToken::new();
        let names = handles(&["seen"]);
        review::stage(
            &mut db,
            task,
            &session,
            target.clone(),
            10,
            names.clone(),
            false,
            &stop,
        )
        .unwrap();
        let incomplete = serde_json::to_value(review::get(&db, task).unwrap().unwrap()).unwrap();
        assert_eq!(
            incomplete["payload"]["proposals"].as_array().unwrap().len(),
            1
        );
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [task])
            .unwrap();
        assert!(review::start(&mut db, task, &session, &stop)
            .unwrap()
            .is_none());
        review::stage(
            &mut db,
            task,
            &session,
            target.clone(),
            10,
            names.clone(),
            true,
            &stop,
        )
        .unwrap();
        let complete = serde_json::to_value(review::get(&db, task).unwrap().unwrap()).unwrap();
        assert_eq!(complete["payload"]["proposals"][0]["action"], "signed_out");
        assert_eq!(
            complete["payload"]["proposals"].as_array().unwrap().len(),
            2
        );
        review::request(
            &mut db,
            task,
            complete["token"].as_str().unwrap(),
            handles(&["missing"]),
        )
        .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [task])
            .unwrap();
        let approved = review::start(&mut db, task, &session, &stop)
            .unwrap()
            .unwrap();
        review::apply(
            &mut db, task, &session, &approved, &target, 10, &names, true, &stop,
        )
        .unwrap();
        let statuses: Vec<i64> = db
            .prepare("SELECT logined FROM account ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(statuses, [0, 1, 1]);
        assert_eq!(
            db.query_row(
                "SELECT android_user FROM account_match_binding WHERE account=41",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            10
        );
    }

    #[tokio::test]
    async fn android_scan_only_accepts_complete_rpc_frames() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["package"], "com.fixture.threads");
            assert_eq!(request["android_user"], 10);
            assert_eq!(request["keep_app_open"], true);
            writer
                .write_all(b"{\"event\":\"match_accounts_continue\"}\n")
                .await
                .unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("ok"));
            writer
                .write_all(b"{\"result\":{\"handles\":[\"a\",\"b\"],\"complete\":true}}\n")
                .await
                .unwrap();
        });
        let target = Destination {
            serial: "fixture".into(),
            platform: Platform::Threads,
            package: "com.fixture.threads".into(),
        };
        let result = android_scan(port, &target, 10, true).await.unwrap();
        assert_eq!(result.handles, handles(&["a", "b"]));
        assert!(result.complete);
        fake.await.unwrap();
    }
    #[test]
    fn clone_expansion_retains_successes_and_does_not_repeat_children() {
        for failure in ["FAIL", "ROLLBACK"] {
            let mut db = Connection::open_in_memory().unwrap();
            let (id, session, target) =
                fixture(&mut db, Platform::Instagram, "com.instagram.android");
            db.execute_batch(&format!(
                "CREATE TRIGGER bad_clone BEFORE INSERT ON warmup_tasks
              WHEN json_extract(NEW.config,'$.package')='fixture.b'
              BEGIN SELECT RAISE({failure},'fixture b'); END;"
            ))
            .unwrap();
            let packages = handles(&["fixture.a", "fixture.b", "fixture.c"]);
            let stop = CancellationToken::new();
            let config =
                json!({"script":"match_accounts","platform":"instagram","match_effective_user":10});
            for _ in 0..2 {
                save_children(
                    &mut db,
                    id,
                    &session,
                    &target,
                    &config,
                    packages.clone(),
                    &stop,
                )
                .unwrap();
                let children:Vec<(String,u32)>=db.prepare("SELECT package,json_extract(config,'$.match_effective_user')
                    FROM account_match_child m JOIN warmup_tasks t ON t.id=m.child ORDER BY package").unwrap()
                    .query_map([],|row|Ok((row.get(0)?,row.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
                assert_eq!(
                    children,
                    [("fixture.a".into(), 10), ("fixture.c".into(), 10)]
                );
                let state: String = db
                    .query_row("SELECT state FROM warmup_tasks WHERE id=?", [id], |row| {
                        row.get(0)
                    })
                    .unwrap();
                assert_eq!(state, "completed");
                db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?", [id])
                    .unwrap();
            }
        }
    }
}
