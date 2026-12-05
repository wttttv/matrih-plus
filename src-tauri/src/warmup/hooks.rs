use super::Settings;
use crate::materials::library;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, process::Stdio, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    process::Command,
    time::{timeout, Duration},
};

use tokio_util::sync::CancellationToken;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Script {
    pub(crate) id: Option<i64>,
    pub(crate) name: String,
    #[serde(deserialize_with = "optional_text")]
    pub(crate) description: String,
    pub(crate) platform: String,
    pub(crate) command: String,
    #[serde(deserialize_with = "optional_text")]
    pub(crate) working_dir: String,
    #[serde(deserialize_with = "optional_text")]
    pub(crate) env_json: String,
    pub(crate) timeout_secs: i64,
    pub(crate) enabled: bool,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            id: None,
            name: String::new(),
            description: String::new(),
            platform: "generic".into(),
            command: String::new(),
            working_dir: String::new(),
            env_json: String::new(),
            timeout_secs: 1800,
            enabled: true,
        }
    }
}

fn optional_text<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<String, D::Error> {
    Option::<String>::deserialize(decoder).map(Option::unwrap_or_default)
}
#[derive(Default)]
pub struct History(Mutex<HashMap<String, (Option<i64>, Option<String>, String)>>);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS warmup_custom_scripts(id INTEGER PRIMARY KEY,config TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS custom_script_ids(id INTEGER PRIMARY KEY CHECK(id=1),last_id INTEGER NOT NULL);
        INSERT OR IGNORE INTO custom_script_ids SELECT 1,coalesce(max(id),0) FROM warmup_custom_scripts;").map_err(err)
}

fn decode(id: i64, raw: &str) -> Result<Script, String> {
    let mut script: Script = serde_json::from_str(raw).map_err(err)?;
    script.id = Some(id);
    Ok(script)
}

pub(crate) fn stored_script(db: &Connection, id: i64) -> Result<Option<Script>, String> {
    initialize(db)?;
    db.query_row(
        "SELECT config FROM warmup_custom_scripts WHERE id=?",
        [id],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .map_err(err)?
    .map(|raw| decode(id, &raw))
    .transpose()
}

pub(crate) fn list_scripts(db: &Connection) -> Result<Vec<Script>, String> {
    initialize(db)?;
    let mut stmt = db
        .prepare("SELECT id,config FROM warmup_custom_scripts ORDER BY id")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?;
    rows.map(|row| {
        let (id, raw) = row.map_err(err)?;
        decode(id, &raw)
    })
    .collect()
}

#[tauri::command]
pub async fn list_warmup_scripts(app: AppHandle) -> Result<Vec<Script>, String> {
    library(app, |lib| list_scripts(&lib.db)).await
}

pub(crate) fn save_script(db: &mut Connection, mut script: Script) -> Result<i64, String> {
    script.name = script.name.trim().to_owned();
    script.command = script.command.trim().to_owned();
    script.working_dir = script.working_dir.trim().to_owned();
    script.env_json = script.env_json.trim().to_owned();
    if script.name.is_empty() || script.command.is_empty() {
        return Err("Enter the name and command".into());
    }
    if script.platform != "generic"
        && !crate::feed::api::supported_platforms().contains(&script.platform.as_str())
    {
        return Err("Script platform unavailable".into());
    }
    initialize(db)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let id = if let Some(id) = script.id {
        if tx
            .execute(
                "UPDATE warmup_custom_scripts SET config=?2 WHERE id=?1",
                params![id, serde_json::to_string(&script).map_err(err)?],
            )
            .map_err(err)?
            == 0
        {
            return Err("The script is already deleted".into());
        }
        id
    } else {
        let id=tx.query_row("UPDATE custom_script_ids SET last_id=max(last_id,coalesce((SELECT max(id) FROM warmup_custom_scripts),0))+1
            WHERE id=1 RETURNING last_id",[],|r|r.get::<_,i64>(0)).map_err(err)?;
        script.id = Some(id);
        tx.execute(
            "INSERT INTO warmup_custom_scripts(id,config) VALUES(?,?)",
            params![id, serde_json::to_string(&script).map_err(err)?],
        )
        .map_err(err)?;
        id
    };
    tx.commit().map_err(err)?;
    Ok(id)
}

#[tauri::command]
pub async fn save_warmup_script(app: AppHandle, script: Script) -> Result<(), String> {
    library(app.clone(), move |lib| save_script(&mut lib.db, script)).await?;
    let _ = app.emit("custom_scripts_updated", ());
    Ok(())
}

#[tauri::command]
pub async fn delete_custom_script(app: AppHandle, id: i64) -> Result<(), String> {
    library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        lib.db
            .execute("DELETE FROM warmup_custom_scripts WHERE id=?", [id])
            .map_err(err)?;
        Ok(())
    })
    .await?;
    let _ = app.emit("custom_scripts_updated", ());
    Ok(())
}

