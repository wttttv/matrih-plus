use super::{directory, err, exports, Mode, Settings};
use crate::{
    activity, adb,
    materials::library,
    warmup::{self, Platform},
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::AppHandle;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

struct Task {
    id: i64,
    session: String,
    settings: Settings,
    platform: Platform,
    serial: String,
    package: String,
    user: u32,
    folder: PathBuf,
}

impl Task {
    async fn foreground(&self) -> Result<(), String> {
        crate::match_accounts::verify_foreground(&self.serial, &self.package, self.user).await
    }

    async fn wait_foreground(&self) -> Result<(), String> {
        for step in 0..10 {
            if self.foreground().await.is_ok() {
                return Ok(());
            }
            if step < 9 {
                tokio::time::sleep(Duration::from_millis(550)).await;
            }
        }
        Err("The app did not open in the selected Android profile".into())
    }

    async fn record(
        &self,
        app: &AppHandle,
        names: Vec<String>,
        stop: &CancellationToken,
    ) -> Result<u32, String> {
        let id = self.id;
        let session = self.session.clone();
        let settings = self.settings.clone();
        let folder = self.folder.clone();
        let stop = stop.clone();
        library(app.clone(), move |lib| {
            let count = exports::accept(&mut lib.db, id, &session, &settings, names, &stop)?;
            exports::publish(&mut lib.db, id, &folder)?;
            Ok(count)
        })
        .await
    }
}

async fn read_frame(
    reader: &mut (impl AsyncBufReadExt + Unpin),
    stop: &CancellationToken,
) -> Result<Value, String> {
    let mut line = Vec::new();
    let mut limited = reader.take(16384);
    tokio::select! {biased;
        _=stop.cancelled()=>return Err("Gathering stopped".into()),
        result=limited.read_until(b'\n',&mut line)=>result.map_err(err)?,
    };
    if line.last() != Some(&b'\n') {
        return Err("Lost response from Android agent".into());
    }
    serde_json::from_slice(&line).map_err(err)
}

async fn collect(
    app: &AppHandle,
    task: &Task,
    port: u16,
    stop: &CancellationToken,
) -> Result<String, String> {
    let socket = TcpStream::connect(("127.0.0.1", port)).await.map_err(err)?;
    let (reader, mut writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    let request = json!({
        "action":"scrape_users_scan","package":task.package,"platform":task.platform.name(),
        "mode":task.settings.mode.key(),"term":task.settings.term,"limit":task.settings.limit,
    });
    writer
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(err)?;
    for _ in 0..25_000 {
        let frame = tokio::time::timeout(Duration::from_secs(45), read_frame(&mut reader, stop))
            .await
            .map_err(|_| "Android Agent Not Responding in 45 Seconds")??;
        let gate = match frame["event"].as_str() {
            Some("scrape_users_continue") => b"ok\n".as_slice(),
            Some("scrape_users_page") => {
                let names: Vec<String> =
                    serde_json::from_value(frame["names"].clone()).map_err(err)?;
                if names.is_empty()
                    || names.len() > 200
                    || names.iter().any(|name| name.len() > 128)
                {
                    return Err("Incorrect name page from Android".into());
                }
                tokio::select! {biased;
                    _=stop.cancelled()=>return Err("Gathering stopped".into()),
                    response=task.foreground()=>response?,
                }
                let count = task.record(app, names, stop).await?;
                if count >= task.settings.limit {
                    b"limit\n".as_slice()
                } else {
                    b"ok\n".as_slice()
                }
            }
            _ => {
                if let Some(detail) = frame["error"].as_str() {
                    return Err(detail.into());
                }
                return match frame["result"].as_str() {
                    Some("end") => Ok("End of the list".into()),
                    Some("limit") => Ok("The limit is reached".into()),
                    Some("unchanged") => Ok("New names don't come up anymore".into()),
                    Some("empty") => Ok("List empty".into()),
                    _ => Err("Incorrect result of the Android agent".into()),
                };
            }
        };
        tokio::select! {biased;
            _=stop.cancelled()=>return Err("Gathering stopped".into()),
            result=writer.write_all(gate)=>result.map_err(err)?,
        }
    }
    Err("Reaching the limit of attempts to read".into())
}

async fn run(
    app: &AppHandle,
    task: &Task,
    close: bool,
    owner: Option<&str>,
    stop: &CancellationToken,
) -> Result<String, String> {
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Err("Gathering stopped".into());
        }
        adb::install_companion(app, &task.serial, agent).await?;
    }
    adb::start_phone_agent_until(&task.serial, stop).await?;
    if stop.is_cancelled() {
        return Err("Gathering stopped".into());
    }
    let port: u16 = adb::run(
        Some(&task.serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect port of Android agent")?;
    let user = task.user.to_string();
    let mut launched = false;
    let mut exit_target = None;
    let prepared = tokio::select! {biased;
        _=stop.cancelled()=>Err("Gathering stopped".into()),
        outcome=async {
            if warmup::rpc_with_timeout(port,json!({"action":"scrape_users_version"}),6).await?!=4 {
                return Err("Update Android Agent to Gather Users".into());
            }
            if close {
                exit_target = Some(warmup::close::WarmupExit::capture(&task.serial, Some(task.user)).await);
                if stop.is_cancelled() {
                    return Err("Gathering stopped".into());
                }
            }
            let activity=match task.platform {
                Platform::Instagram=>"com.instagram.mainactivity.LauncherActivity",
                Platform::Threads=>"com.instagram.barcelona.mainactivity.BarcelonaActivity",
            };
            let component=format!("{}/{activity}",task.package);
            let output=adb::run_as_user(Some(&task.serial),&["shell","am","start","-n",&component],Some(&user)).await?;
            if [ "Error", "Exception", "Permission Denial" ].iter().any(|value|output.contains(value)) {
                return Err("Failed to open the selected application".into());
            }
            launched=true;
            task.wait_foreground().await?;
            if let Some(owner)=owner {
                match task.platform {
                    Platform::Instagram=>warmup::prepare_instagram_for_user(
                        &task.serial,port,&task.package,0,"",Some(owner),"profile",false,Some(&user)).await?,
                    Platform::Threads=>warmup::threads::prepare_for_user(
                        &task.serial,port,&task.package,0,"",Some(owner),"profile",Some(&user)).await?,
                }
            }
            if task.settings.mode!=Mode::Keyword {
                let target=&task.settings.term;
                let url=match task.platform {
                    Platform::Instagram=>format!("https://www.instagram.com/{target}/"),
                    Platform::Threads=>format!("https://www.threads.com/@{target}"),
                };
                let response=adb::run_as_user(Some(&task.serial),&[
                    "shell","am","start","-a","android.intent.action.VIEW","-d",&url,"-p",&task.package
                ],Some(&user)).await?;
                if ["Error","Exception","Permission Denial"].iter().any(|value|response.contains(value)){
                    return Err("Failed to open the target profile".into());
                }
            }
            task.wait_foreground().await
        }=>outcome,
    };
    let mut result = match prepared {
        Ok(()) => collect(app, task, port, stop).await,
        Err(error) => Err(error),
    };
    if close && launched {
        tokio::select! {biased;
            _=stop.cancelled()=>{},
            _=async {
                if task.foreground().await.is_ok() && !stop.is_cancelled() {
                    let _ = adb::run_as_user(
                        Some(&task.serial),
                        &["shell", "am", "force-stop", &task.package],
                        Some(&user),
                    ).await;
                }
            }=>{},
        }
        if stop.is_cancelled() {
            let returned = async {
                let target = exit_target.ok_or("Unconfirmed device connection")??;
                // The agent handles one connection at a time. Let an in-flight scroll finish.
                if warmup::rpc_with_timeout(port, json!({"action":"ping"}), 6).await? != "ready" {
                    return Err("Android agent has not confirmed readiness".into());
                }
                target.finish(&task.package, false).await
            }.await;
            if let Err(error) = returned {
                let (Ok(reason) | Err(reason)) = &mut result;
                reason.push_str(&format!(". Failed to return to the main screen: {error}"));
            }
        }
    }
    let _ = adb::run(
        Some(&task.serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    config: Value,
    stop: &CancellationToken,
) -> Result<String, String> {
    let settings = Settings::read(&config)?;
    let platform: Platform = serde_json::from_value(config["platform"].clone()).map_err(err)?;
    if !crate::feed::api::supported_platforms().contains(&platform.name()) {
        return Err("Platform unavailable".into());
    }
    let session = activity::session_key()?;
    let stored = library(app.clone(), move |lib| {
        lib.db
            .query_row("SELECT serial FROM warmup_tasks WHERE id=?", [id], |row| {
                row.get::<_, String>(0)
            })
            .map_err(err)
    })
    .await?;
    let physical = config["scrape_device"].as_str().unwrap_or(&stored);
    let configured = crate::match_accounts::assignment_scope(app, serial, physical).await?;
    if config.get("scrape_android_user").is_some()
        && config["scrape_android_user"].as_str() != configured.as_deref()
    {
        return Err("Android’s working profile has changed".into());
    }
    let user = match configured {
        Some(id) => crate::match_accounts::parse_user(&id)?,
        None => crate::match_accounts::parse_user(
            &adb::run(Some(serial), &["shell", "am", "get-current-user"]).await?,
        )?,
    };
    let package = config["package"]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| platform.package());
    if !crate::custom_scripts::package_name(package) {
        return Err("Incorrect package name".into());
    }
    let task = Task {
        id,
        session,
        settings,
        platform,
        serial: serial.into(),
        package: package.into(),
        user,
        folder: directory(app)?,
    };
    let already = library(app.clone(), move |lib| exports::count(&lib.db, id)).await?;
    let outcome = if already >= task.settings.limit {
        Ok("The limit is reached".into())
    } else {
        run(
            app,
            &task,
            config["close_app"] != false,
            config["username"].as_str(),
            stop,
        )
        .await
    };
    let folder = task.folder;
    let session = task.session;
    library(app.clone(), move |lib| {
        finish(&mut lib.db, id, &session, &folder, outcome)
    })
    .await
}

fn finish(
    db: &mut Connection,
    id: i64,
    session: &str,
    folder: &Path,
    outcome: Result<String, String>,
) -> Result<String, String> {
    let count = exports::count(db, id)?;
    let data = exports::publish(db, id, folder);
    let result = match (outcome, data) {
        (Ok(reason), Ok(file)) => Ok((reason, file)),
        (Err(reason), Ok(file)) => Err((reason, file)),
        (Ok(reason) | Err(reason), Err(error)) => {
            Err((format!("{reason}File recording error: {error}"), None))
        }
    };
    let (reason, file) = match &result {
        Ok(value) | Err(value) => value,
    };
    let location = file
        .as_ref()
        .and_then(|file| file.file_name())
        .and_then(|value| value.to_str());
    let detail = format!(
        "Names collected: {count}. {reason} {}Z",
        location
            .map(|file| format!(". {file} file"))
            .unwrap_or_default()
    );
    activity::task_message(db, id, session, &format!("{detail}\n"))?;
    result.map(|_| detail.clone()).map_err(|_| detail)
}
