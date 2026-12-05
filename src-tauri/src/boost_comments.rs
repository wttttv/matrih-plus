pub(crate) mod ledger;
pub(crate) mod links;

use crate::{
    activity, adb,
    feed::Hook,
    materials::library,
    warmup::{self, assignment, Platform},
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

const SCRIPT: &str = "boost_comment";
const CLONES: &str = "expand_boost_comment_prefix";

fn error(value: impl std::fmt::Display) -> String {
    value.to_string()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    target_comment_urls: String,
    enable_like_comment: bool,
    enable_reply_comment: bool,
    reply_contents: String,
    insert_emoji: bool,
    reply_order: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            target_comment_urls: String::new(),
            enable_like_comment: false,
            enable_reply_comment: false,
            reply_contents: "Great point!\nI agree!\nThanks for sharing!".into(),
            insert_emoji: false,
            reply_order: "random".into(),
        }
    }
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.target_comment_urls.trim().is_empty() {
            return Err("Add at least one link".into());
        }
        if !self.enable_like_comment && !self.enable_reply_comment {
            return Err("Choose a like or an answer".into());
        }
        if self.enable_reply_comment && self.reply_contents.trim().is_empty() {
            return Err("Enter at least one answer option".into());
        }
        if !matches!(self.reply_order.as_str(), "random" | "sequential") {
            return Err("Select the order of answers".into());
        }
        Ok(())
    }
}
pub(crate) fn field(key: &str) -> bool {
    matches!(
        key,
        "target_comment_urls"
            | "enable_like_comment"
            | "enable_reply_comment"
            | "reply_contents"
            | "insert_emoji"
            | "reply_order"
    )
}
fn require_platform(platform: Platform) -> Result<(), String> {
    if !crate::feed::api::supported_platforms().contains(&platform.name()) {
        return Err("Selected platform not available".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_boost_comment_assignment(
    app: AppHandle,
    mut context: assignment::Context,
    fixed_username: Option<String>,
) -> Result<Value, String> {
    require_platform(context.platform)?;
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    library(app, move |lib| {
        let (targets, issues) = assignment::scoped_targets_for_username(
            &lib.db,
            &mut context,
            &online,
            &aliases,
            fixed_username.as_deref(),
        )?;
        Ok(json!({"targets":targets,"issues":issues,"android_users":users}))
    })
    .await
}

#[tauri::command]
pub async fn create_boost_comment_assignment(
    app: AppHandle,
    mut context: assignment::Context,
    options: Map<String, Value>,
    settings: Settings,
    fixed_username: Option<String>,
    expected: Vec<assignment::Target>,
    expected_android_users: HashMap<String, Option<String>>,
) -> Result<assignment::Created, String> {
    require_platform(context.platform)?;
    settings.validate()?;
    let hook: Hook = serde_json::from_value(json!(options)).map_err(error)?;
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    library(app, move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let (targets, mut created) = assignment::scoped_targets_for_username(&lib.db,&mut context,&online,&aliases,fixed_username.as_deref())?;
        if targets.iter().any(|target| !expected.contains(target) ||
            users.get(&target.serial) != expected_android_users.get(&target.serial)) {
            return Err("The assignment has changed. Check the preview again.".into());
        }
        let mut due = SystemTime::now().duration_since(UNIX_EPOCH).map_err(error)?.as_secs() / 60 * 60;
        for (index, target) in targets.into_iter().enumerate() {
            let mut config = serde_json::to_value(&settings).map_err(error)?;
            config.as_object_mut().unwrap().extend(json!({
                "script": SCRIPT, "platform": context.platform, "selectedPlatform": context.platform,
                "source":"ui", "package":target.package.as_deref().unwrap_or(context.platform.package()),
                "username":target.username, "boost_android_user":users.get(&target.serial).and_then(|u|u.as_deref()),
                "enable_multi_account":context.multi, "official_packages":context.packages,
                "clone_package_prefix":context.prefix,
                "min_interval":context.min_interval, "max_interval":context.max_interval, "job_count":index,
                "switch_account_method":options["switch_account_method"],
                "close_app":options["close_app"]!=false,"rotate_proxy":hook.rotate_proxy,
                "before_task_custom_script_id":hook.before_task_custom_script_id,
                "before_task_wait_secs":hook.before_task_wait_secs.min(600),
                "before_task_continue_on_error":hook.before_task_continue_on_error,
            }).as_object().unwrap().clone());
            if target.package.is_none() && !context.prefix.is_empty() {
                config[CLONES] = json!(context.prefix);
            }
            created.insert(&lib.db, &target.serial, &config.to_string(), due, |_,_| Ok(()));
            due += 60 * warmup::choose(context.min_interval, context.max_interval);
        }
        Ok(created)
    }).await
}

pub(crate) fn expanding(config: &Value) -> bool {
    config[CLONES]
        .as_str()
        .is_some_and(|value| !value.is_empty())
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    mut config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    let platform: Platform = serde_json::from_value(config["platform"].clone()).map_err(error)?;
    require_platform(platform)?;
    if config.get("target_comment_urls").is_none() {
        let legacy = crate::task_settings::load_boost_comment_settings(app.clone())?;
        let mut combined = legacy;
        combined.extend(config.as_object().unwrap().clone());
        config = Value::Object(combined);
    }
    let settings: Settings = serde_json::from_value(config.clone()).map_err(error)?;
    settings.validate()?;
    let session = activity::session_key()?;
    let user = match config.get("boost_android_user") {
        Some(Value::Null) => None,
        Some(Value::String(value))
            if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(value.clone())
        }
        None if config["source"] != "ui" => {
            let aliases = assignment::device_aliases(app).await;
            let configured = crate::task_settings::work_users_snapshot(app)?;
            let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
            assignment::scoped_android_user(
                aliases.get(serial).map_or(serial, String::as_str),
                &online,
                &aliases,
                &configured,
            )?
        }
        _ => return Err("Could not determine the working profile of Android".into()),
    };
    let work_user = user.as_deref();
    if let Some(prefix) = config
        .as_object_mut()
        .unwrap()
        .remove(CLONES)
        .and_then(|v| v.as_str().map(str::to_owned))
    {
        if config["enable_multi_account"] == true {
            return Err("For assignment by accounts, a tied package is required".into());
        }
        let listing = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            result=adb::run_as_user(Some(serial),&["shell","pm","list","packages"], work_user)=>result?,
        };
        let packages = warmup::queue::clone_packages(&listing, &prefix)
            .filter(|package| {
                !config["official_packages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|explicit| explicit.as_str() == Some(*package))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        config["boost_android_user"] = json!(work_user);
        let stop = stop.clone();
        return library(app.clone(), move |lib| {
            ledger::expand(&mut lib.db, id, &session, &config, &packages, &stop)
        })
        .await;
    }
    let package = config["package"]
        .as_str()
        .unwrap_or_else(|| platform.package());
    if !crate::custom_scripts::package_name(package) {
        return Err("Incorrect package name".into());
    }
    let username = config["username"]
        .as_str()
        .and_then(assignment::normalized_handle);
    if (config["enable_multi_account"] == true || config["username"].is_string())
        && username.is_none()
    {
        return Err("No confirmed assigned account".into());
    }
    let hook: Hook = serde_json::from_value(config.clone()).map_err(error)?;
    if hook.rotate_proxy {
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            result=crate::feed::rotation::before(app, serial, username.as_deref())=>result?,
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
    let db = app
        .path()
        .app_data_dir()
        .map_err(error)?
        .join("materials.sqlite3");
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect agent port")?;
    let result = tokio::select! {
        biased;
        _ = stop.cancelled() => Ok(()),
        result=async {
            if warmup::rpc_with_timeout(port, json!({"action":"boost_comment_version"}), 6).await? != 7 {
                return Err("Update Android Agent for Action with Comments".into());
            }
            let method = config["switch_account_method"].as_str().unwrap_or("profile");
            warmup::hooks::before_script(port,app,serial,package,platform.name(),username.as_deref(),
                hook.before_task_custom_script_id,hook.before_task_wait_secs,hook.before_task_continue_on_error).await?;
            if platform == Platform::Instagram {
                if work_user.is_some() {
                    let component = format!("{package}/com.instagram.mainactivity.LauncherActivity");
                    let output = adb::run_as_user(Some(serial), &["shell","am","start","-n",&component],work_user).await?;
                    if output.contains("Error") || output.contains("Exception") {
                        return Err("Instagram's work profile is not open".into());
                    }
                }
                warmup::prepare_instagram_for_user(serial,port,package,0,"",username.as_deref(),method,false,work_user).await?;
            } else {
                warmup::threads::prepare_for_user(serial,port,package,0,"",username.as_deref(),method,work_user).await?;
            }
            let request = json!({"action":"boost_comment_owner","platform":platform,"package":package});
            let response=warmup::rpc_with_timeout(port,request,36).await?;
            let owner=response.as_str().and_then(assignment::normalized_handle)
                .ok_or("Cannot confirm an active account")?;
            if username.as_deref().is_some_and(|expected|expected!=owner) {
                return Err("Open an account other than the one assigned".into());
            }
            run_links(port,db,id,&session,serial,package,platform,work_user,Some(&owner),&settings,config["job_count"].as_u64().unwrap_or_default()).await
        } => result,
    };
    if !stop.is_cancelled() && config["close_app"] != false {
        let closed = if platform == Platform::Instagram {
            warmup::close::instagram_for_user(serial, package, work_user).await
        } else {
            adb::run_as_user(
                Some(serial),
                &["shell", "am", "force-stop", package],
                work_user,
            )
            .await
            .map(|_| ())
        };
        if let Err(detail) = closed {
            log::warn!("Failed to close {}: {detail}", platform.name());
        }
    }
    let _ = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

async fn database<T: Send + 'static>(
    path: PathBuf,
    run: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut db = Connection::open(path).map_err(error)?;
        db.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(error)?;
        run(&mut db)
    })
    .await
    .map_err(error)?
}

async fn task_log(db: &PathBuf, id: i64, session: &str, message: String) -> Result<(), String> {
    let key = session.to_owned();
    database(db.clone(), move |db| {
        if activity::task_message(db, id, &key, &message)? == 0 {
            return Err("Task closed".into());
        }
        Ok(())
    })
    .await
}

async fn run_links(
    port: u16,
    db: PathBuf,
    id: i64,
    session: &str,
    serial: &str,
    package: &str,
    platform: Platform,
    user: Option<&str>,
    owner: Option<&str>,
    settings: &Settings,
    start: u64,
) -> Result<(), String> {
    let active_owner = owner
        .and_then(assignment::normalized_handle)
        .ok_or("Cannot confirm an active account")?;
    let key = session.to_owned();
    let scope_owner = active_owner.clone();
    let scope_package = package.to_owned();
    let scope_user = user.map(str::to_owned);
    database(db.clone(), move |db| {
        ledger::bind_scope(
            db,
            id,
            &key,
            &scope_owner,
            &scope_package,
            scope_user.as_deref(),
        )
    })
    .await?;
    let replies: Vec<_> = settings
        .reply_contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let mut seen = HashSet::new();
    let mut first = true;
    let mut rejected = 0;
    for (index, raw) in settings
        .target_comment_urls
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .enumerate()
    {
        let number = index + 1;
        let link = match links::parse(raw, platform) {
            Ok(link) => link,
            Err(reason) => {
                rejected += 1;
                task_log(&db, id, session, format!("Reference {number} · {reason}")).await?;
                if platform == Platform::Threads {
                    return Err(format!("Reference {number} · {reason}"));
                }
                continue;
            }
        };
        if !seen.insert((link.post.clone(), link.comment.clone())) {
            task_log(
                &db,
                id,
                session,
                format!("Link {number} · Repeat the goal is missed"),
            )
            .await?;
            continue;
        }
        let post = link.post.clone();
        let previous = database(db.clone(), move |db| {
            ledger::resume(db, id, number as i64, &post)
        })
        .await?;
        if link
            .comment
            .as_ref()
            .zip(previous.comment.as_ref())
            .is_some_and(|(a, b)| a != b)
        {
            return Err(format!(
                "Link {number} · Comment address differs from previous attempt"
            ));
        }
        let like = settings.enable_like_comment && !previous.liked;
        let send_reply = settings.enable_reply_comment && !previous.replied;
        if !like && !send_reply {
            task_log(
                &db,
                id,
                session,
                format!("Link {number} · Actions already confirmed"),
            )
            .await?;
            continue;
        }
        if !first {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        first = false;
        task_log(&db, id, session, format!("Reference {number} · {}", link.url)).await?;
        // The URL is rebuilt from allow-listed tokens and quoted for the remote shell.
        let quoted = format!("'{}'", link.url);
        let opened = adb::run_as_user(
            Some(serial),
            &[
                "shell",
                "am",
                "start",
                "-W",
                "-a",
                "android.intent.action.VIEW",
                "-d",
                &quoted,
                "-p",
                package,
            ],
            user,
        )
        .await;
        if opened.as_ref().is_err()
            || opened
                .as_ref()
                .is_ok_and(|out| out.contains("Error") || out.contains("Exception"))
        {
            rejected += 1;
            task_log(
                &db,
                id,
                session,
                format!("Link {number} · Application did not open the link"),
            )
            .await?;
            if platform == Platform::Threads {
                return Err(format!("Link {number} · Application did not open the link"));
            }
            continue;
        }
        let reply = send_reply.then(|| {
            let choice = if settings.reply_order == "sequential" {
                let offset = if platform == Platform::Threads {
                    index as u64
                } else {
                    0
                };
                (start.wrapping_add(offset) % replies.len() as u64) as usize
            } else {
                warmup::choose(0, replies.len() as u64 - 1) as usize
            };
            let reply = replies[choice].replace("###", "\n");
            if settings.insert_emoji {
                warmup::text::with_emoji(&reply)
            } else {
                reply
            }
        });
        if reply.as_ref().is_some_and(|text| text.len() > 4000) {
            rejected += 1;
            task_log(
                &db,
                id,
                session,
                format!("Reference {number} · The answer is too long"),
            )
            .await?;
            if platform == Platform::Threads {
                return Err(format!("Reference {number} · The answer is too long"));
            }
            continue;
        }
        let request = json!({"action":"boost_comment","platform":platform,"package":package,
             "post":link.post,"comment":previous.comment.or(link.comment),"like":like,"reply":reply,"owner":active_owner});
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(48),
            exchange(port, &request, &db, id, session, number),
        )
        .await;
        let failure = match result {
            Ok(Ok(true)) => continue,
            Ok(Ok(false)) => format!("Link {number} · Not all actions are performed"),
            Ok(Err(detail)) => detail,
            Err(_) => format!("Link {number} · End of waiting period for the result"),
        };
        rejected += 1;
        let held = database(db.clone(), move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM comment_action WHERE task=? AND outcome='armed')",
                [id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(error)
        })
        .await?;
        if held || platform == Platform::Threads {
            return Err(failure);
        }
        task_log(&db, id, session, failure).await?;
    }
    if rejected > 0 {
        return Err(format!(
            "Link with omission or error: {rejected}. Details in the journal."
        ));
    }
    Ok(())
}

async fn exchange(
    port: u16,
    request: &Value,
    db: &PathBuf,
    id: i64,
    session: &str,
    number: usize,
) -> Result<bool, String> {
    let socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(error)?;
    let (reader, mut writer) = socket.into_split();
    writer
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(error)?;
    let mut reader = BufReader::new(reader);
    let mut outstanding = None::<(String, usize)>;
    let required = [request["like"] == true, request["reply"].is_string()];
    let mut completed = [None, None];
    let mut held = false;
    let mut bound_comment = request["comment"].as_str().map(str::to_owned);
    loop {
        let mut frame = Vec::new();
        (&mut reader)
            .take(8192)
            .read_until(b'\n', &mut frame)
            .await
            .map_err(error)?;
        if frame.last() != Some(&b'\n') {
            return Err(format!("Link {number} · Android Response Lost"));
        }
        let event: Value = serde_json::from_slice(&frame).map_err(error)?;
        let key = session.to_owned();
        let reply = match event["event"].as_str() {
            Some("comment_action_target")
                if outstanding.is_none() && !held && completed == [None, None] =>
            {
                let comment = event["comment"]
                    .as_str()
                    .filter(|id| links::identifier(id))
                    .ok_or("No proof of comment ID")?;
                if event["post"] != request["post"]
                    || bound_comment.as_deref().is_some_and(|id| id != comment)
                {
                    return Err("Android has another comment".into());
                }
                let post = request["post"].as_str().ok_or("No publication")?.to_owned();
                let comment = comment.to_owned();
                bound_comment = Some(comment.clone());
                database(db.clone(), move |db| {
                    ledger::bind(db, id, &key, number as i64, &post, &comment, false)
                })
                .await?;
                "ok".into()
            }
            Some("comment_action_permit") if outstanding.is_none() && !held => {
                let (action, operation) = match event["operation"].as_str() {
                    Some("like") => ("like", 0),
                    Some("reply") => ("reply", 1),
                    _ => return Err("No action".into()),
                };
                if !required[operation]
                    || completed[operation].is_some()
                    || (operation == 1 && required[0] && completed[0].is_none())
                {
                    return Err("Android Requests Repeated or Unplanned Action".into());
                }
                let comment = event["comment"]
                    .as_str()
                    .filter(|c| links::identifier(c))
                    .ok_or("No proof of comment ID")?
                    .to_owned();
                let post = request["post"].as_str().ok_or("No publication")?.to_owned();
                if event["post"] != post || bound_comment.as_deref().is_some_and(|id| id != comment)
                {
                    return Err("Android has requested an effect beyond its destination".into());
                }
                bound_comment = Some(comment.clone());
                let permit = database(db.clone(), move |db| {
                    ledger::arm(db, id, &key, number as i64, &post, &comment, &action)
                })
                .await?;
                if let Some(permit) = permit {
                    outstanding = Some((permit.clone(), operation));
                    permit
                } else {
                    completed[operation] = Some(true);
                    "duplicate".into()
                }
            }
            Some("comment_action_result")
                if outstanding
                    .as_ref()
                    .is_some_and(|(token, _)| event["permit"] == token.as_str()) =>
            {
                let outcome = event["outcome"]
                    .as_str()
                    .ok_or("There's no outcome")?
                    .to_owned();
                held = outcome == "uncertain";
                let (permit, operation) = outstanding.take().unwrap();
                completed[operation] = Some(outcome == "confirmed");
                database(db.clone(), move |db| {
                    ledger::finish(db, id, &key, &permit, &outcome)
                })
                .await?;
                "ok".into()
            }
            Some("comment_action_note") if outstanding.is_none() && !held => {
                let code = event["code"].as_str().ok_or("No result code")?;
                let label = match code {
                    "no_target" if completed == [None, None] => {
                        for position in 0..required.len() {
                            if required[position] {
                                completed[position] = Some(false);
                            }
                        }
                        "Targeted comment not confirmed"
                    }
                    "already_liked" if required[0] && completed[0].is_none() => {
                        let post = request["post"].as_str().ok_or("No publication")?.to_owned();
                        let comment = bound_comment
                            .clone()
                            .ok_or("No proof of comment ID")?;
                        database(db.clone(), move |db| {
                            ledger::bind(db, id, &key, number as i64, &post, &comment, true)
                        })
                        .await?;
                        completed[0] = Some(true);
                        "Like's already set"
                    }
                    "no_like" if required[0] && completed[0].is_none() => {
                        completed[0] = Some(false);
                        "The control button of the like was not found"
                    }
                    "reply_skipped_after_like"
                        if required[1] && completed[0] == Some(false) && completed[1].is_none() =>
                    {
                        completed[1] = Some(false);
                        "Response missed after likes error"
                    }
                    "no_reply" if required[1] && completed[1].is_none() => {
                        completed[1] = Some(false);
                        "Related response editor not confirmed"
                    }
                    "duplicate" if completed.contains(&Some(true)) => "Repeated action missed",
                    _ => return Err("Unknown result of Android".into()),
                };
                task_log(db, id, session, format!("Reference {number} · {label}")).await?;
                "ok".into()
            }
            None if outstanding.is_none() => {
                if let Some(message) = event["error"].as_str() {
                    return Err(message.into());
                }
                let all_reported = required
                    .iter()
                    .zip(completed)
                    .all(|(needed, result)| !needed || result.is_some());
                let all_confirmed = required
                    .iter()
                    .zip(completed)
                    .all(|(needed, result)| !needed || result == Some(true));
                return match event["result"].as_str() {
                    Some("complete") if !held && all_confirmed => Ok(true),
                    Some("skipped") if !held && all_reported && !all_confirmed => Ok(false),
                    Some("uncertain") if held => {
                        Err(format!("Link {number} · Action not confirmed"))
                    }
                    _ => Err("The Wrong Android Outcome".into()),
                };
            }
            _ => return Err("Android's Incorrect Event".into()),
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
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn loopback_loss_preserves_the_liked_comment_and_holds_the_reply() {
        let path = std::env::temp_dir().join(format!(
            "matrih-boost-wire-{}.sqlite3",
            uuid::Uuid::new_v4()
        ));
        let db = Connection::open(&path).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(1,'ABC','{\"script\":\"boost_comment\"}',0,'running')",[]).unwrap();
        db.execute(
            "UPDATE activity_session SET token='session' WHERE task=1",
            [],
        )
        .unwrap();
        drop(db);
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let child = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["comment"], "42");
            let same_target = |op| json!({"event":"comment_action_permit","post":"PostA","comment":"42","operation":op});
            writer
                .write_all(format!("{}\n", same_target("like")).as_bytes())
                .await
                .unwrap();
            let permit = lines.next_line().await.unwrap().unwrap();
            assert!(uuid::Uuid::parse_str(&permit).is_ok());
            let done =
                json!({"event":"comment_action_result","permit":permit,"outcome":"confirmed"});
            writer
                .write_all(format!("{done}\n").as_bytes())
                .await
                .unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("ok"));
            writer
                .write_all(format!("{}\n", same_target("reply")).as_bytes())
                .await
                .unwrap();
            let permit = lines.next_line().await.unwrap().unwrap();
            assert!(uuid::Uuid::parse_str(&permit).is_ok());
            // Transport loss after the durable permit may have followed the tap.
        });
        let request = json!({"post":"PostA","comment":"42","like":true,"reply":"Answer"});
        assert!(exchange(port, &request, &path, 1, "session", 1)
            .await
            .is_err());
        child.await.unwrap();
        let mut db = Connection::open(&path).unwrap();
        ledger::recover(&mut db, &[]).unwrap();
        let statuses:(String,String,String)=db.query_row(
            "SELECT state,(SELECT outcome FROM comment_action WHERE operation='like'),
                (SELECT outcome FROM comment_action WHERE operation='reply') FROM warmup_tasks WHERE id=1",
            [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).unwrap();
        assert_eq!(
            statuses,
            ("uncertain".into(), "confirmed".into(), "armed".into())
        );
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