fn split_command(command: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut part = String::new();
    let mut quoted = false;
    for c in command.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && c.is_whitespace() {
            if !part.is_empty() {
                args.push(std::mem::take(&mut part));
            }
        } else {
            part.push(c);
        }
    }
    if !part.is_empty() {
        args.push(part);
    }
    args
}

async fn log_pipe(reader: impl tokio::io::AsyncRead + Unpin, report: &impl Fn(&str)) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut lines = BufReader::new(reader);
    let mut line = Vec::new();
    while let Ok(count) = lines.read_until(b'\n', &mut line).await {
        if count == 0 {
            break;
        }
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        report(&String::from_utf8_lossy(&line));
        line.clear();
    }
}

struct ProcessGroup(i32);
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if self.0 > 0 {
            // The child starts a new group, so cancellation also reaches descendants.
            unsafe {
                libc::kill(-self.0, libc::SIGKILL);
            }
        }
    }
}

pub(crate) async fn run_process(
    script: &Script,
    context: &[(&str, &str)],
    stop: &CancellationToken,
    report: &impl Fn(&str),
) -> Result<(), String> {
    let args = split_command(&script.command);
    let (executable, args) = args.split_first().ok_or("Script command is missing")?;
    let mut cmd = Command::new(executable);
    cmd.args(args)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !script.working_dir.is_empty() {
        cmd.current_dir(&script.working_dir);
    }
    for (key, value) in context {
        cmd.env(key, value);
    }
    if !script.env_json.is_empty() {
        match serde_json::from_str(&script.env_json) {
            Ok(Value::Object(env)) => {
                for (key, value) in env {
                    cmd.env(
                        key,
                        value
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| value.to_string()),
                    );
                }
            }
            Ok(_) => report("Environment variables skipped. Expected a JSON object."),
            Err(_) => report("Environment variables skipped. Invalid JSON."),
        }
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    cmd.process_group(0);
    let mut child = cmd.spawn().map_err(err)?;
    let mut group = ProcessGroup(
        child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .unwrap_or(0),
    );
    let stdout = child.stdout.take().ok_or("Script output stream is unavailable")?;
    let stderr = child.stderr.take().ok_or("Script error stream is unavailable")?;
    let finished = async {
        tokio::join!(
            child.wait(),
            log_pipe(stdout, report),
            log_pipe(stderr, report)
        )
        .0
    };
    let status = match tokio::select! {
        biased;
        _=stop.cancelled()=>None,
        result=timeout(Duration::from_secs(script.timeout_secs.max(1) as u64),finished)=>Some(result),
    } {
        Some(Ok(status)) => {
            group.0 = 0;
            status.map_err(err)?
        }
        result => {
            drop(group);
            let _ = child.wait().await;
            if result.is_none() {
                return Ok(());
            }
            return Err("Script timed out".into());
        }
    };
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "Script exited with code {}",
            status.code().unwrap_or(-1)
        ))
    }
}

tokio::task_local! {static HOOK_TRANSPORT: u64;}

