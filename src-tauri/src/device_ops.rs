pub(crate) mod applications;
pub(crate) mod commands;
pub(crate) mod diagnosis;
pub(crate) mod switch_account;

pub(crate) use diagnosis::execute as execute_diagnostic;

use crate::{adb, task_settings, warmup::assignment};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Target {
    serial: String,
    transport: String,
    transport_id: u64,
    user: Option<String>,
}

pub(crate) enum DeveloperIoError {
    Transport(String),
    Operation(String),
}

impl std::fmt::Display for DeveloperIoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(message) | Self::Operation(message) => formatter.write_str(message),
        }
    }
}

fn identity<'a>(
    row: &'a adb::Device,
    cache: &'a HashMap<(String, String), String>,
) -> Option<&'a str> {
    if adb::is_wireless(&row.serial) {
        cache
            .get(&(row.serial.clone(), row.transport_id.clone()))
            .map(String::as_str)
    } else {
        Some(&row.serial)
    }
}

fn resolve(
    requested: &[String],
    rows: &[adb::Device],
    cache: &HashMap<(String, String), String>,
    users: &HashMap<String, String>,
) -> (Vec<Target>, assignment::Created) {
    let online: Vec<_> = rows
        .iter()
        .filter(|row| row.state == "device")
        .map(|row| row.serial.clone())
        .collect();
    let aliases: HashMap<String, String> = rows
        .iter()
        .filter(|row| row.state == "device" && adb::is_wireless(&row.serial))
        .filter_map(|row| Some((row.serial.clone(), identity(row, cache)?.to_owned())))
        .collect();
    let mut selected = HashSet::new();
    let mut issues = assignment::Created::default();
    let mut targets = Vec::new();
    for requested in requested
        .iter()
        .map(|serial| serial.trim())
        .filter(|serial| !serial.is_empty())
    {
        let physical = aliases.get(requested).map_or(requested, String::as_str);
        if !selected.insert(physical) {
            continue;
        }
        let found = rows
            .iter()
            .filter(|row| row.state == "device" && identity(row, cache) == Some(physical))
            .filter_map(|row| {
                Some((
                    row,
                    row.transport_id
                        .parse::<u64>()
                        .ok()
                        .filter(|value| *value > 0)?,
                ))
            })
            .max_by_key(|(row, id)| (row.usb, !adb::is_wireless(&row.serial), *id));
        match (
            found,
            assignment::scoped_android_user(physical, &online, &aliases, users),
        ) {
            (Some((row, transport_id)), Ok(user)) => targets.push(Target {
                serial: physical.into(),
                transport: row.serial.clone(),
                transport_id,
                user,
            }),
            (_, Err(error)) => issues.failed(physical, &error),
            (None, _) if online.iter().any(|serial| serial == requested) => {
                issues.failed(physical, "The current ADB connection was not confirmed")
            }
            (None, _) => issues.unavailable(physical),
        }
    }
    (targets, issues)
}

async fn read_rows() -> Result<Vec<adb::Device>, String> {
    adb::run(None, &["devices", "-l"])
        .await
        .map(|output| adb::parse_transport_list(&output))
}

async fn resolve_selected(
    app: &AppHandle,
    serials: &[String],
    profile: bool,
) -> Result<(Vec<Target>, assignment::Created), String> {
    let rows = read_rows().await?;
    let users = if profile {
        task_settings::work_users_snapshot(app)?
    } else {
        HashMap::new()
    };
    let cache = app.state::<adb::DeviceCache>();
    let cache = cache.0.lock().await;
    Ok(resolve(serials, &rows, &cache, &users))
}

impl Target {
    pub(crate) fn physical_serial(&self) -> &str { &self.serial }
    pub(crate) fn transport_serial(&self) -> &str { &self.transport }

    pub(crate) async fn validate_transport(&self, app: &AppHandle) -> Result<(), String> {
        self.verify(app, false).await
    }

    async fn on_developer_transport<T>(
        &self, app: &AppHandle, work: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, DeveloperIoError> {
        self.validate_transport(app).await.map_err(DeveloperIoError::Transport)?;
        let result = work.await;
        self.validate_transport(app).await.map_err(DeveloperIoError::Transport)?;
        result.map_err(DeveloperIoError::Operation)
    }

    pub(crate) async fn command_bytes(&self, app: &AppHandle, args: &[&str], timeout: Duration) -> Result<Vec<u8>, DeveloperIoError> {
        self.on_developer_transport(app, async {
            let output=tokio::time::timeout(timeout,tokio::process::Command::new(adb::executable())
                .arg("-t").arg(self.transport_id.to_string()).args(args).kill_on_drop(true).output()).await
                .map_err(|_|"Team execution time has expired".to_owned())?.map_err(|error|error.to_string())?;
            if !output.status.success() {return Err("The command of the device ended in error".into());}
            Ok(output.stdout)
        }).await
    }

    pub(crate) async fn screenshot(&self, app: &AppHandle) -> Result<Vec<u8>, DeveloperIoError> {
        let image=self.command_bytes(app,&["exec-out","screencap","-p"],Duration::from_secs(15)).await?;
        if !image.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(DeveloperIoError::Operation("The device didn't return the PNG".into()));
        }
        Ok(image)
    }

