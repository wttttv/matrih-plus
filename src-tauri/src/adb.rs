use serde::Serialize;
use std::{path::PathBuf, process::Stdio, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::Command,
    time::{sleep, timeout},
};

pub fn executable() -> PathBuf {
    let mut paths: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|value| {
            std::env::split_paths(&value)
                .map(|p| p.join("adb"))
                .collect()
        })
        .unwrap_or_default();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(path) = std::env::var_os(var) {
            paths.push(PathBuf::from(path).join("platform-tools/adb"));
        }
    }
    paths.extend(["/opt/homebrew/bin/adb", "/usr/local/bin/adb"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(home).join("Library/Android/sdk/platform-tools/adb"));
    }
    paths
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| "adb".into())
}

pub async fn run_as_user(serial:Option<&str>,args:&[&str],user:Option<&str>)->Result<String,String>{
    run_as_user_timeout(serial,args,user,Duration::from_secs(12)).await
}

pub(crate) async fn run_as_user_timeout(
    serial:Option<&str>,args:&[&str],user:Option<&str>,limit:Duration
)->Result<String,String>{
    let user=crate::task_settings::current_host_user(user).await?;
    let offset=if args.starts_with(&["shell","am"]) && args.len()>=3 {Some(3)}
        else if args.starts_with(&["shell","pm","list","packages"]){Some(4)}else{None};
    if let (Some(id),Some(offset))=(user.filter(|_|!args.contains(&"--user")),offset){
        let id=id.to_string();
        let mut scoped=args[..offset].to_vec();
        scoped.extend(["--user",id.as_str()]);
        scoped.extend_from_slice(&args[offset..]);
        return run_timeout(serial,&scoped,limit).await;
    }
    run_timeout(serial,args,limit).await
}

pub async fn run(serial: Option<&str>, args: &[&str]) -> Result<String, String> {
    run_timeout(serial,args,Duration::from_secs(12)).await
}

async fn run_timeout(serial: Option<&str>, args: &[&str], limit:Duration) -> Result<String, String> {
    run_target(serial.map(|id| ("-s",id)),args,limit).await
}

pub(crate) async fn run_on_transport(id:u64,args:&[&str],limit:Duration)->Result<String,String>{
    run_target(Some(("-t",&id.to_string())),args,limit).await
}

