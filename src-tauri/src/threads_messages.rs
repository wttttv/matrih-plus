use crate::{
    activity, adb,
    feed::Hook,
    materials::library,
    task_settings,
    warmup::{self, assignment, Platform},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

pub(crate) mod ledger;
const SCRIPT: &str = "message";
const EXPAND: &str = "expand_threads_message_prefix";

pub(crate) fn restore_snapshot(config: &mut Value, snapshot: serde_json::Map<String, Value>) {
    if !matches!(config["source"].as_str(), Some("api" | "mcp")) {
        return;
    }
    for (key, value) in snapshot {
        if matches!(
            key.as_str(),
            "target_users" | "target_user" | "target_username" | "target_username_path" | "message_content" | "message_contents"
        ) && config.get(&key).is_none()
            && (key != "target_users" || config.get("dm_batch").is_none())
        {
            config[key] = value;
        }
    }
}

fn error(value: impl std::fmt::Display) -> String {
    value.to_string()
}

#[derive(Serialize)]
pub(crate) struct Input {
    recipients: Vec<String>,
    duplicates: usize,
    invalid: Vec<String>,
    message: String,
    #[serde(skip)]
    file_groups: Option<Vec<Vec<String>>>,
}
impl Input {
    fn read(settings: &Value) -> Result<Self, String> {
        let file_groups =
            settings["recipient_file"] == true && settings["target_users"].is_string();
        let mut groups: Vec<Vec<&str>> = if file_groups {
            settings["target_users"]
                .as_str()
                .unwrap()
                .lines()
                .map(|line| line.split(',').collect())
                .collect()
        } else {
            match settings.get("target_users") {
                Some(Value::Array(entries)) => vec![entries
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .collect()],
                Some(Value::String(text)) => vec![text
                    .split([',', '\n'])
                    .filter(|value| !value.trim().is_empty())
                    .collect()],
                _ => vec![Vec::new()],
            }
        };
        if !file_groups && groups.iter().all(Vec::is_empty) {
            let fallback = settings["target_user"]
                .as_str()
                .or_else(|| settings["target_username"].as_str());
            groups = vec![fallback
                .into_iter()
                .flat_map(|text| text.split([',', '\n']))
                .collect()];
        }
        let mut recipients = Vec::new();
        let mut seen = HashSet::new();
        let mut invalid = Vec::new();
        let mut duplicates = 0;
        let mut normalized_groups = Vec::new();
        for raw_group in groups {
            let mut group = Vec::new();
            for raw in raw_group
                .into_iter()
                .map(str::trim)
                .filter(|raw| !raw.is_empty())
            {
                if let Some(handle) = assignment::normalized_handle(raw) {
                    if seen.insert(handle.clone()) {
                        recipients.push(handle.clone());
                        group.push(handle);
                    } else {
                        duplicates += 1;
                    }
                } else {
                    invalid.push(raw.to_owned());
                }
            }
            if !group.is_empty() {
                normalized_groups.push(group);
            }
        }
        if recipients.is_empty() {
            return Err(if invalid.is_empty() {
                "Identify the recipients".into()
            } else {
                format!("No valid recipient names: {}", invalid.join(", "))
            });
        }
        let message = settings
            .get("message_content")
            .or_else(|| settings.get("message_contents"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or("Enter the text of the message")?
            .to_owned();
        if serde_json::to_string(&message).map_err(error)?.len() > 30_000 {
            return Err("Text too long for an Android agent".into());
        }
        Ok(Self {
            recipients,
            duplicates,
            invalid,
            message,
            file_groups: file_groups.then_some(normalized_groups),
        })
    }

    fn assign(&self, targets: &[assignment::Target]) -> Vec<MessageAssignment> {
        let Some(groups) = self.file_groups.as_ref() else {
            return distribute(targets, &self.recipients);
        };
        if targets.is_empty() {
            return Vec::new();
        }
        let (quotient, remainder) = (groups.len() / targets.len(), groups.len() % targets.len());
        let mut groups = groups.iter().rev();
        let mut output = Vec::with_capacity(self.recipients.len());
        for (index, target) in targets.iter().enumerate() {
            let count = quotient + usize::from(index < remainder);
            for group in groups.by_ref().take(count) {
                output.extend(group.iter().map(|recipient| MessageAssignment {
                    target: target.clone(),
                    recipient: recipient.clone(),
                }));
            }
        }
        output
    }

    pub(crate) fn external(settings: &Value) -> Result<(), String> {
        Self::read_external(settings).map(|_| ())
    }

    fn read_external(settings: &Value) -> Result<Self, String> {
        if !settings.is_object() {
            return Err("script_config must be an object".into());
        }
        if settings
            .get("target_users")
            .is_some_and(|value| !value.is_null() && !value.is_array())
            || settings
                .get("target_user")
                .is_some_and(|value| !value.is_null() && !value.is_string())
        {
            return Err("Specify target_users as an array or target_user as a string".into());
        }
        if !settings["message_content"].is_string() {
            return Err("message_content: Please provide the text of the message".into());
        }
        Self::read(
            &json!({"target_users":settings["target_users"],"target_user":settings["target_user"],
            "message_content":settings["message_content"]}),
        )
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
pub struct MessageAssignment {
    #[serde(flatten)]
    pub(crate) target: assignment::Target,
    pub(crate) recipient: String,
}

pub(crate) fn distribute(
    targets: &[assignment::Target],
    recipients: &[String],
) -> Vec<MessageAssignment> {
    targets
        .iter()
        .cycle()
        .zip(recipients)
        .map(|(target, recipient)| MessageAssignment {
            target: target.clone(),
            recipient: recipient.clone(),
        })
        .collect()
}

pub(crate) fn external_assignments(
    settings: &Value,
    targets: &[assignment::Target],
) -> Result<Vec<MessageAssignment>, String> {
    let input = Input::read_external(settings)?;
    Ok(targets
        .iter()
        .flat_map(|target| {
            input
                .recipients
                .iter()
                .map(move |recipient| MessageAssignment {
                    target: target.clone(),
                    recipient: recipient.clone(),
                })
        })
        .collect())
}

fn require_threads(platform: Platform) -> Result<(), String> {
    if platform != Platform::Threads
        || !crate::feed::api::supported_platforms().contains(&"threads")
    {
        return Err("Personal posts on the list are available on Threads".into());
    }
    Ok(())
}

fn identified_devices(
    context: &assignment::Context,
    aliases: &HashMap<String, String>,
) -> Result<(), String> {
    if context.serials.iter().any(|serial| {
        let serial = serial.trim();
        (serial.contains(':') || serial.contains("._adb-"))
            && aliases.get(serial).is_none_or(|physical| {
                physical.is_empty() || physical.contains(':') || physical.contains("._adb-")
            })
    }) {
        return Err("Wait until the hardware device identifier is determined".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_threads_message(
    app: AppHandle,
    mut context: assignment::Context,
    settings: Value,
    fixed_username: Option<String>,
) -> Result<Value, String> {
    require_threads(context.platform)?;
    let input = Input::read(&settings)?;
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    identified_devices(&context, &aliases)?;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    library(app, move |lib| {
        let (targets, issues) = assignment::scoped_targets_for_username(
            &lib.db,
            &mut context,
            &online,
            &aliases,
            fixed_username.as_deref(),
        )?;
        let assignments = input.assign(&targets);
        let mut plan = serde_json::to_value(input).map_err(error)?;
        plan["targets"] = json!(assignments);
        plan["issues"] = json!(issues);
        plan["android_users"] = json!(users);
        Ok(plan)
    })
    .await
}

#[tauri::command]
pub async fn create_threads_message(
    app: AppHandle,
    mut context: assignment::Context,
    options: Map<String, Value>,
    settings: Value,
    fixed_username: Option<String>,
    expected: Vec<MessageAssignment>,
    expected_android_users: HashMap<String, Option<String>>,
) -> Result<assignment::Created, String> {
    require_threads(context.platform)?;
    let input = Input::read(&settings)?;
    let hook: Hook = serde_json::from_value(json!(options)).map_err(error)?;
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(&app).await;
    identified_devices(&context, &aliases)?;
    let users = assignment::android_users(&app, &context, &online, &aliases)?;
    library(app,move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let (targets,mut created)=assignment::scoped_targets_for_username(&lib.db,&mut context,&online,&aliases,fixed_username.as_deref())?;
        let assignments=input.assign(&targets);
        if assignments!=expected || assignments.iter().any(|assignment| users.get(&assignment.target.serial)!=expected_android_users.get(&assignment.target.serial)) {
            return Err("The assignments have changed. Check the preview again.".into());
        }
        let batch=uuid::Uuid::new_v4().to_string();
        let mut due=SystemTime::now().duration_since(UNIX_EPOCH).map_err(error)?.as_secs()/60*60;
        for MessageAssignment {target,recipient} in assignments {
            let mut config=json!({
                "script":SCRIPT,"platform":"threads","source":"ui","dm_batch":batch,
                "target_users":[recipient],"message_content":input.message,
                "package":target.package.as_deref().unwrap_or_else(||Platform::Threads.package()),
                "username":target.username,"dm_android_user":users.get(&target.serial).and_then(|u|u.as_deref()),
                "enable_multi_account":context.multi,"official_packages":context.packages,
                "clone_package_prefix":context.prefix,"min_interval":context.min_interval,"max_interval":context.max_interval,
                "switch_account_method":options["switch_account_method"],"close_app":options["close_app"]!=false,
                "rotate_proxy":hook.rotate_proxy,"before_task_custom_script_id":hook.before_task_custom_script_id,
                "before_task_wait_secs":hook.before_task_wait_secs.min(600),
                "before_task_continue_on_error":hook.before_task_continue_on_error
            });
            if target.package.is_none() && !context.prefix.is_empty() { config[EXPAND]=json!(context.prefix); }
            created.insert(&lib.db,&target.serial,&config.to_string(),due,|_,_|Ok(()));
            due+=60*warmup::choose(context.min_interval,context.max_interval);
        }
        Ok(created)
    }).await
}

#[tauri::command]
pub async fn import_threads_message_targets() -> Result<Option<String>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .add_filter("UTF-8 listing", &["txt", "csv"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let text = tokio::fs::read_to_string(file.path())
        .await
        .map_err(error)?;
    Ok(Some(text.trim_start_matches('\u{feff}').to_owned()))
}

pub(crate) fn expanding(config: &Value) -> bool {
    config[EXPAND]
        .as_str()
        .is_some_and(|prefix| !prefix.trim().is_empty())
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    mut config: Value,
    stop: &CancellationToken,
) -> Result<(), String> {
    let platform: Platform = if config["platform"].is_null() {
        Platform::Threads
    } else {
        serde_json::from_value(config["platform"].clone()).map_err(error)?
    };
    require_threads(platform)?;
    let input = Input::read(&config)?;
    let session = activity::session_key()?;
    let batch = config["dm_batch"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("legacy:{id}"));
    let user = match config.get("dm_android_user") {
        Some(Value::Null) => None,
        Some(Value::String(user))
            if !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(user.clone())
        }
        None if config["source"] != "ui" || config.get("dm_batch").is_none() => {
            let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
            let aliases = assignment::device_aliases(app).await;
            let mappings = task_settings::work_users_snapshot(app)?;
            let physical = aliases.get(serial).map_or(serial, String::as_str);
            assignment::scoped_android_user(physical, &online, &aliases, &mappings)?
        }
        _ => return Err("Android working profile is not saved for the task".into()),
    };
    let work_user = user.as_deref();
    if let Some(prefix) = config
        .as_object_mut()
        .unwrap()
        .remove(EXPAND)
        .and_then(|value| value.as_str().map(str::to_owned))
    {
        if config["enable_multi_account"] == true {
            return Err("An account needs an explicitly designated Threads package".into());
        }
        let listing = tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=adb::run_as_user(Some(serial),&["shell","pm","list","packages"],work_user)=>result?,
        };
        let packages = warmup::queue::clone_packages(&listing, &prefix)
            .filter(|package| {
                !config["official_packages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|value| value.as_str() == Some(*package))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if packages.is_empty() {
            return Err("No suitable Threads clones found".into());
        }
        config["dm_android_user"] = json!(work_user);
        config["dm_batch"] = json!(batch);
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
        return Err("The incorrect name of the Threads package".into());
    }
    let username = config["username"]
        .as_str()
        .and_then(assignment::normalized_handle);
    if (config["enable_multi_account"] == true || config["username"].is_string())
        && username.is_none()
    {
        return Err("No confirmed Threads account assigned".into());
    }
    let hook: Hook = serde_json::from_value(config.clone()).map_err(error)?;
    let path = app
        .path()
        .app_data_dir()
        .map_err(error)?
        .join("materials.sqlite3");
    if hook.rotate_proxy {
        tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            result=crate::feed::rotation::before(app,serial,username.as_deref())=>result?,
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
    let result = tokio::select! {
        biased;
        _=stop.cancelled()=>Ok(()),
        result=async {
            if warmup::rpc_with_timeout(port,json!({"action":"threads_message_version"}),6).await?!=3{
                return Err("Update Android Agent for Threads Private Messages".into());
            }
            warmup::hooks::before_script(port,app,serial,package,"threads",username.as_deref(),
                hook.before_task_custom_script_id,hook.before_task_wait_secs,hook.before_task_continue_on_error).await?;
            let method=config["switch_account_method"].as_str().unwrap_or("profile");
            warmup::threads::prepare_for_user(serial,port,package,0,"",username.as_deref(),method,work_user).await?;
            let owner=warmup::rpc_with_timeout(port,json!({"action":"threads_message_owner","platform":"threads","package":package}),36).await?
                .as_str().and_then(assignment::normalized_handle).ok_or("Unable to confirm active Threads account")?;
            if username.as_deref().is_some_and(|expected|expected!=owner){
                return Err("Open an account other than the one assigned".into());
            }
            let (owner_key,package_key,user_key,session_key)=(owner.clone(),package.to_owned(),user.clone(),session.clone());
            database(path.clone(),move |db|ledger::bind(db,id,&session_key,&owner_key,&package_key,user_key.as_deref())).await?;
            let delivery_owner=if config["dm_per_sender"]==true{owner.as_str()}else{""};
            run_recipients(port,&path,id,&session,&batch,package,&owner,delivery_owner,&input).await
        }=>result,
    };
    if !stop.is_cancelled() && config["close_app"] != false {
        if let Err(detail) = adb::run_as_user(
            Some(serial),
            &["shell", "am", "force-stop", package],
            work_user,
        )
        .await
        {
            log::warn!("We have not been able to close Threads: {detail}");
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
    run: impl FnOnce(&mut rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut db = rusqlite::Connection::open(path).map_err(error)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(error)?;
        run(&mut db)
    })
    .await
    .map_err(error)?
}

async fn task_log(path: &PathBuf, id: i64, session: &str, message: String) -> Result<(), String> {
    let session = session.to_owned();
    database(path.clone(), move |db| {
        if activity::task_message(db, id, &session, &message)? == 0 {
            return Err("Task closed".into());
        }
        Ok(())
    })
    .await
}

async fn run_recipients(
    port: u16,
    path: &PathBuf,
    id: i64,
    session: &str,
    batch: &str,
    package: &str,
    owner: &str,
    delivery_owner: &str,
    input: &Input,
) -> Result<(), String> {
    for recipient in &input.recipients {
        let (old_batch, old_owner, old_recipient) = (
            batch.to_owned(),
            delivery_owner.to_owned(),
            recipient.clone(),
        );
        let prior = database(path.clone(), move |db| {
            ledger::prior(db, &old_batch, &old_owner, &old_recipient)
        })
        .await?;
        match prior {
            Some(ledger::Admission::Sent) => {
                task_log(
                    path,
                    id,
                    session,
                    format!("@{recipient} • Delivery already confirmed"),
                )
                .await?;
                continue;
            }
            Some(ledger::Admission::Held) => {
                return Err(format!(
                    "@{recipient} • The result of the previous delivery is retained"
                ))
            }
            _ => {}
        }
        if recipient == owner {
            return Err(format!(
                "@{recipient} • The receiver matches the sender"
            ));
        }
        let request = json!({"action":"threads_message_send","package":package,"recipient":recipient,
            "owner":owner,"message":input.message});
        tokio::time::timeout(
            Duration::from_secs(90),
            exchange(port, path, id, session, batch, delivery_owner, &request),
        )
        .await
        .map_err(|_| format!("@{recipient} • The waiting period for the result has expired"))??;
    }
    Ok(())
}

async fn exchange(
    port: u16,
    path: &PathBuf,
    id: i64,
    session: &str,
    batch: &str,
    delivery_owner: &str,
    request: &Value,
) -> Result<(), String> {
    let recipient = request["recipient"]
        .as_str()
        .ok_or("No Threads recipient specified")?;
    let owner = request["owner"]
        .as_str()
        .ok_or("Not specified sender of Threads")?;
    let socket = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(error)?;
    let (reader, mut writer) = socket.into_split();
    writer
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(error)?;
    let mut reader = BufReader::new(reader);
    let mut granted = None::<String>;
    let mut result = None::<String>;
    loop {
        let mut frame = Vec::new();
        (&mut reader)
            .take(8192)
            .read_until(b'\n', &mut frame)
            .await
            .map_err(error)?;
        if frame.last() != Some(&b'\n') {
            return Err(format!("@{recipient} • Android response lost"));
        }
        let event: Value = serde_json::from_slice(&frame).map_err(error)?;
        let key = session.to_owned();
        let reply = match event["event"].as_str() {
            Some("threads_message_permit") if granted.is_none() && result.is_none() => {
                if event["recipient"] != recipient || event["owner"] != owner {
                    return Err(
                        "Android Requests Submission to Another Account or Recipient".into(),
                    );
                }
                let (group, sender, peer, delivery_key) = (
                    batch.to_owned(),
                    owner.to_owned(),
                    recipient.to_owned(),
                    delivery_owner.to_owned(),
                );
                let admission = database(path.clone(), move |db| {
                    ledger::arm(db, id, &key, &group, &sender, &delivery_key, &peer)
                })
                .await?;
                let wire = admission.wire();
                if uuid::Uuid::parse_str(&wire).is_ok() {
                    granted = Some(wire.clone());
                } else {
                    result = Some(wire.clone());
                }
                wire
            }
            Some("threads_message_result")
                if granted
                    .as_deref()
                    .is_some_and(|permit| event["permit"] == permit) =>
            {
                let permit = granted.take().unwrap();
                let outcome = event["outcome"]
                    .as_str()
                    .ok_or("Wrong outcome of sending")?
                    .to_owned();
                result = Some(outcome.clone());
                let confirmed = outcome == "confirmed";
                database(path.clone(), move |db| {
                    ledger::finish(db, id, &key, &permit, &outcome)
                })
                .await?;
                if confirmed {
                    // The durable receipt is the result, even if the final reply frame is lost.
                    let _ = writer.write_all(b"ok\n").await;
                    return Ok(());
                }
                "ok".into()
            }
            None if granted.is_none() => {
                if let Some(detail) = event["error"].as_str() {
                    return Err(format!("@{recipient} · {detail}"));
                }
                let code = event["result"].as_str().ok_or("Agent's wrong answer")?;
                let detail = match (code, result.as_deref()) {
                    ("already_sent", Some("already_sent")) => {
                        task_log(
                            path,
                            id,
                            session,
                            format!("@{recipient} • Delivery already confirmed"),
                        )
                        .await?;
                        return Ok(());
                    }
                    ("held", Some("held")) => "The result of the previous delivery is retained",
                    ("not_tapped", Some("not_tapped")) => "Sending cancelled before pressing",
                    ("uncertain", Some("uncertain")) => "Delivery unconfirmed",
                    ("inbox_unavailable", None) => "Failed to open Threads private messages",
                    ("search_unavailable", None) => "Failed to open a search for the recipient",
                    ("recipient_not_found", None) => "Recipient not clearly identified",
                    ("dialog_mismatch", None) => "It was not possible to confirm the addressee in the dialogue",
                    ("existing_draft", None) => "There's already a draft in the dialogue",
                    ("composer_unavailable", None) => "Input field or send button is not available",
                    ("owner_mismatch", None) => "On the screen another active account",
                    _ => "Incorrect result of the Android agent",
                };
                return Err(format!("@{recipient} · {detail}"));
            }
            _ => {
                return Err(format!(
                    "@{recipient} • An incorrect Android agent event"
                ))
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
    use rusqlite::{params, Connection};
    use tokio::net::TcpListener;

    fn normalize(input: Value) -> Input {
        Input::read(&input).unwrap()
    }

    #[test]
    fn source_modes_normalize_and_distribute_targets() {
        let input = normalize(
            json!({"target_users":" @Amy, Bob\r\n @AMY,https://wrong.test/, Cy\n","message_content":"  One\n\nTwo  "}),
        );
        assert_eq!(input.recipients, ["amy", "bob", "cy"]);
        assert_eq!(input.duplicates, 1);
        assert_eq!(input.invalid, ["https://wrong.test/"]);
        assert_eq!(input.message, "One\n\nTwo");
        let senders = ["A", "B"]
            .iter()
            .map(|id| assignment::Target {
                serial: (*id).into(),
                package: None,
                username: None,
            })
            .collect::<Vec<_>>();
        let pairs = |items: Vec<MessageAssignment>| {
            items
                .into_iter()
                .map(|item| (item.target.serial, item.recipient))
                .collect::<Vec<_>>()
        };
        let format = |expected: &[(&str, &str)]| {
            expected
                .iter()
                .map(|(sender, peer)| (sender.to_string(), peer.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pairs(input.assign(&senders)),
            format(&[("A", "amy"), ("B", "bob"), ("A", "cy")])
        );
        let old = normalize(
            json!({"target_users":"A\nB\nC\nD\nE","recipient_file":true,"message_contents":"legacy"}),
        );
        assert_eq!(
            pairs(old.assign(&senders)),
            format(&[("A", "e"), ("A", "d"), ("A", "c"), ("B", "b"), ("B", "a")])
        );
        let external = json!({"target_users":["A","B","C"],"message_content":"one"});
        assert_eq!(
            pairs(external_assignments(&external, &senders).unwrap()),
            format(&[
                ("A", "a"),
                ("A", "b"),
                ("A", "c"),
                ("B", "a"),
                ("B", "b"),
                ("B", "c")
            ])
        );
        assert_eq!(
            normalize(
                json!({"target_users":[" "],"target_user":" a,b \n c ","message_content":"x"})
            )
            .recipients,
            ["a", "b", "c"]
        );
        assert_eq!(
            normalize(json!({"target_users":["x"],"target_user":"a","message_content":"one"}))
                .recipients,
            ["x"]
        );
        assert_eq!(
            normalize(json!({"target_username":"one,two","message_contents":"old"})).recipients,
            ["one", "two"]
        );
        assert!(Input::read(
            &json!({"target_users":["A"],"message_content":null,"message_contents":"old"})
        )
        .is_err());
        assert!(Input::external(&json!({"target_users":["x",12],"message_content":"one"})).is_ok());
    }

    fn fixture(db: &Connection, id: i64, owner: &str, source: &str) {
        crate::warmup::queue::initialize(db).unwrap();
        let config = json!({"script":"message","source":source,"platform":"threads","dm_batch":"batch1","dm_per_sender":source!="ui",
            "target_users":["peer"],"message_content":"body"});
        db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(?1,'fixture',?2,0,'running')",
            params![id,config.to_string()]).unwrap();
        db.execute(
            "UPDATE activity_session SET token=?2 WHERE task=?1",
            params![id, format!("session{id}")],
        )
        .unwrap();
        ledger::bind(
            db,
            id,
            &format!("session{id}"),
            owner,
            "com.fixture",
            Some("10"),
        )
        .unwrap();
    }

    #[test]
    fn manual_batch_prevents_duplicate_across_clones_and_external_batch_distinguishes_senders() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db, 1, "owner", "ui");
        fixture(&db, 2, "different", "ui");
        let ledger::Admission::Granted(ticket) =
            ledger::arm(&mut db, 1, "session1", "batch1", "owner", "", "peer").unwrap()
        else {
            panic!("first permit")
        };
        assert_eq!(
            ledger::arm(&mut db, 2, "session2", "batch1", "different", "", "peer").unwrap(),
            ledger::Admission::Held
        );
        ledger::finish(&mut db, 1, "session1", &ticket, "confirmed").unwrap();
        assert_eq!(
            ledger::arm(&mut db, 2, "session2", "batch1", "different", "", "peer").unwrap(),
            ledger::Admission::Sent
        );
        db.execute("UPDATE warmup_tasks SET state='completed' WHERE id=1", [])
            .unwrap();
        db.execute("DELETE FROM warmup_tasks WHERE id=1", [])
            .unwrap();
        assert_eq!(
            ledger::arm(&mut db, 2, "session2", "batch1", "different", "", "peer").unwrap(),
            ledger::Admission::Sent
        );

        fixture(&db, 3, "alice", "api");
        fixture(&db, 4, "bob", "api");
        for (id, owner) in [(3, "alice"), (4, "bob")] {
            assert!(matches!(
                ledger::arm(
                    &mut db,
                    id,
                    &format!("session{id}"),
                    "batch1",
                    owner,
                    owner,
                    "peer"
                ),
                Ok(ledger::Admission::Granted(_))
            ));
        }
        assert!(ledger::bind(&db, 3, "session3", "bob", "com.fixture", Some("10")).is_err());
        assert!(ledger::bind(&db, 3, "session3", "alice", "com.fixture", Some("12")).is_err());
    }

    #[tokio::test]
    async fn lost_receipt_holds_after_reopen_and_rejects_replay() {
        let path = std::env::temp_dir().join(format!("matrih-dm-{}.sqlite3", uuid::Uuid::new_v4()));
        let db = Connection::open(&path).unwrap();
        fixture(&db, 1, "owner", "ui");
        drop(db);
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let phone = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["message"], "line one\nline two");
            assert_eq!(request["recipient"], "peer");
            let permit =
                json!({"event":"threads_message_permit","recipient":"peer","owner":"owner"});
            writer
                .write_all(format!("{permit}\n").as_bytes())
                .await
                .unwrap();
            let token = lines.next_line().await.unwrap().unwrap();
            assert!(uuid::Uuid::parse_str(&token).is_ok());
            token
        });
        let req = json!({"recipient":"peer","owner":"owner","message":"line one\nline two"});
        assert!(exchange(port, &path, 1, "session1", "batch1", "", &req)
            .await
            .is_err());
        let token = phone.await.unwrap();
        let mut db = Connection::open(&path).unwrap();
        ledger::recover(&mut db, &[]).unwrap();
        let state: String = db
            .query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(state, "uncertain");
        assert_eq!(
            ledger::prior(&db, "batch1", "", "peer").unwrap(),
            Some(ledger::Admission::Held)
        );
        assert!(ledger::finish(&mut db, 1, "session1", &token, "confirmed").is_err());
        assert!(db
            .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .is_err());
        assert!(db
            .execute("DELETE FROM warmup_tasks WHERE id=1", [])
            .is_err());
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn confirmed_receipt_survives_a_lost_final_frame_and_recovers_as_completed() {
        let path = std::env::temp_dir().join(format!("matrih-dm-{}.sqlite3", uuid::Uuid::new_v4()));
        fixture(&Connection::open(&path).unwrap(), 1, "owner", "ui");
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let phone = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            assert!(lines.next_line().await.unwrap().is_some());
            let offer = json!({"event":"threads_message_permit","recipient":"peer","owner":"owner"});
            writer.write_all(format!("{offer}\n").as_bytes()).await.unwrap();
            let token = lines.next_line().await.unwrap().unwrap();
            let receipt = json!({"event":"threads_message_result","permit":token,"outcome":"confirmed"});
            writer.write_all(format!("{receipt}\n").as_bytes()).await.unwrap();
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("ok"));
            token
        });
        let req = json!({"recipient":"peer","owner":"owner","message":"body"});
        exchange(port, &path, 1, "session1", "batch1", "", &req).await.unwrap();
        let permit = phone.await.unwrap();
        let mut db = Connection::open(&path).unwrap();
        ledger::recover(&mut db, &[]).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "completed"
        );
        assert_eq!(db.query_row("SELECT count(*) FROM activity_log WHERE task_id=1 AND action_type='message' AND status='success'",[],|row|row.get::<_,i64>(0)).unwrap(),1);
        assert!(ledger::finish(&mut db, 1, "session1", &permit, "confirmed").is_err());
        assert!(db
            .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .is_err());
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn recovery_uses_the_saved_external_recipients_for_legacy_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        for (id, source, targets, expected) in [
            (1, "api", "peer", "completed"),
            (2, "mcp", "peer,another", "failed"),
        ] {
            let session = format!("session{id}");
            let batch = format!("legacy:{id}");
            fixture(&db, id, "owner", source);
            let config = json!({"script":"message","source":source,"platform":"threads"});
            let snapshot = json!({"target_username":targets,"message_contents":"legacy body"});
            db.execute("UPDATE warmup_tasks SET config=?2 WHERE id=?1", params![id,config.to_string()]).unwrap();
            db.execute("INSERT INTO api_task_params(task_id,script_config) VALUES(?1,?2)", params![id,snapshot.to_string()]).unwrap();
            let ledger::Admission::Granted(permit) =
                ledger::arm(&mut db, id, &session, &batch, "owner", "", "peer").unwrap()
            else {
                panic!("permit")
            };
            ledger::finish(&mut db, id, &session, &permit, "confirmed").unwrap();
            ledger::recover(&mut db, &[]).unwrap();
            let state = db.query_row("SELECT state FROM warmup_tasks WHERE id=?1", [id],
                |row| row.get::<_,String>(0)).unwrap();
            assert_eq!(state, expected);
        }
    }

    #[test]
    fn external_null_and_mixed_values_use_only_the_public_fallback() {
        for value in [
            json!({"target_users":null,"target_user":"a,b","message_content":"one"}),
            json!({"target_users":[null," "],"target_user":"a,b","message_content":"one"}),
            json!({"target_users":["peer"],"target_user":null,"message_content":"one"}),
        ] {
            assert!(Input::external(&value).is_ok(), "{value}");
        }
        assert!(
            Input::external(&json!({"target_username":"peer","message_content":"one"})).is_err()
        );
    }

    #[test]
    fn cancellation_and_not_tapped_can_be_distinguished() {
        let mut db = Connection::open_in_memory().unwrap();
        fixture(&db, 1, "owner", "ui");
        db.execute("UPDATE warmup_tasks SET state='cancelling' WHERE id=1", [])
            .unwrap();
        assert!(ledger::arm(&mut db, 1, "session1", "batch1", "owner", "", "peer").is_err());
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        let ledger::Admission::Granted(permit) =
            ledger::arm(&mut db, 1, "session1", "batch1", "owner", "", "peer").unwrap()
        else {
            panic!("permit")
        };
        ledger::finish(&mut db, 1, "session1", &permit, "not_tapped").unwrap();
        assert_eq!(
            ledger::arm(&mut db, 1, "session1", "batch1", "owner", "", "peer").unwrap(),
            ledger::Admission::Skipped
        );
        db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute("UPDATE activity_session SET token='retry' WHERE task=1", [])
            .unwrap();
        assert!(matches!(
            ledger::arm(&mut db, 1, "retry", "batch1", "owner", "", "peer").unwrap(),
            ledger::Admission::Granted(_)
        ));
    }
}