    pub(crate) async fn developer_rpc(&self, app: &AppHandle, request: serde_json::Value, timeout: Duration) -> Result<serde_json::Value,DeveloperIoError> {
        use tokio::io::AsyncWriteExt;
        self.on_developer_transport(app, async {
            let response=tokio::time::timeout(timeout,async {
                let route=diagnosis::AgentRoute{port:adb::server_port(),transport_id:self.transport_id};
                let mut socket=route.connect().await?;
                socket.write_all(format!("{request}\n").as_bytes()).await.map_err(|error|error.to_string())?;
                let mut reader=tokio::io::BufReader::new(socket);
                let frame=diagnosis::read_frame(&mut reader).await?;
                serde_json::from_slice::<serde_json::Value>(&frame).map_err(|error|error.to_string())
            }).await.map_err(|_|"Agent request timed out".to_owned())??;
            if response["id"]!=request["id"] {return Err("Agent returned a different request id".into());}
            if !response["error"].is_null(){return Err(response["error"].to_string());}
            response.get("result").cloned().ok_or("Missing agent result".into())
        }).await
    }

    async fn verify(&self, app: &AppHandle, profile: bool) -> Result<(), String> {
        let rows = read_rows().await?;
        let cache = app.state::<adb::DeviceCache>();
        let cache = cache.0.lock().await;
        let row = rows.iter().find(|row| {
            row.serial == self.transport
                && row.state == "device"
                && row.transport_id.parse::<u64>().ok() == Some(self.transport_id)
                && identity(row, &cache) == Some(self.serial.as_str())
        });
        if row.is_none() {
            return Err("The device connection has changed".into());
        }
        if profile {
            let (latest, _) = resolve(
                std::slice::from_ref(&self.serial),
                &rows,
                &cache,
                &task_settings::work_users_snapshot(app)?,
            );
            if latest.first().is_none_or(|target| target.user != self.user) {
                return Err("The purpose of the Android profile has changed".into());
            }
        }
        Ok(())
    }

    async fn adb(&self, args: &[&str], limit: Duration) -> Result<String, String> {
        adb::run_on_transport(self.transport_id, args, limit).await
    }

    async fn effective_user(&self) -> Result<u32, String> {
        match &self.user {
            Some(user) => crate::match_accounts::parse_user(user),
            None => crate::match_accounts::parse_user(
                &self
                    .adb(&["shell", "am", "get-current-user"], Duration::from_secs(6))
                    .await?,
            ),
        }
    }
}

pub(crate) async fn developer_target(app: &AppHandle, serial: &str) -> Result<Target, String> {
    if serial.trim().is_empty(){return Err("serial is required".into());}
    resolve_selected(app,&[serial.trim().into()],false).await?.0.into_iter().next()
        .ok_or("Device is not available".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_transport_for_a_physical_device_can_be_selected() {
        let rows=adb::parse_transport_list("List of devices attached\nA device usb:1-2 model:One transport_id:5\n192.0.2.5:5555 device model:One transport_id:19\n192.0.2.6:5555 device transport_id:20\nB unauthorized transport_id:12");
        let cache = [
            (("192.0.2.5:5555".into(), "19".into()), "A".into()),
            (("192.0.2.6:5555".into(), "1".into()), "OLD".into()),
        ]
        .into();
        let users = [("192.0.2.5:5555".into(), "10".into())].into();
        let (selected, issues) = resolve(
            &[
                "A".into(),
                "192.0.2.5:5555".into(),
                "192.0.2.6:5555".into(),
                "B".into(),
            ],
            &rows,
            &cache,
            &users,
        );
        assert_eq!(
            selected,
            vec![Target {
                serial: "A".into(),
                transport: "A".into(),
                transport_id: 5,
                user: Some("10".into())
            }]
        );
        assert_eq!(issues.errors.len(), 2);
    }

    #[test]
    fn wireless_mdns_requires_an_identity_for_the_live_transport() {
        let address = "Fixture._adb-tls-connect._tcp";
        let rows = adb::parse_transport_list(&format!("{address} device transport_id:19"));
        let mut cache = [((address.into(), "18".into()), "OLD".into())].into();
        let (targets, issues) = resolve(&[address.into()], &rows, &cache, &HashMap::new());
        assert!(targets.is_empty());
        assert_eq!(issues.failed_devices, [address]);
        assert!(issues.unavailable_devices.is_empty());

        cache.insert((address.into(), "19".into()), "REAL".into());
        let (targets, issues) = resolve(
            &[address.into(), "REAL".into()],
            &rows,
            &cache,
            &HashMap::new(),
        );
        assert!(issues.errors.is_empty());
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].serial, "REAL");
        assert_eq!(targets[0].transport_id, 19);
    }
}

