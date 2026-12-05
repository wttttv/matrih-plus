use super::{resolve_selected, Target};
use crate::{
    activity, adb,
    materials::library,
    warmup::{self, assignment::Created, Platform},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tauri::{path::BaseDirectory, AppHandle, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_util::sync::CancellationToken;

const ADB_LIMIT: Duration = Duration::from_secs(6);
const RPC_LIMIT: Duration = Duration::from_secs(10);
const SOCKET: &str = "localabstract:local.matrih.plus.agent";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Basic,
    Interactive,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Options {
    mode: Mode,
    platform: Platform,
    package: Option<String>,
    #[serde(default)]
    close_app: bool,
    #[serde(default)]
    min_interval: u32,
    #[serde(default)]
    max_interval: u32,
}

impl Options {
    fn validate(&self) -> Result<(), String> {
        if !crate::feed::api::supported_platforms().contains(&self.platform.name()) {
            return Err("Platform unavailable".into());
        }
        if self.max_interval > 1440 || self.min_interval > self.max_interval {
            return Err("Check the task interval".into());
        }
        match self.mode {
            Mode::Basic if self.package.is_some() || self.close_app => {
                Err("Basic diagnostics does not change the state of applications".into())
            }
            Mode::Interactive
                if !self
                    .package
                    .as_deref()
                    .is_some_and(crate::custom_scripts::package_name) =>
            {
                Err("Select a package for an interactive test".into())
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Assignment {
    target: Target,
    android_user: Option<u32>,
    options: Options,
}

#[derive(Serialize)]
pub struct Preview {
    targets: Vec<Assignment>,
    issues: Created,
}

async fn plan(app: &AppHandle, serials: &[String], options: Options) -> Result<Preview, String> {
    options.validate()?;
    if serials.is_empty() {
        return Err("Choose at least one device".into());
    }
    let (devices, mut issues) =
        resolve_selected(app, serials, options.mode == Mode::Interactive).await?;
    let mut targets = Vec::new();
    for target in devices {
        let android_user = if options.mode == Mode::Interactive {
            match target.effective_user().await {
                Ok(user) => Some(user),
                Err(error) => {
                    issues.failed(&target.serial, &error);
                    continue;
                }
            }
        } else {
            None
        };
        targets.push(Assignment {
            target,
            android_user,
            options: options.clone(),
        });
    }
    Ok(Preview { targets, issues })
}

#[tauri::command]
pub async fn preview_device_diagnostic(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
) -> Result<Preview, String> {
    plan(&app, &serials, options).await
}

#[tauri::command]
pub async fn create_device_diagnostic(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
    expected: Vec<Assignment>,
) -> Result<Created, String> {
    let Preview {
        targets,
        issues: mut created,
    } = plan(&app, &serials, options).await?;
    if expected != targets {
        return Err("Appointments have changed.".into());
    }
    library(app,move|lib|{
        warmup::queue::initialize(&lib.db)?;
        let now=lib.db.query_row("SELECT unixepoch()",[],|row|row.get::<_,i64>(0)).map_err(err)? as u64;
        let mut due=0;
        for target in targets{
            if due!=0||target.options.max_interval!=0{
                let interval=lib.db.query_row("SELECT ?1 + abs(random() % (?2-?1+1))",
                    [target.options.min_interval,target.options.max_interval],|row|row.get::<_,u32>(0)).map_err(err)?;
                due=if due==0 {now}else{due+u64::from(interval)*60};
            }
            let config=json!({"script":"test","platform":target.options.platform,"package":target.options.package,
                "device_diagnostic":target}).to_string();
            created.insert(&lib.db,&target.target.serial,&config,due,|db,id|{
                db.execute("INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",
                    rusqlite::params![id,config]).map(|_|()).map_err(err)
            });
        }
        Ok(created)
    }).await
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn until<T>(
    stop: &CancellationToken,
    future: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::select! {biased;
        _=stop.cancelled()=>Err("Diagnosis stopped".into()),
        result=future=>result,
    }
}

fn decode_reply(line: &[u8], request: &Value) -> Result<Value, String> {
    if line.last() != Some(&b'\n') {
        return Err("Incomplete response from an Android agent".into());
    }
    let reply: Value = serde_json::from_slice(line).map_err(err)?;
    if request.get("jsonrpc").is_some()
        && (reply["jsonrpc"] != "2.0" || reply["id"] != request["id"])
    {
        return Err("Android agent’s response didn’t match the request".into());
    }
    if let Some(error) = reply.get("error") {
        return Err(error
            .as_str()
            .or_else(|| error["message"].as_str())
            .unwrap_or("RPC error")
            .into());
    }
    reply
        .get("result")
        .filter(|value| !value.is_null())
        .cloned()
        .ok_or("Agent returns empty result".into())
}

#[derive(Clone, Copy)]
pub(super) struct AgentRoute {
    pub(super) port: u16,
    pub(super) transport_id: u64,
}

impl AgentRoute {
    pub(super) async fn connect(self) -> Result<TcpStream, String> {
        let mut socket = TcpStream::connect(("127.0.0.1", self.port))
            .await
            .map_err(err)?;
        open_adb_service(
            &mut socket,
            &format!("host:transport-id:{}", self.transport_id),
        )
        .await?;
        open_adb_service(&mut socket, SOCKET).await?;
        Ok(socket)
    }
}

async fn open_adb_service(socket: &mut TcpStream, service: &str) -> Result<(), String> {
    socket
        .write_all(format!("{:04x}{service}", service.len()).as_bytes())
        .await
        .map_err(err)?;
    let mut status = [0u8; 4];
    socket.read_exact(&mut status).await.map_err(err)?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let mut header = [0u8; 4];
            socket.read_exact(&mut header).await.map_err(err)?;
            let length = usize::from_str_radix(std::str::from_utf8(&header).map_err(err)?, 16)
                .map_err(err)?;
            let mut message = vec![0u8; length.min(4096)];
            socket.read_exact(&mut message).await.map_err(err)?;
            Err(format!("ADB: {}", String::from_utf8_lossy(&message)))
        }
        _ => Err("ADB returns to unknown status".into()),
    }
}

pub(super) async fn rpc(route: AgentRoute, request: Value) -> Result<Value, String> {
    let answer = async {
        let mut socket = route.connect().await?;
        socket
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(err)?;
        let mut reader = BufReader::new(socket).take(16384);
        let mut line = Vec::new();
        reader.read_until(b'\n', &mut line).await.map_err(err)?;
        decode_reply(&line, &request)
    };
    tokio::time::timeout(RPC_LIMIT, answer)
        .await
        .map_err(|_| "RPC timeout".to_owned())?
}

async fn tap_rpc<F, Fut>(route: AgentRoute, request: Value, permit: F) -> Result<Value, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let exchange = async {
        let socket = route.connect().await?;
        let (incoming, mut outgoing) = socket.into_split();
        outgoing
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(err)?;
        let mut reader = BufReader::new(incoming);
        let line = read_frame(&mut reader).await?;
        let first: Value = serde_json::from_slice(&line).map_err(err)?;
        if first["event"] != "device_diagnostic_tap_ready" {
            let reply = decode_reply(&line, &request)?;
            return if reply == "unavailable" {
                Ok(reply)
            } else {
                Err("Agent didn't request a press confirmation".into())
            };
        }
        permit().await?;
        outgoing.write_all(b"permit\n").await.map_err(err)?;
        decode_reply(&read_frame(&mut reader).await?, &request)
    };
    tokio::time::timeout(Duration::from_secs(25), exchange)
        .await
        .map_err(|_| "Time-out confirmation of pressing".to_owned())?
}

pub(super) async fn read_frame(reader: &mut (impl AsyncBufReadExt + Unpin)) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();
    reader
        .take(16384)
        .read_until(b'\n', &mut line)
        .await
        .map_err(err)?;
    if line.last() != Some(&b'\n') {
        return Err("Incomplete response from an Android agent".into());
    }
    Ok(line)
}

#[derive(Debug, PartialEq)]
enum Quality {
    Stable,
    Marginal,
    Unstable,
}
fn quality(adb: f64, rpc: f64) -> Quality {
    if adb < 200.0 && rpc < 500.0 {
        Quality::Stable
    } else if adb < 500.0 && rpc < 2000.0 {
        Quality::Marginal
    } else {
        Quality::Unstable
    }
}

#[derive(Default)]
struct Report {
    failed: usize,
    warnings: usize,
}
impl Report {
    fn step<T>(
        &mut self,
        label: &str,
        result: Result<T, String>,
        required: bool,
        write: &mut impl FnMut(&str),
    ) -> Option<T> {
        match result {
            Ok(value) => {
                write(&format!("{label} - done"));
                Some(value)
            }
            Err(error) => {
                if required {
                    self.failed += 1;
                } else {
                    self.warnings += 1;
                }
                write(&format!("{label} — {error}"));
                None
            }
        }
    }
    fn finish(&self) -> Result<String, String> {
        match (self.failed, self.warnings) {
            (0, 0) => Ok("Diagnosis passed".into()),
            (0, warnings) => Ok(format!("Diagnosis completed with comments ({warnings})")),
            (failed, warnings) => Err(format!(
                "Diagnosis partially passed. {failed}comments {warnings}."
            )),
        }
    }
}

async fn latency<F, Fut>(
    label: &str,
    stop: &CancellationToken,
    mut probe: F,
    write: &mut impl FnMut(&str),
) -> Result<f64, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let mut total = 0.0;
    let mut min = f64::INFINITY;
    let mut max = 0.0f64;
    for i in 1..=5 {
        let start = Instant::now();
        let result = until(stop, probe()).await;
        if stop.is_cancelled() {
            return Err("Diagnosis stopped".into());
        }
        match result {
            Ok(()) => {
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                total += ms;
                min = min.min(ms);
                max = max.max(ms);
                write(&format!("{label} {i}/5: {ms:.1} ms"));
            }
            Err(error) => {
                write(&format!("{label} {i}/5: {error}"));
                return Err(format!("{} of 5, the average is not confirmed", i - 1));
            }
        }
    }
    let mean = total / 5.0;
    write(&format!(
        "{label}min {min:.1},average {mean:.1}Max. {max:.1} miss"
    ));
    Ok(mean)
}

fn require(condition: bool, message: &str) -> Result<(), String> {
    condition.then_some(()).ok_or_else(|| message.into())
}

async fn apk_status(app: &AppHandle, target: &Target, agent: bool) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let (package, resource) = if agent {
        ("local.matrih.plus.test", "resources/Matrih-Phone-Agent.apk")
    } else {
        ("local.matrih.plus", "resources/Matrih-Phone.apk")
    };
    let file = app
        .path()
        .resolve(resource, BaseDirectory::Resource)
        .map_err(err)?;
    let bytes = tokio::fs::read(file).await.map_err(err)?;
    let expected = format!("{:x}", Sha256::digest(bytes));
    let query = format!(
        r#"p=$(pm path {package} | sed -n '1s/^package://p'); if [ -n "$p" ]; then sha256sum "$p"; fi"#
    );
    let packages = target
        .adb(&["shell", "pm", "list", "packages", package], ADB_LIMIT)
        .await?;
    let expected_entry = format!("package:{package}");
    if !packages.lines().any(|line| line.trim() == expected_entry) {
        if packages
            .lines()
            .all(|line| line.trim().is_empty() || line.trim().starts_with("package:"))
        {
            return Err("APK not installed".into());
        }
        return Err("Failed to check the installed packages".into());
    }
    let actual = target.adb(&["shell", &query], ADB_LIMIT).await?;
    let Some(hash) = actual
        .split_whitespace()
        .next()
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    else {
        return Err("APK set, checksum unavailable".into());
    };
    require(hash == expected, "The installed APK is different from the assembly")
}

async fn foreground(target: &Target, package: &str, user: u32) -> Result<(), String> {
    let output=target.adb(&["shell","dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'"],ADB_LIMIT).await?;
    require(
        crate::match_accounts::foreground_matches(&output, package, user),
        "The selected application and profile are not confirmed in the foreground",
    )
}

async fn interactive(
    app: &AppHandle,
    assignment: &Assignment,
    route: AgentRoute,
    stop: &CancellationToken,
    report: &mut Report,
    write: &mut impl FnMut(&str),
) -> Result<(), String> {
    let target = &assignment.target;
    let package = assignment
        .options
        .package
        .as_deref()
        .ok_or("There is no package for interactive test")?;
    let user = assignment
        .android_user
        .ok_or("No confirmed Android profile")?;
    let user_arg = user.to_string();
    let guard = || async {
        target.verify(app, true).await?;
        require(
            target.effective_user().await? == user,
            "The active profile of Android has changed",
        )
    };
    let launch = async {
        guard().await?;
        let resolved = target
            .adb(
                &[
                    "shell",
                    "cmd",
                    "package",
                    "resolve-activity",
                    "--brief",
                    "--user",
                    &user_arg,
                    "-a",
                    "android.intent.action.MAIN",
                    "-c",
                    "android.intent.category.LAUNCHER",
                    "-p",
                    package,
                ],
                ADB_LIMIT,
            )
            .await?;
        let component = launcher_component(&resolved, package)
            .ok_or("The application or its launch point is not available")?;
        guard().await?;
        let response = target
            .adb(
                &[
                    "shell", "am", "start", "-W", "--user", &user_arg, "-n", component,
                ],
                Duration::from_secs(15),
            )
            .await?;
        require(
            !["Error", "Exception", "Permission Denial", "Status: timeout"]
                .iter()
                .any(|value| response.contains(value)),
            "Android has not confirmed the launch",
        )?;
        for i in 0..8 {
            if foreground(target, package, user).await.is_ok() {
                return Ok(());
            }
            if i < 7 {
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
        }
        Err("The application did not confirm the entry to the foreground".into())
    };
    if report
        .step(
            "Opening of the annex",
            until(stop, launch).await,
            true,
            write,
        )
        .is_none()
    {
        return Ok(());
    }
    let mut permit_started = false;
    let tap = async {
        guard().await?;
        foreground(target, package, user).await?;
        let result = tap_rpc(route,
            json!({"action":"device_diagnostic_tap_v2","package":package,"platform":assignment.options.platform.name(),"android_user":user}),
            ||async{
                if stop.is_cancelled(){return Err("Diagnosis stopped".into());}
                guard().await?;
                foreground(target,package,user).await?;
                require(!stop.is_cancelled(),"Diagnosis stopped")?;
                permit_started = true;
                Ok(())
            }
        )
        .await?;
        match result.as_str() {
            Some("clicked") => Ok(true),
            Some("unavailable") => Ok(false),
            _ => Err("control press not confirmed".into()),
        }
    };
    match until(stop, tap).await {
        Ok(true) => {
            report.step("Control pressing", Ok(()), true, write);
        }
        Ok(false) => {
            report.step::<()>(
                "Control pressing",
                Err("Proven tab of the application is not available, click is missed".into()),
                false,
                write,
            );
        }
        Err(error) => {
            if permit_started {
                write("The result of the control pressing is not confirmed after the transfer of the tolerance");
            }
            report.step::<()>("Control pressing", Err(error), true, write);
        }
    }
    if assignment.options.close_app && !stop.is_cancelled() {
        let close = async {
            guard().await?;
            foreground(target, package, user).await?;
            let response = target
                .adb(
                    &["shell", "am", "force-stop", "--user", &user_arg, package],
                    ADB_LIMIT,
                )
                .await?;
            require(
                !["Error", "Exception", "Permission Denial"]
                    .iter()
                    .any(|value| response.contains(value)),
                "Android has not confirmed the closure",
            )
        };
        report.step("Closure of the annex", until(stop, close).await, true, write);
    }
    Ok(())
}

pub(super) fn launcher_component<'a>(output: &'a str, package: &str) -> Option<&'a str> {
    let mut candidates = output.lines().map(str::trim).filter(|line| {
        line.split_once('/').is_some_and(|(owner, activity)| {
            owner == package
                && !activity.is_empty()
                && activity
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._$".contains(&byte))
        })
    });
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

async fn diagnostics(
    app: &AppHandle,
    assignment: &Assignment,
    stop: &CancellationToken,
    write: &mut impl FnMut(&str),
) -> Result<String, String> {
    let target = &assignment.target;
    until(
        stop,
        target.verify(app, assignment.options.mode == Mode::Interactive),
    )
    .await?;
    let mut report = Report::default();
    let alive = until(stop, async {
        let result = target.adb(&["get-state"], ADB_LIMIT).await?;
        require(result == "device", "Android is not ready for ADB")
    })
    .await;
    if report.step("ADB connection", alive, true, write).is_none() {
        return report.finish();
    }
    for (agent, label) in [(false, "Annex Matrih+"), (true, "APK Android Agent")]
    {
        if stop.is_cancelled() {
            return Err("Diagnosis stopped".into());
        }
        report.step(
            label,
            until(stop, apk_status(app, target, agent)).await,
            false,
            write,
        );
    }
    let adb_mean = latency(
        "ADB",
        stop,
        || async {
            let output = target.adb(&["shell", "echo", "ping"], ADB_LIMIT).await?;
            require(output == "ping", "surprise response from ADB")
        },
        write,
    )
    .await;
    let adb_mean = report.step("Five ADB samples", adb_mean, true, write);
    if stop.is_cancelled() {
        return Err("Diagnosis stopped".into());
    }
    let route = AgentRoute {
        port: adb::server_port(),
        transport_id: target.transport_id,
    };
    let result = async {
        let ping = until(stop, async {
            let response = rpc(route, json!({"action":"ping"})).await?;
            require(response == "ready", "agent did not confirm")
        })
        .await;
        if report.step("Android agent", ping, true, write).is_none() {
            return Ok::<(), String>(());
        }
        let tree = until(stop, async {
            let tree = rpc(route, json!({"action":"device_diagnostic_tree"})).await?;
            let nodes = tree["nodes"]
                .as_u64()
                .filter(|value| *value > 0)
                .ok_or("woodless")?;
            let frame = tree["frame_layout"]
                .as_bool()
                .ok_or("The tree's answer is incomplete")?;
            Ok((nodes, frame, tree["protocol"] == 2))
        })
        .await;
        let observed = report.step("Interface tree", tree, true, write);
        if let Some((nodes, frame, _)) = observed {
            write(&format!(
                "Nodes: {nodes}. FrameLayout: {}",
                if frame {
                    "found"
                } else {
                    "not found"
                }
            ));
        }
        let info = until(stop, async {
            let value = rpc(
                route,
                json!({"jsonrpc":"2.0","id":"diagnostic","method":"deviceInfo","params":[]}),
            )
            .await?;
            validate_info(&value).ok_or("DeviceInfo's response is incomplete".into())
        })
        .await;
        if let Some((width, height, sdk)) =
            report.step("Device information", info, true, write)
        {
            write(&format!("Screen. {width} × {height}, Android SDK {sdk}"));
        }
        let rpc_mean = latency(
            "RPC",
            stop,
            || async {
                let response = rpc(
                    route,
                    json!({"jsonrpc":"2.0","id":"latency","method":"deviceInfo","params":[]}),
                )
                .await?;
                require(
                    validate_info(&response).is_some(),
                    "incomplete response to deviceInfo",
                )
            },
            write,
        )
        .await;
        let rpc_mean = report.step("Five RPC samples", rpc_mean, true, write);
        if let (Some(adb), Some(rpc)) = (adb_mean, rpc_mean) {
            let level = match quality(adb, rpc) {
                Quality::Stable => "stable",
                Quality::Marginal => "delayed",
                Quality::Unstable => "unstable",
            };
            write(&format!("Communications assessment: {level}"));
        }
        if assignment.options.mode == Mode::Interactive && !stop.is_cancelled() {
            if observed.is_some_and(|(_, _, confirmed)| !confirmed) {
                report.step::<()>(
                    "Interactive protocol",
                    Err("Update your Android agent".into()),
                    true,
                    write,
                );
            }
            if report.failed == 0 {
                interactive(app, assignment, route, stop, &mut report, write).await?;
            } else {
                write(
                    "Interactive stage missed: mandatory communications and agent checks failed",
                );
            }
        }
        Ok(())
    }
    .await;
    result?;
    if stop.is_cancelled() {
        return Err("Diagnosis stopped".into());
    }
    report.finish()
}

fn validate_info(value: &Value) -> Option<(u64, u64, u64)> {
    let number = |field: &str| value[field].as_u64().filter(|value| *value > 0);
    Some((
        number("displayWidth")?,
        number("displayHeight")?,
        number("sdkInt")?,
    ))
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let assignment: Assignment = serde_json::from_value(config["device_diagnostic"].clone())
        .map_err(|_| "Diagnostic parameters are missing or damaged".to_owned())?;
    assignment.options.validate()?;
    let folder = app.path().app_data_dir().map_err(err)?;
    let db =
        rusqlite::Connection::open(PathBuf::from(folder).join("materials.sqlite3")).map_err(err)?;
    db.busy_timeout(Duration::from_secs(4)).map_err(err)?;
    let db = std::sync::Mutex::new(db);
    let mut write = |line: &str| {
        if let Err(error) = activity::task_message(&db.lock().unwrap(), id, session, line) {
            log::warn!("Diagnostics of the task {id}: {error}");
        }
    };
    diagnostics(app, &assignment, stop, &mut write).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_thresholds_and_reply_proof() {
        assert_eq!(quality(199.9, 499.9), Quality::Stable);
        assert_eq!(quality(200.0, 499.9), Quality::Marginal);
        assert_eq!(quality(100.0, 500.0), Quality::Marginal);
        assert_eq!(quality(500.0, 499.9), Quality::Unstable);
        assert_eq!(quality(499.9, 2000.0), Quality::Unstable);
        assert_eq!(
            decode_reply(b"{\"result\":\"ready\"}\n", &json!({})).unwrap(),
            "ready"
        );
        assert!(decode_reply(b"{\"result\":\"ready\"}", &json!({})).is_err());
        assert!(decode_reply(
            b"{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":true}\n",
            &json!({"jsonrpc":"2.0","id":4})
        )
        .is_err());
        assert!(validate_info(&json!({"displayWidth":0,"displayHeight":10,"sdkInt":35})).is_none());
    }

    #[tokio::test]
    async fn latency_collects_each_probe_without_assigning_quality_after_loss() {
        let token = CancellationToken::new();
        let mut probes = 0;
        let mut lines = Vec::new();
        let result = latency(
            "ADB",
            &token,
            || {
                probes += 1;
                std::future::ready(require(probes != 2, "time-out"))
            },
            &mut |line| lines.push(line.to_owned()),
        )
        .await;
        assert_eq!(probes, 2);
        assert_eq!(lines.len(), 2);
        assert!(result.unwrap_err().contains("1 of 5"));
    }

    #[test]
    fn launcher_uses_only_one_component_in_the_requested_package() {
        assert_eq!(
            launcher_component("priority=0\na.b/.Home", "a.b"),
            Some("a.b/.Home")
        );
        assert_eq!(launcher_component("a.c/.Home", "a.b"), None);
        assert_eq!(launcher_component("a.b/.One\na.b/.Two", "a.b"), None);
        assert_eq!(launcher_component("a.b/.One;ignored", "a.b"), None);
    }
    #[tokio::test]
    async fn routed_socket_selects_transport_and_opens_no_forward_before_a_refused_permit() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let route = AgentRoute {
            port: listener.local_addr().unwrap().port(),
            transport_id: 51,
        };
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            for expected in ["host:transport-id:51", SOCKET] {
                let mut prefix = [0u8; 4];
                socket.read_exact(&mut prefix).await.unwrap();
                let len = usize::from_str_radix(std::str::from_utf8(&prefix).unwrap(), 16).unwrap();
                let mut message = vec![0; len];
                socket.read_exact(&mut message).await.unwrap();
                assert_eq!(message, expected.as_bytes());
                socket.write_all(b"OKAY").await.unwrap();
            }
            let (read, mut write) = socket.into_split();
            let mut read = BufReader::new(read);
            let _ = read_frame(&mut read).await.unwrap();
            write
                .write_all(b"{\"event\":\"device_diagnostic_tap_ready\"}\n")
                .await
                .unwrap();
            let mut after = String::new();
            assert_eq!(read.read_line(&mut after).await.unwrap(), 0);
        });
        let result = tap_rpc(route, json!({"action":"device_diagnostic_tap_v2"}), || {
            std::future::ready(Err("interrupted".into()))
        })
        .await;
        assert_eq!(result.unwrap_err(), "interrupted");
        server.await.unwrap();
    }
}