pub(crate) async fn run_with_device(
    script: &Script,
    app: &AppHandle,
    serial: &str,
    package: &str,
    platform: &str,
    username: Option<&str>,
    before_task: bool,
    port: u16,
    stop: &CancellationToken,
    report: &impl Fn(&str),
) -> Result<(), String> {
    let adb_enabled = crate::task_settings::load_launch_options(app.clone())?
        .get("rpc_adb_enabled")
        == Some(&Value::Bool(true));
    let transport_id = HOOK_TRANSPORT.try_with(|id| *id).ok();
    let lease = super::hook_session::open(serial, adb_enabled, port, transport_id).await?;
    let mut context = vec![
        ("MATRIH_API_BASE", lease.base.as_str()),
        ("MATRIH_SESSION_ID", lease.id.as_str()),
        ("MATRIH_SERIAL", serial),
        ("MATRIH_PACKAGE", package),
        ("MATRIH_PLATFORM", platform),
    ];
    if before_task {
        context.push(("MATRIH_HOOK", "before_task"));
        if let Some(user) = username.filter(|u| !u.is_empty()) {
            context.push(("MATRIH_USERNAME", user));
        }
    }
    run_process(script, &context, stop, report).await
}

async fn run(
    app: &AppHandle,
    serial: &str,
    package: &str,
    platform: &str,
    username: Option<&str>,
    id: i64,
    port: u16,
) -> Result<(), String> {
    let script = library(app.clone(), move |lib| stored_script(&lib.db, id))
        .await?
        .filter(|s| s.enabled)
        .ok_or("Pre-task script is unavailable")?;
    run_with_device(
        &script,
        app,
        serial,
        package,
        platform,
        username,
        true,
        port,
        &CancellationToken::new(),
        &|line| super::update(app, serial, line),
    )
    .await
}

pub(super) async fn before(
    port: u16,
    app: &AppHandle,
    serial: &str,
    settings: &Settings,
) -> Result<(), String> {
    before_script(
        port,
        app,
        serial,
        &settings.package,
        settings.platform.name(),
        settings.username.as_deref(),
        settings.before_task_custom_script_id,
        settings.before_task_wait_secs,
        settings.before_task_continue_on_error,
    )
    .await
}

pub(crate) async fn before_script(
    port: u16,
    app: &AppHandle,
    serial: &str,
    package: &str,
    platform: &str,
    username: Option<&str>,
    script_id: Option<i64>,
    wait: u64,
    continue_on_error: bool,
) -> Result<(), String> {
    let Some(id) = script_id.filter(|id| *id > 0) else {
        return Ok(());
    };
    let mut entry = (Some(id), username.map(str::to_owned), package.to_owned());
    let state = app.state::<History>();
    if state.0.lock().map_err(err)?.get(serial) == Some(&entry) {
        return Ok(());
    }
    let result = run(app, serial, package, platform, username, id, port).await;
    if let Err(error) = &result {
        if !continue_on_error {
            return Err(error.clone());
        }
        super::update(app, serial, error);
        entry.0 = None;
    }
    {
        let mut history = state.0.lock().map_err(err)?;
        if username.unwrap_or("").trim().is_empty() {
            history.remove(serial);
        } else {
            history.insert(serial.into(), entry);
        }
    }
    if result.is_ok() {
        tokio::time::sleep(Duration::from_secs(wait.min(600))).await;
    }
    Ok(())
}

