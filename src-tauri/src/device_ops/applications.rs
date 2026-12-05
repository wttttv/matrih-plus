mod apk_manifest;

use super::{scoped_selection, with_device, ScopedTarget};
use crate::{
    materials::library,
    warmup::{assignment::Created, Platform},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const COMMAND_LIMIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Open,
    Stop,
    Clear,
    Uninstall,
    Install,
}

#[derive(Clone, Deserialize)]
pub struct Request {
    serials: Vec<String>,
    platform: Platform,
    action: Action,
    #[serde(default)]
    package: Option<String>,
    #[serde(default)]
    files: Vec<PathBuf>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Apk {
    path: PathBuf,
    name: String,
    hash: String,
    #[serde(default)]
    package: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Plan {
    targets: Vec<ScopedTarget>,
    action: Action,
    package: Option<String>,
    files: Vec<Apk>,
    platform: Platform,
}

#[derive(Serialize)]
pub struct Preview {
    plan: Plan,
    issues: Created,
    token: String,
}

#[derive(Serialize)]
struct DeviceResult {
    serial: String,
    status: &'static str,
    message: String,
}

#[derive(Serialize)]
pub struct Outcome {
    created: Created,
    results: Vec<DeviceResult>,
}

#[tauri::command]
pub async fn pick_device_apks() -> Result<Vec<PathBuf>, String> {
    let files = rfd::AsyncFileDialog::new()
        .add_filter("APK Android", &["apk"])
        .pick_files()
        .await;
    Ok(files
        .unwrap_or_default()
        .into_iter()
        .map(|file| file.path().to_owned())
        .collect())
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn apk_file(path: &Path) -> Result<Apk, String> {
    if !path.is_absolute()
        || !path
            .extension()
            .and_then(|p| p.to_str())
            .is_some_and(|p| p.eq_ignore_ascii_case("apk"))
    {
        return Err("Select a .apk file".into());
    }
    let meta = tokio::fs::symlink_metadata(path).await.map_err(err)?;
    if !meta.is_file() {
        return Err("The APK should be a regular file".into());
    }
    let name = path
        .file_name()
        .and_then(|p| p.to_str())
        .ok_or("The incorrect APK name")?
        .into();
    let (snapshot, hash) = snapshot(path).await?;
    let package = manifest_package(&snapshot.0).await?;
    Ok(Apk {
        path: path.to_owned(),
        name,
        hash,
        package,
    })
}

async fn manifest_package(path: &Path) -> Result<String, String> {
    let inspect = async {
        let archive = tokio::process::Command::new("/usr/bin/unzip")
            .arg("-tqq")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
            .map_err(err)?;
        if !archive.success() {
            return Err("APK contains corrupted records".into());
        }
        let mut process = tokio::process::Command::new("/usr/bin/unzip")
            .arg("-p")
            .arg(path)
            .arg("AndroidManifest.xml")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(err)?;
        let limit = 2 * 1024 * 1024;
        let mut manifest = Vec::new();
        process
            .stdout
            .take()
            .ok_or("No flow of APK manifesto")?
            .take(limit + 1)
            .read_to_end(&mut manifest)
            .await
            .map_err(err)?;
        if manifest.len() as u64 > limit || !process.wait().await.map_err(err)?.success() {
            return Err("Failed to read the APK manifesto".into());
        }
        apk_manifest::package(&manifest).ok_or("Incorrect AndroidManifest.xml".into())
    };
    tokio::time::timeout(Duration::from_secs(15), inspect)
        .await
        .map_err(|_| "The APK check exceeded 15 seconds".to_owned())?
}

struct StagedApk(PathBuf);
impl Drop for StagedApk {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn snapshot(path: &Path) -> Result<(StagedApk, String), String> {
    let name = std::env::temp_dir().join(format!("matrih-device-{}.apk", uuid::Uuid::new_v4()));
    let mut input = tokio::fs::File::open(path).await.map_err(err)?;
    let mut output = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&name)
        .await
        .map_err(err)?;
    let staged = StagedApk(name);
    let mut buffer = vec![0u8; 65536];
    let mut hash = Sha256::new();
    loop {
        let count = input.read(&mut buffer).await.map_err(err)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        output.write_all(&buffer[..count]).await.map_err(err)?;
    }
    output.flush().await.map_err(err)?;
    Ok((staged, format!("{:x}", hash.finalize())))
}

async fn stage(file: &Apk) -> Result<StagedApk, String> {
    let (staged, hash) = snapshot(&file.path).await?;
    if hash != file.hash {
        return Err("APK file changed after confirmation".into());
    }
    Ok(staged)
}

impl Request {
    fn checked_package(&self) -> Result<Option<String>, String> {
        match (self.action, self.package.as_deref().map(str::trim)) {
            (Action::Install, None) => Ok(None),
            (Action::Install, _) => Err("To install, select APK files".into()),
            (_, Some(name)) if crate::custom_scripts::package_name(name) => Ok(Some(name.into())),
            _ => Err("Enter the name of the Android package".into()),
        }
    }

    async fn prepare(self, app: &AppHandle) -> Result<Preview, String> {
        if !crate::feed::api::supported_platforms().contains(&self.platform.name()) {
            return Err("Platform unavailable".into());
        }
        let package = self.checked_package()?;
        if (self.action == Action::Install) != (!self.files.is_empty()) {
            return Err("APK files can only be selected for installation".into());
        }
        let (targets, issues) = scoped_selection(app, &self.serials).await?;
        let mut files = Vec::new();
        for path in self.files {
            if files.iter().any(|file: &Apk| file.path == path) {
                continue;
            }
            files.push(apk_file(&path).await?);
        }
        Ok(Preview {
            plan: Plan {
                targets,
                action: self.action,
                package,
                files,
                platform: self.platform,
            },
            issues,
            token: String::new(),
        })
    }
}

#[tauri::command]
pub async fn preview_device_apps(app: AppHandle, request: Request) -> Result<Preview, String> {
    let mut preview = request.prepare(&app).await?;
    preview.token = super::issue_confirmation(&app, "applications", &preview.plan)?;
    Ok(preview)
}

#[tauri::command]
pub async fn run_device_apps(
    app: AppHandle,
    request: Request,
    expected: Plan,
    token: String,
) -> Result<Outcome, String> {
    let Preview { plan, issues, .. } = request.prepare(&app).await?;
    if plan != expected {
        return Err("Appointments have changed.".into());
    }
    super::use_confirmation(&app, "applications", &token, &plan)?;
    let tracker = app.state::<crate::Sessions>().tasks.clone();
    tracker
        .spawn(async move {
            if plan.action == Action::Install {
                let created = create_installations(app, plan, issues).await?;
                return Ok(Outcome {
                    created,
                    results: Vec::new(),
                });
            }
            let package = plan.package.ok_or("No application packet specified")?;
            let action = plan.action;
            let results = futures_util::stream::iter(plan.targets.into_iter().map(|target| {
                let app = app.clone();
                let package = package.clone();
                async move {
                    let serial = target.device.serial.clone();
                    let result = with_device(&app, target.device.clone(), |_| {
                        perform(&app, &target, action, &package)
                    })
                    .await;
                    match result {
                        Ok(message) => DeviceResult {
                            serial,
                            status: "ok",
                            message,
                        },
                        Err(message) => DeviceResult {
                            serial,
                            status: "failed",
                            message,
                        },
                    }
                }
            }))
            .buffered(6)
            .collect()
            .await;
            Ok(Outcome {
                created: issues,
                results,
            })
        })
        .await
        .map_err(err)?
}

use futures_util::StreamExt;

async fn create_installations(
    app: AppHandle,
    plan: Plan,
    mut issues: Created,
) -> Result<Created, String> {
    library(app,move|lib|{
        crate::warmup::queue::initialize(&lib.db)?;
        for target in plan.targets{
            for file in plan.files.iter().rev(){
                let config=json!({"script":"install","platform":plan.platform,"apk_install":{"target":target,"file":file}}).to_string();
                issues.insert(&lib.db,&target.device.serial,&config,0,|db,id|{
                    db.execute("INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",rusqlite::params![id,config])
                        .map(|_|()).map_err(err)
                });
            }
        }
        Ok(issues)
    }).await
}

async fn perform(
    app: &AppHandle,
    target: &ScopedTarget,
    action: Action,
    package: &str,
) -> Result<String, String> {
    target.verify(app).await?;
    let user = target.android_user.to_string();
    match action {
        Action::Open => {
            let resolved = target
                .device
                .adb(
                    &[
                        "shell",
                        "cmd",
                        "package",
                        "resolve-activity",
                        "--brief",
                        "--user",
                        &user,
                        "-a",
                        "android.intent.action.MAIN",
                        "-c",
                        "android.intent.category.LAUNCHER",
                        "-p",
                        package,
                    ],
                    COMMAND_LIMIT,
                )
                .await?;
            let component = super::diagnosis::launcher_component(&resolved, package)
                .ok_or("Application launch point not available")?;
            target.verify(app).await?;
            let response = target
                .device
                .adb(
                    &[
                        "shell", "am", "start", "-W", "--user", &user, "-n", component,
                    ],
                    COMMAND_LIMIT,
                )
                .await?;
            validate_am(&response)?;
            let top=target.device.adb(&["shell","dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'"],COMMAND_LIMIT).await?;
            if !crate::match_accounts::foreground_matches(&top, package, target.android_user) {
                return Err("The application did not confirm the entry to the foreground".into());
            }
            Ok("Application is open".into())
        }
        Action::Stop => {
            let response = target
                .device
                .adb(
                    &["shell", "am", "force-stop", "--user", &user, package],
                    COMMAND_LIMIT,
                )
                .await?;
            validate_am(&response)?;
            Ok("Application stopped".into())
        }
        Action::Clear | Action::Uninstall => {
            let operation = if action == Action::Clear {
                "clear"
            } else {
                "uninstall"
            };
            let response = target
                .device
                .adb(
                    &["shell", "pm", operation, "--user", &user, package],
                    COMMAND_LIMIT,
                )
                .await?;
            confirm_success(&response)?;
            Ok(if action == Action::Clear {
                "Data cleared"
            } else {
                "Appendix removed"
            }
            .into())
        }
        Action::Install => Err("Installation is carried out in line".into()),
    }
}

fn validate_am(output: &str) -> Result<(), String> {
    if output.lines().any(|line| {
        let line = line.trim();
        line.starts_with("Error")
            || line.contains("Exception")
            || line.contains("Permission Denial")
            || line.starts_with("SecurityException")
            || line.starts_with("Status: timeout")
    }) {
        Err(output.into())
    } else {
        Ok(())
    }
}

fn confirm_success(output: &str) -> Result<(), String> {
    let lines: Vec<_> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.last() == Some(&"Success")
        && !lines
            .iter()
            .any(|line| line.starts_with("Failure") || line.starts_with("Error"))
    {
        Ok(())
    } else if output.is_empty() {
        Err("Android has not confirmed the implementation".into())
    } else {
        Err(output.into())
    }
}

#[derive(Deserialize)]
struct Install {
    target: ScopedTarget,
    file: Apk,
}

pub(crate) async fn execute_install(
    app: &AppHandle,
    config: Value,
    stop: &CancellationToken,
) -> Result<String, String> {
    let install: Install = serde_json::from_value(config["apk_install"].clone()).map_err(err)?;
    let operation = async {
        install.target.verify(app).await?;
        let staged = stage(&install.file).await?;
        install.target.verify(app).await?;
        let user = install.target.android_user.to_string();
        let path = staged.0.to_str().ok_or("Failed to prepare APKK")?;
        let response = install
            .target
            .device
            .adb(
                &["install", "--user", &user, "-r", "-t", path],
                Duration::from_secs(600),
            )
            .await?;
        confirm_success(&response)?;
        Ok(format!("Installed: {}", install.file.name))
    };
    tokio::select! {biased;
        _=stop.cancelled()=>Err("Installation stopped. If Android has already started installation, check the result.".into()),
        result=operation=>result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parser_distinguishes_exact_success_failure_and_partial_output() {
        assert!(confirm_success("Performing Streamed Install\nSuccess").is_ok());
        assert!(confirm_success("Failure [INSTALL_FAILED_USER_RESTRICTED]").is_err());
        assert!(confirm_success("Error: failed\nSuccess").is_err());
        assert!(confirm_success("Success: maybe").is_err());
        assert!(validate_am("Status: timeout").is_err());
        assert!(validate_am("Status: ok").is_ok());
    }

    #[tokio::test]
    async fn staging_holds_verified_bytes_across_changes_and_removes_its_file() {
        let source =
            std::env::temp_dir().join(format!("matrih-apk-fixture-{}", uuid::Uuid::new_v4()));
        tokio::fs::write(&source, b"fixture").await.unwrap();
        let file = Apk {
            path: source.clone(),
            name: "test.apk".into(),
            hash: format!("{:x}", Sha256::digest(b"fixture")),
            package: "example.app".into(),
        };
        let staged = stage(&file).await.unwrap();
        let path = staged.0.clone();
        tokio::fs::write(&source, b"swapped").await.unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"fixture");
        assert!(stage(&file).await.is_err());
        drop(staged);
        assert!(!path.exists());
        std::fs::remove_file(source).unwrap();
    }
    #[tokio::test]
    async fn reads_binary_manifest_from_the_same_snapshot_that_was_hashed() {
        let available = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/Matrih-Phone.apk");
        let file = apk_file(&available).await.unwrap();
        assert_eq!(file.package, "local.matrih.plus");
        assert!(apk_manifest::package(b"<manifest package='fake.package'/>").is_none());
        assert!(apk_manifest::package(&[3, 0, 8, 0, 8, 0, 0, 0]).is_none());
        let mut manifest = tokio::process::Command::new("/usr/bin/unzip")
            .arg("-p")
            .arg(&available)
            .arg("AndroidManifest.xml")
            .output()
            .await
            .unwrap()
            .stdout;
        let mut at = 8;
        let mut depth = 0;
        while at < manifest.len() {
            let tag = u16::from_le_bytes(manifest[at..at + 2].try_into().unwrap());
            let header = u16::from_le_bytes(manifest[at + 2..at + 4].try_into().unwrap()) as usize;
            let size = u32::from_le_bytes(manifest[at + 4..at + 8].try_into().unwrap()) as usize;
            if (tag, depth) == (0x0102, 1) || (tag, depth) == (0x0103, 2) {
                manifest[at + header + 4..at + header + 8]
                    .copy_from_slice(&0xfffffff0_u32.to_le_bytes());
            }
            if tag == 0x0102 {
                depth += 1;
            }
            if tag == 0x0103 {
                depth -= 1;
            }
            at += size;
        }
        assert!(apk_manifest::package(&manifest).is_none());
    }
}