async fn run_target(target:Option<(&str,&str)>,args:&[&str],limit:Duration)->Result<String,String>{
    let mut cmd = Command::new(executable());
    if let Some((flag,id)) = target {
        cmd.args([flag,id]);
    }
    let out = timeout(
        limit,
        cmd.args(args)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| format!("ADB did not respond to {} seconds",limit.as_secs()))?
    .map_err(|e| format!("Android Platform Tools (adb): {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[derive(Clone, Serialize)]
pub struct Device {
    pub serial: String,
    pub real_serial: String,
    pub model: String,
    pub state: String,
    pub usb: bool,
    pub transport_id: String,
}

#[derive(Default)]
pub struct DeviceCache(pub(crate) tokio::sync::Mutex<std::collections::HashMap<(String, String), String>>);

fn identify(result: &str) -> Option<String> {
    for tag in ["S1:", "S2:", "S3:", "S4:"] {
        let Some(value) = result
            .lines()
            .find_map(|line| line.strip_prefix(tag))
            .map(str::trim)
        else {
            continue;
        };
        let lower = value.to_ascii_lowercase();
        if [
            "",
            "unknown",
            "null",
            "none",
            "0",
            "00000000",
            "0000000000000000",
        ]
        .contains(&lower.as_str())
            || [
                "error:",
                "you should run",
                "glogin",
                "authentication",
                "not authorized",
                "unauthorized",
                "permission denied",
                "device offline",
                "device not found",
            ]
            .iter()
            .any(|s| lower.contains(s))
        {
            continue;
        }
        match tag {
            "S3:" => return Some(format!("aid_{value}")),
            "S4:" => {
                let mac = value.replace(':', "");
                if mac.len() == 12 && mac.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Some(format!("mac_{mac}"));
                }
            }
            _ => return Some(value.to_string()),
        }
    }
    None
}

const IDENTITY_QUERY: &str = r#"echo "S1:$(getprop ro.serialno)"; echo "S2:$(getprop ro.boot.serialno)"; echo "S3:$(settings get secure android_id)"; echo "S4:$(cat /sys/class/net/wlan0/address 2>/dev/null)""#;

pub(crate) fn is_wireless(serial: &str) -> bool {
    serial.contains(':') || serial.contains("._adb-")
}

pub(crate) async fn wireless_identity(serial: &str) -> Result<Option<String>, String> {
    run(Some(serial), &["shell", IDENTITY_QUERY]).await.map(|result| identify(&result))
}

pub(crate) fn parse_transport_list(output:&str)->Vec<Device>{
    output.lines()
        .filter(|line|!line.starts_with("List of devices")&&!line.starts_with('*'))
        .filter_map(|line| {
            let mut fields=line.split_whitespace();
            let serial=fields.next()?;
            let state=fields.next()?;
            let mut model=serial;
            let mut transport_id="";
            let mut usb=false;
            for field in fields {
                if let Some(value)=field.strip_prefix("model:"){model=value;}
                if let Some(value)=field.strip_prefix("transport_id:"){transport_id=value;}
                usb|=field.starts_with("usb:");
            }
            Some(Device{serial:serial.into(),real_serial:serial.into(),model:model.replace('_'," "),
                state:state.into(),usb,transport_id:transport_id.into()})
        }).collect()
}

#[tauri::command]
pub async fn devices(
    app:tauri::AppHandle,
    cache: tauri::State<'_, DeviceCache>,
    snapshot: Option<String>,
) -> Result<Vec<Device>, String> {
    let mut cache = cache.0.lock().await;
    let output = match snapshot {
        Some(rows) => rows,
        None => run(None, &["devices", "-l"]).await?,
    };
    let rows=parse_transport_list(&output);
    cache.retain(|(serial, epoch), _| {
        rows.iter().any(|d| d.state == "device" && &d.serial == serial && &d.transport_id == epoch)
    });
    let mut devices: Vec<Device> = Vec::new();
    for mut device in rows {
        if is_wireless(&device.serial) {
            device.real_serial = format!(
                "{}_{}",
                if device.state == "unauthorized" {
                    "auth_required"
                } else {
                    "pending_auth"
                },
                device.serial
            );
        }
        if device.state == "device" && is_wireless(&device.serial) {
            let key = (device.serial.clone(), device.transport_id.clone());
            if let Some(id) = cache.get(&key) {
                device.real_serial = id.clone();
            } else if let Some(transport_id) = device.transport_id.parse::<u64>().ok().filter(|id| *id > 0) {
                if let Ok(result) = run_on_transport(transport_id, &["shell", IDENTITY_QUERY], Duration::from_secs(12)).await {
                    if let Some(id) = identify(&result) {
                        crate::task_settings::remember_alias(&app, &device.serial, &id)?;
                        cache.insert(key, id.clone());
                        device.real_serial = id;
                    }
                }
            }
        }
        devices.push(device);
    }
    drop(cache);
    let known=devices.iter().filter(|d|d.state=="device").flat_map(|d|[d.real_serial.clone(),d.serial.clone()]).collect();
    crate::activity::remember_devices(app,known).await;
    Ok(devices)
}

#[derive(Default)]
pub struct OnlineDevices(pub tokio::sync::Mutex<Vec<String>>, pub tokio::sync::Mutex<std::collections::HashMap<String,String>>);

pub(crate) fn server_port()->u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|value|value.parse::<u16>().ok()).unwrap_or(5037)
}

async fn track(app: &AppHandle) -> Option<()> {
    let mut socket = TcpStream::connect(("127.0.0.1", server_port())).await.ok()?;
    socket.write_all(b"0014host:track-devices-l").await.ok()?;
    let mut header = [0u8; 4];
    socket.read_exact(&mut header).await.ok()?;
    if &header != b"OKAY" {
        return None;
    }
    loop {
        socket.read_exact(&mut header).await.ok()?;
        let len = usize::from_str_radix(std::str::from_utf8(&header).ok()?, 16).ok()?;
        let mut frame = vec![0; len];
        socket.read_exact(&mut frame).await.ok()?;
        let mut serials = Vec::new();
        let mut names = std::collections::HashMap::new();
        for line in String::from_utf8_lossy(&frame).lines() {
            let mut fields=line.split_whitespace();
            let Some(serial)=fields.next() else { continue; };
            if fields.next()!=Some("device") {continue;}
            let name=fields.find_map(|field|field.strip_prefix("model:")).unwrap_or(serial);
            names.insert(serial.to_string(), name.replace('_'," "));
            serials.push(serial.to_string());
        }
        crate::activity::remember_devices(app.clone(),serials.clone()).await;
        *app.state::<OnlineDevices>().1.lock().await = names;
        *app.state::<OnlineDevices>().0.lock().await = serials;
        let _ = app.emit(
            "devices-changed",
            String::from_utf8_lossy(&frame).into_owned(),
        );
    }
}