fn reserve(db: &mut rusqlite::Connection, target: &Target, key: &str) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let busy: bool = tx
        .query_row(
            "SELECT EXISTS(
        SELECT 1 FROM warmup_tasks t LEFT JOIN profile_task_devices d ON d.task=t.id
        WHERE t.state IN ('running','cancelling') AND (t.serial IN (?1,?2) OR d.physical=?1 OR
            ((instr(t.serial,':')>0 OR instr(t.serial,'._adb-')>0) AND d.physical IS NULL))
        UNION ALL SELECT 1 FROM profile_leases WHERE serial IN (?1,?2))",
            rusqlite::params![target.serial, target.transport],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if busy {
        return Err("The device is occupied by another operation".into());
    }
    for serial in [&target.serial, &target.transport]
        .into_iter()
        .collect::<HashSet<_>>()
    {
        tx.execute(
            "INSERT INTO profile_leases(serial,run,pid) VALUES(?,?,?)",
            rusqlite::params![serial, key, std::process::id()],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub(crate) async fn with_device<T, F, Fut>(app: &AppHandle, target: Target, operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(Target) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let key = uuid::Uuid::new_v4().to_string();
    crate::materials::library(app.clone(), {
        let target = target.clone();
        let key = key.clone();
        move |lib| {
            crate::warmup::queue::initialize(&lib.db)?;
            reserve(&mut lib.db, &target, &key)
        }
    })
    .await?;
    let outcome = operation(target).await;
    let release = crate::materials::library(app.clone(), move |lib| {
        lib.db
            .execute("DELETE FROM profile_leases WHERE run=?", [key])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await;
    match (outcome, release) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct ScopedTarget {
    device: Target,
    android_user: u32,
}

impl ScopedTarget {
    async fn verify(&self, app: &AppHandle) -> Result<(), String> {
        self.device.verify(app, true).await?;
        if self.device.effective_user().await? != self.android_user {
            return Err("The current Android profile has changed".into());
        }
        Ok(())
    }
}

async fn scoped_selection(
    app: &AppHandle,
    serials: &[String],
) -> Result<(Vec<ScopedTarget>, assignment::Created), String> {
    if serials.is_empty() {
        return Err("Choose at least one device".into());
    }
    let (targets, mut issues) = resolve_selected(app, serials, true).await?;
    let mut scoped = Vec::new();
    for device in targets {
        match device.effective_user().await {
            Ok(android_user) => scoped.push(ScopedTarget {
                device,
                android_user,
            }),
            Err(error) => issues.failed(&device.serial, &error),
        }
    }
    Ok((scoped, issues))
}

#[derive(Default)]
pub struct Confirmations(std::sync::Mutex<HashMap<String, (String, Vec<u8>, std::time::Instant)>>);

fn issue_confirmation(
    app: &AppHandle,
    kind: &str,
    value: &impl Serialize,
) -> Result<String, String> {
    let state = app.state::<Confirmations>();
    let mut records = state.0.lock().map_err(|e| e.to_string())?;
    let now = std::time::Instant::now();
    records.retain(|_, (_, _, created)| now.duration_since(*created) < Duration::from_secs(600));
    let token = uuid::Uuid::new_v4().to_string();
    records.insert(
        token.clone(),
        (
            kind.into(),
            serde_json::to_vec(value).map_err(|e| e.to_string())?,
            now,
        ),
    );
    Ok(token)
}

fn use_confirmation(
    app: &AppHandle,
    kind: &str,
    token: &str,
    value: &impl Serialize,
) -> Result<(), String> {
    let state = app.state::<Confirmations>();
    let wanted = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let found = state.0.lock().map_err(|e| e.to_string())?.remove(token);
    match found {
        Some((used_kind, old, created))
            if used_kind == kind
                && old == wanted
                && created.elapsed() < Duration::from_secs(600) =>
        {
            Ok(())
        }
        _ => Err("Confirmation is outdated or already in use.".into()),
    }
}