pub(crate) async fn before_script_on_transport(
    transport_id: u64,
    port: u16,
    app: &AppHandle,
    serial: &str,
    package: &str,
    platform: &str,
    username: Option<&str>,
    script_id: Option<i64>,
    wait: u64,
    continue_on_error: bool,
) -> Result<(), String> {
    HOOK_TRANSPORT
        .scope(
            transport_id,
            before_script(
                port,
                app,
                serial,
                package,
                platform,
                username,
                script_id,
                wait,
                continue_on_error,
            ),
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, path::PathBuf};

    struct Fixture(PathBuf);
    impl Fixture {
        fn create() -> Self {
            let directory =
                std::env::temp_dir().join(format!("matrih-custom-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&directory).unwrap();
            Self(directory)
        }

        fn script(&self, source: &str) -> String {
            let path = self.0.join("file with spaces.sh");
            std::fs::write(&path, source).unwrap();
            format!("/bin/sh \"{}\"", path.display())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn saved_process_receives_arguments_environment_and_directory() {
        let fixture = Fixture::create();
        let command=fixture.script("printf 'cwd=%s\\narg=%s\\nflag=%s\\narray=%s\\n' \"$PWD\" \"$1\" \"$LOCAL_FLAG\" \"$LOCAL_ARRAY\"\nprintf 'stderr line\\n' >&2\nprintf 'last line'\nexit 7\n");
        let script = Script {
            command: format!("{command} \"Two words\""),
            working_dir: fixture.0.to_string_lossy().into_owned(),
            env_json: r#"{"LOCAL_FLAG":"configured","LOCAL_ARRAY":[true,2]}"#.into(),
            ..Script::default()
        };
        let output = RefCell::new(Vec::<String>::new());
        let result = run_process(
            &script,
            &[("LOCAL_FLAG", "inherited")],
            &CancellationToken::new(),
            &|line| output.borrow_mut().push(line.into()),
        )
        .await;
        assert!(result.unwrap_err().contains('7'));
        let log = output.into_inner();
        assert!(log
            .iter()
            .any(|line| line
                .ends_with(&fixture.0.file_name().unwrap().to_string_lossy().to_string())));
        for line in [
            "arg=Two words",
            "flag=configured",
            "array=[true,2]",
            "stderr line",
            "last line",
        ] {
            assert!(log.iter().any(|value| value == line), "{log:?}");
        }
    }

    #[tokio::test]
    async fn invalid_environment_warns_and_does_not_prevent_success() {
        for env in ["{", "[]", "1", "null"] {
            let script = Script {
                command: "/bin/echo ok".into(),
                env_json: env.into(),
                ..Script::default()
            };
            let log = RefCell::new(Vec::new());
            run_process(&script, &[], &CancellationToken::new(), &|line| {
                log.borrow_mut().push(line.to_owned())
            })
            .await
            .unwrap();
            assert_eq!(log.borrow().last().unwrap(), "ok");
            assert!(log.borrow()[0].contains("skipped"));
        }
    }

    #[tokio::test]
    async fn signal_exit_has_no_numeric_exit_code() {
        let fixture = Fixture::create();
        let script = Script {
            command: fixture.script("kill -TERM $$"),
            ..Script::default()
        };
        let error = run_process(&script, &[], &CancellationToken::new(), &|_| {})
            .await
            .unwrap_err();
        assert_eq!(error, "Script exited with code -1");
    }

    #[tokio::test]
    async fn timeout_and_cancel_terminate_the_process_group() {
        for timeout in [true, false] {
            let fixture = Fixture::create();
            let command = fixture
                .script("( /bin/sleep 2; /usr/bin/touch escaped ) &\nprintf 'ready\\n'\nwait\n");
            let script = Script {
                command,
                working_dir: fixture.0.to_string_lossy().into_owned(),
                timeout_secs: if timeout { 0 } else { 300 },
                ..Script::default()
            };
            let token = CancellationToken::new();
            let times = std::time::Instant::now();
            let result = run_process(&script, &[], &token, &|line| {
                if line == "ready" && !timeout {
                    token.cancel()
                }
            })
            .await;
            assert!(times.elapsed() < Duration::from_secs(2));
            if timeout {
                assert_eq!(result.unwrap_err(), "Script timed out");
            } else {
                result.unwrap();
            }
            // Descendants would create this file if only their parent were stopped.
            tokio::time::sleep(Duration::from_millis(2100)).await;
            assert!(!fixture.0.join("escaped").exists());
        }
    }
}