pub async fn watch(app: AppHandle) {
    loop {
        track(&app).await;
        app.state::<OnlineDevices>().0.lock().await.clear();
        sleep(Duration::from_secs(3)).await;
    }
}

#[tauri::command]
pub async fn replace_text(serial: String, text: String) -> Result<bool, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if text.len() > 64 * 1024 {
        return Err("You can enter up to 64 KB of text at a time".into());
    }
    let ime = run(
        Some(&serial),
        &["shell", "settings", "get", "secure", "default_input_method"],
    )
    .await?;
    if ime != "local.matrih.plus/.FastInputIME" {
        return Ok(false);
    }
    let encoded = STANDARD.encode(text.as_bytes());

    let response = run(
        Some(&serial),
        &[
            "shell",
            "am",
            "broadcast",
            "-a",
            "ADB_SET_TEXT",
            "-p",
            "local.matrih.plus",
            "--es",
            "text",
            if encoded.is_empty() { "''" } else { &encoded },
        ],
    )
    .await?;
    if !response.contains("Broadcast completed:") {
        return Err(format!(
            "Android has not confirmed the command's processing: {response}"
        ));
    }
    Ok(response.contains("result=-1"))
}

#[tauri::command]
pub async fn prepare_keyboard(app: AppHandle, serial: String) -> Result<(), String> {
    const IME: &str = "local.matrih.plus/.FastInputIME";
    let active = || {
        run(
            Some(&serial),
            &["shell", "settings", "get", "secure", "default_input_method"],
        )
    };
    install_companion(&app, &serial, false).await?;
    if active().await? == IME {
        return Ok(());
    }
    run(Some(&serial), &["shell", "ime", "enable", IME]).await?;
    run(Some(&serial), &["shell", "ime", "set", IME]).await?;
    if active().await? != IME {
        return Err("Android did not choose FastInputIME".into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum CompanionDestination<'a> {
    Serial(&'a str),
    Transport(u64),
}

impl CompanionDestination<'_> {
    async fn adb(self, args:&[&str], limit:Duration) -> Result<String,String> {
        match self {
            Self::Serial(serial) => run_timeout(Some(serial),args,limit).await,
            Self::Transport(id) => run_on_transport(id,args,limit).await,
        }
    }
}

async fn install_companion_apk(app: &AppHandle, target: CompanionDestination<'_>, agent: bool) -> Result<bool, String> {
    use sha2::{Digest, Sha256};
    use tauri::{path::BaseDirectory, Manager};
    let (package, resource) = if agent {
        ("local.matrih.plus.test", "resources/Matrih-Phone-Agent.apk")
    } else {
        ("local.matrih.plus", "resources/Matrih-Phone.apk")
    };
    let file = app
        .path()
        .resolve(resource, BaseDirectory::Resource)
        .map_err(|e| e.to_string())?;
    let bytes = tokio::fs::read(&file)
        .await
        .map_err(|e| format!("Reading {resource}: {e}"))?;
    let expected = format!("{:x}", Sha256::digest(&bytes));
    let check = format!(
        r#"p=$(pm path {package} | sed -n '1s/^package://p'); if [ -n "$p" ]; then sha256sum "$p"; fi"#
    );
    if target.adb(&["shell", &check],Duration::from_secs(12))
        .await?
        .split_whitespace()
        .next()
        == Some(expected.as_str())
    {
        return Ok(false);
    }
    let output = target.adb(
        &[
            "install",
            "-r",
            "-t",
            file.to_str().ok_or("APK's Inadmissible Way")?,
        ], Duration::from_secs(12),
    )
    .await?;
    if !output.contains("Success")
        || target.adb(&["shell", &check],Duration::from_secs(12))
            .await?
            .split_whitespace()
            .next()
            != Some(expected.as_str())
    {
        return Err(format!(
            "Android has not confirmed the installation of {package}: {output}"
        ));
    }
    Ok(true)
}

pub(crate) async fn install_companion_on_transport(app:&AppHandle, id:u64, agent:bool) -> Result<bool,String> {
    install_companion_apk(app,CompanionDestination::Transport(id),agent).await
}

pub(crate) async fn install_companion(app: &AppHandle, serial: &str, agent: bool) -> Result<(), String> {
    if install_companion_apk(app,CompanionDestination::Serial(serial),agent).await? && agent {
        // Android can leave an old instrumentation running with the previous DEX.
        let port: u16 = run(Some(serial), &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"])
            .await?.parse().map_err(|_| "Incorrect agent port")?;
        let stop = async {
            if agent_ready(port).await {
                let mut socket = TcpStream::connect(("127.0.0.1", port)).await.map_err(|e|e.to_string())?;
                socket.write_all(b"{\"action\":\"stop\"}\n").await.map_err(|e|e.to_string())?;
                for _ in 0..24 {
                    if !agent_ready(port).await { return Ok(()); }
                    sleep(Duration::from_millis(100)).await;
                }
                return Err("Previous version of the agent continues to work".to_string());
            }
            Ok(())
        }.await;
        let removed = run(Some(serial), &["forward","--remove",&format!("tcp:{port}")]).await;
        stop?;
        removed?;
    }
    Ok(())
}

async fn agent_ready(port: u16) -> bool {
    let request = async {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        socket.write_all(b"{\"action\":\"ping\"}\n").await.ok()?;
        let mut line = String::new();
        use tokio::io::AsyncBufReadExt;
        tokio::io::BufReader::new(socket.take(1024))
            .read_line(&mut line)
            .await
            .ok()?;
        let response: serde_json::Value = serde_json::from_str(&line).ok()?;
        Some(response["result"] == "ready")
    };
    timeout(Duration::from_millis(750), request)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

pub(crate) async fn start_phone_agent(serial: &str) -> Result<(), String> {
    start_phone_agent_until(serial, &tokio_util::sync::CancellationToken::new()).await
}

pub(crate) async fn start_phone_agent_until(
    serial: &str,
    stop: &tokio_util::sync::CancellationToken,
) -> Result<(), String> {
    if stop.is_cancelled() {
        return Ok(());
    }
    let port: u16 = run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "ADB did not allocate a port to an agent")?;
    let ready = async {
        if agent_ready(port).await { return Ok(false); }
        let out = run(Some(serial), &["shell","am instrument -w local.matrih.plus.test/local.matrih.plus.test.PhoneRunner </dev/null >/dev/null 2>&1 &"]).await?;
        if out.contains("Error") || out.contains("Exception") || out.contains("FAILED") { return Err(out); }
        for _ in 0..24 {
            if agent_ready(port).await { return Ok(true); }
            sleep(Duration::from_millis(250)).await;
        }
        Err("The Android agent didn't confirm readiness. Check if the Automator UI on the phone is free.".into())
    };
    // Keep the allocation and cleanup outside the cancellable readiness phase.
    let started = tokio::select! {
        biased;
        _ = stop.cancelled() => Ok(false),
        result = ready => result,
    };
    let result = async {
        if started? {
            const IME: &str = "local.matrih.plus/.FastInputIME";
            // Finish restoring the IME if the instrumentation restarted it.
            if run(Some(serial), &["shell", "settings", "get", "secure", "default_input_method"]).await? == IME {
                run(Some(serial), &["shell", "ime", "disable", IME]).await?;
                run(Some(serial), &["shell", "ime", "enable", IME]).await?;
                run(Some(serial), &["shell", "ime", "set", IME]).await?;
            }
        }
        Ok(())
    }.await;
    let _ = run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

#[tauri::command]
pub async fn open_companion(app: AppHandle, serial: String, agent: bool) -> Result<(), String> {
    install_companion(&app, &serial, false).await?;
    if agent {
        install_companion(&app, &serial, true).await?;
        start_phone_agent(&serial).await?;
    }
    let out = run(
        Some(&serial),
        &[
            "shell",
            "am",
            "start",
            "-W",
            "--activity-clear-top",
            "-n",
            "local.matrih.plus/.MainActivity",
        ],
    )
    .await?;
    if out.contains("Error") || out.contains("Exception") {
        return Err(out);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::identify;
    #[test]
    fn network_identity_uses_marked_candidates_in_order() {
        assert_eq!(
            identify("S2:boot\nS1:hardware\nS3:42").as_deref(),
            Some("hardware")
        );
        assert_eq!(
            identify("S1:unknown\nS2:boot\nS3:42").as_deref(),
            Some("boot")
        );
        assert_eq!(
            identify("S1:device offline\nS2:00000000\nS3:42").as_deref(),
            Some("aid_42")
        );
        assert_eq!(
            identify("S3:permission denied\nS4:aa:bb:cc:dd:ee:ff").as_deref(),
            Some("mac_aabbccddeeff")
        );
        assert!(identify("S1:ERROR: not authorized\nS2:none\nS3:null\nS4:short").is_none());
    }
}
