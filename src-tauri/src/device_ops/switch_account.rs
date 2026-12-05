use super::{
    diagnosis::{self, AgentRoute},
    scoped_selection, ScopedTarget,
};
use crate::{
    activity, adb,
    materials::library,
    warmup::{self, assignment, Platform},
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tauri::{AppHandle, Emitter};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

pub(crate) mod login;
pub(crate) mod follow_back;
pub(crate) mod profile_actions;
pub(crate) mod post_actions;
pub(crate) mod unfollow_all;
pub(crate) mod super_marketing;

const KIND: &str = "switch_account";
const AGENT_PROTOCOL: u64 = 3;
const ADB_LIMIT: Duration = Duration::from_secs(8);

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Options {
    platform: Platform,
    #[serde(default)]
    official_packages: Vec<String>,
    #[serde(default)]
    clone_package_prefix: String,
    #[serde(default)]
    account_id: Option<i64>,
    #[serde(default)]
    switch_account_method: String,
    #[serde(default)]
    rotate_proxy: bool,
    #[serde(default)]
    close_app: bool,
    #[serde(default)]
    min_interval: u64,
    #[serde(default)]
    max_interval: u64,
    #[serde(default)]
    before_task_custom_script_id: Option<i64>,
    #[serde(default)]
    before_task_wait_secs: u64,
    #[serde(default)]
    before_task_continue_on_error: bool,
    #[serde(default)]
    dialog_wait_time: u64,
}

impl Options {
    fn checked(mut self) -> Result<Self, String> {
        if !crate::feed::api::supported_platforms().contains(&self.platform.name()) {
            return Err("Platform unavailable".into());
        }
        let mut seen = HashSet::new();
        self.official_packages = self
            .official_packages
            .into_iter()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty() && seen.insert(p.clone()))
            .collect();
        self.clone_package_prefix = self.clone_package_prefix.trim().to_owned();
        if self
            .official_packages
            .iter()
            .any(|p| !crate::custom_scripts::package_name(p))
            || !self
                .clone_package_prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
        {
            return Err("Incorrect Android package or prefix".into());
        }
        if self.min_interval > self.max_interval
            || self.max_interval > 1440
            || self.before_task_wait_secs > 600
        {
            return Err("Check the intervals and the delay of the pre-script".into());
        }
        if self.account_id.is_some_and(|id| id <= 0)
            || self.before_task_custom_script_id.is_some_and(|id| id <= 0)
        {
            return Err("Incorrect account identifier or prescript".into());
        }
        if self.switch_account_method != "settings" {
            self.switch_account_method = "profile".into();
        }
        self.dialog_wait_time = self.dialog_wait_time.min(300);
        Ok(self)
    }

    fn accepts_package(&self, package: &str) -> bool {
        self.official_packages.is_empty() && self.clone_package_prefix.is_empty()
            || self.official_packages.iter().any(|value| value == package)
            || !self.clone_package_prefix.is_empty()
                && package.starts_with(&self.clone_package_prefix)
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct SavedAccount {
    id: i64,
    username: String,
    serial: String,
    package: String,
    #[serde(skip_serializing)]
    android_user: Option<u32>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Destination {
    account_id: i64,
    username: String,
    serial: String,
    package: String,
    android_user: u32,
    configured_user: Option<String>,
}

#[derive(Serialize)]
struct Plan {
    options: Options,
    targets: Vec<Destination>,
}

#[derive(Serialize)]
pub struct Preview {
    plan: Plan,
    issues: assignment::Created,
    token: String,
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn saved_accounts(
    db: &Connection,
    platform: Platform,
    aliases: &HashMap<String, String>,
) -> Result<Vec<SavedAccount>, String> {
    let mut stmt = db.prepare("SELECT a.id,coalesce(a.username,''),a.device,a.packagename,b.android_user,a.email
        FROM account a LEFT JOIN account_match_binding b
          ON b.account=a.id AND b.serial IS a.device AND b.package IS a.packagename
        WHERE a.platform=? AND a.status=0 AND a.device IS NOT NULL AND trim(a.device)<>'' ORDER BY a.id DESC").map_err(err)?;
    let rows = stmt
        .query_map([platform.name()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<u32>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .map_err(err)?;
    rows.map(|row| {
        let (id, raw, serial, package, android_user, email) = row.map_err(err)?;
        Ok(SavedAccount {
            id,
            username: if raw.trim().eq_ignore_ascii_case(email.trim()) {
                String::new()
            } else {
                assignment::normalized_handle(&raw).unwrap_or_default()
            },
            serial: aliases
                .get(serial.trim())
                .cloned()
                .unwrap_or_else(|| serial.trim().into()),
            package: package
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .unwrap_or(platform.package())
                .into(),
            android_user,
        })
    })
    .collect()
}

#[tauri::command]
pub async fn list_switch_accounts(
    app: AppHandle,
    platform: Platform,
) -> Result<Vec<SavedAccount>, String> {
    let aliases = assignment::device_aliases(&app).await;
    library(app, move |lib| {
        Ok(saved_accounts(&lib.db, platform, &aliases)?
            .into_iter()
            .filter(|a| !a.username.is_empty() && crate::custom_scripts::package_name(&a.package))
            .collect())
    })
    .await
}

fn destinations(
    devices: &[ScopedTarget],
    accounts: &[SavedAccount],
    options: &Options,
    issues: &mut assignment::Created,
) -> Vec<Destination> {
    let mut targets = Vec::new();
    for device in devices {
        let serial = &device.device.serial;
        let start = targets.len();
        for account in accounts
            .iter()
            .filter(|a| &a.serial == serial && options.accepts_package(&a.package))
        {
            if options.account_id.is_some_and(|id| id != account.id) {
                continue;
            }
            if account.username.is_empty() || !crate::custom_scripts::package_name(&account.package)
            {
                issues.failed(
                    serial,
                    "The saved account does not have a valid name or package",
                );
                continue;
            }
            if accounts
                .iter()
                .filter(|a| {
                    a.serial == account.serial
                        && a.package == account.package
                        && a.username == account.username
                        && a.android_user.is_none_or(|u| u == device.android_user)
                })
                .take(2)
                .count()
                != 1
            {
                issues.failed(
                    serial,
                    &format!(
                        "A few saved posts for @{} in {}",
                        account.username, account.package
                    ),
                );
                continue;
            }
            if account
                .android_user
                .is_some_and(|user| user != device.android_user)
            {
                issues.failed(
                    serial,
                    &format!(
                        "@{} account linked to another Android profile",
                        account.username
                    ),
                );
                continue;
            }
            targets.push(Destination {
                account_id: account.id,
                username: account.username.clone(),
                serial: serial.clone(),
                package: account.package.clone(),
                android_user: device.android_user,
                configured_user: device.device.user.clone(),
            });
        }
        targets[start..].sort_by_key(|target| {
            options
                .official_packages
                .iter()
                .position(|pkg| pkg == &target.package)
                .unwrap_or(options.official_packages.len())
        });
        if options.account_id.is_none() {
            for package in &options.official_packages {
                if !targets[start..]
                    .iter()
                    .any(|target| &target.package == package)
                {
                    issues.failed(
                        serial,
                        &format!("{package} does not have a suitable linked account"),
                    );
                }
            }
        }
        if targets.len() == start {
            issues.failed(
                serial,
                "There is no suitable saved account",
            );
        }
    }
    targets
}

fn scheduled_destinations(
    db: &Connection,
    serials: &[String],
    aliases: &HashMap<String, String>,
    options: &Options,
    multi: bool,
) -> Result<(Vec<Destination>, Vec<String>), String> {
    let users = crate::task_settings::scheduled_work_users(db)?;
    let transports: Vec<_> = aliases.keys().cloned().collect();
    let accounts = saved_accounts(db, options.platform, aliases)?;
    let mut targets = Vec::new();
    let mut errors = Vec::new();
    for serial in serials {
        let configured_user = match assignment::scoped_android_user(serial, &transports, aliases, &users) {
            Ok(user) => user,
            Err(error) => { errors.push(format!("{serial}: {error}")); continue; }
        };
        let scope = match configured_user.as_deref().map(crate::match_accounts::parse_user).transpose() {
            Ok(scope) => scope,
            Err(error) => { errors.push(format!("{serial}: {error}")); continue; }
        };
        let first = targets.len();
        for account in accounts.iter().filter(|account| &account.serial == serial
            && !account.username.is_empty() && options.accepts_package(&account.package)
            && crate::custom_scripts::package_name(&account.package)
            && options.account_id.is_none_or(|id| id == account.id)) {
            let android_user = scope.or(account.android_user).unwrap_or(0);
            if account.android_user.is_some_and(|user| user != android_user) {
                errors.push(format!("{serial}: @{} tied to a different Android profile", account.username));
                continue;
            }
            let target = Destination {
                account_id: account.id, username: account.username.clone(), serial: serial.clone(),
                package: account.package.clone(), android_user, configured_user: configured_user.clone(),
            };
            match check_saved_binding(&accounts, &target) {
                Ok(()) => targets.push(target),
                Err(error) => errors.push(format!("{serial}: {error}")),
            }
        }
        if !multi && targets.len() > first + 1 {
            targets.truncate(first);
            errors.push(format!("{serial}: multiple saved accounts. Clarify the package or include multiple accounts"));
        } else if targets.len() == first {
            errors.push(format!("{serial} : There is no suitable saved account"));
        }
        targets[first..].sort_by_key(|target| options.official_packages.iter()
            .position(|package| package == &target.package).unwrap_or(options.official_packages.len()));
    }
    Ok((targets, errors))
}

async fn prepare(app: &AppHandle, serials: &[String], options: Options) -> Result<Preview, String> {
    let options = options.checked()?;
    let (devices, mut issues) = scoped_selection(app, serials).await?;
    let aliases = assignment::device_aliases(app).await;
    let platform = options.platform;
    let accounts = library(app.clone(), move |lib| {
        saved_accounts(&lib.db, platform, &aliases)
    })
    .await?;
    let targets = destinations(&devices, &accounts, &options, &mut issues);
    Ok(Preview {
        plan: Plan { options, targets },
        issues,
        token: String::new(),
    })
}

#[tauri::command]
pub async fn preview_switch_account(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
) -> Result<Preview, String> {
    let mut preview = prepare(&app, &serials, options).await?;
    preview.token = super::issue_confirmation(&app, KIND, &preview.plan)?;
    Ok(preview)
}

#[tauri::command]
pub async fn create_switch_account(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
    token: String,
) -> Result<assignment::Created, String> {
    let Preview {
        plan,
        issues: created,
        ..
    } = prepare(&app, &serials, options).await?;
    super::use_confirmation(&app, KIND, &token, &plan)?;
    let outcome = library(app.clone(), move |lib| {
        warmup::queue::initialize(&lib.db)?;
        insert_plan(&lib.db, plan, created, KIND)
    })
    .await?;
    let _ = app.emit("reload_tasks", ());
    Ok(outcome)
}

fn insert_plan(
    db: &Connection,
    plan: Plan,
    mut created: assignment::Created,
    kind: &str,
) -> Result<assignment::Created, String> {
    let mut due = db
        .query_row("SELECT unixepoch()-1", [], |row| row.get::<_, i64>(0))
        .map_err(err)? as u64;
    // The common queue takes the highest ID first when timestamps are equal.
    let mut rows = Vec::with_capacity(plan.targets.len());
    for target in plan.targets {
        rows.push((target, due));
        due += 60 * warmup::choose(plan.options.min_interval, plan.options.max_interval);
    }
    let transactional = !db.is_autocommit();
    for (target, at) in rows.into_iter().rev() {
        let config = task_config(kind, &plan.options, &target).to_string();
        created.insert(db, &target.serial, &config, at, |_, _| Ok(()));
        if transactional && db.is_autocommit() {
            return Err("SQLite cancels task setting".into());
        }
    }
    created.ids.reverse();
    Ok(created)
}

fn task_config(kind: &str, options: &Options, target: &Destination) -> Value {
    let mut config = json!({"script":kind,"platform":options.platform,"username":target.username,
        "package":target.package,"enable_multi_account":true});
    let (target_key, options_key) = if kind == KIND {
        ("switch_target", "switch_options")
    } else {
        ("login_target", "login_options")
    };
    config[target_key] = json!(target);
    config[options_key] = json!(options);
    config
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS account_switch_attempt(
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        session TEXT NOT NULL,
        phase TEXT NOT NULL CHECK(phase IN ('armed','confirmed')),
        outcome TEXT NOT NULL DEFAULT ''
    )",
    )
    .map_err(err)
}

fn check_active(db: &Connection, id: i64, session: &str) -> Result<(), String> {
    let running = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
          WHERE t.id=? AND s.token=? AND t.state='running' AND json_extract(t.config,'$.script')='switch_account')",
        params![id,session], |r|r.get::<_,bool>(0)
    ).map_err(err)?;
    if !running {
        return Err("Switching stopped".into());
    }
    Ok(())
}

fn attempt(db: &Connection, id: i64) -> Result<Option<(String, String)>, String> {
    db.query_row(
        "SELECT phase,outcome FROM account_switch_attempt WHERE task=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(err)
}

fn arm(
    db: &mut Connection,
    id: i64,
    session: &str,
    target: &Destination,
    platform: Platform,
    aliases: &HashMap<String, String>,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    check_active(&tx, id, session)?;
    binding(&tx, platform, aliases, target)?;
    let inserted = tx
        .execute(
            "INSERT OR IGNORE INTO account_switch_attempt(task,session,phase)
         SELECT t.id,s.token,'armed' FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
         WHERE t.id=? AND s.token=? AND t.state='running'
           AND json_extract(t.config,'$.script')='switch_account'",
            params![id, session],
        )
        .map_err(err)?;
    if inserted != 1 {
        return Err("Switching is stopped or selection is already allowed".into());
    }
    tx.commit().map_err(err)
}

fn confirmed(
    db: &mut Connection,
    id: i64,
    session: &str,
    target: &Destination,
    platform: Platform,
    aliases: &HashMap<String, String>,
    status: &str,
    home: bool,
) -> Result<String, String> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    check_active(&tx, id, session)?;
    let old = attempt(&tx, id)?;
    if let Some((phase, outcome)) = &old {
        if phase == "confirmed" {
            return Ok(outcome.clone());
        }
    }
    binding(&tx, platform, aliases, target)?;
    if status == "switched" {
        let armed_here = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM account_switch_attempt
             WHERE task=? AND session=? AND phase='armed')",
                params![id, session],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?;
        if !armed_here {
            return Err("Not confirmed access to account selection".into());
        }
    }
    let mut note = match status {
        "already" if old.is_some() => format!("Confirmed active account @{}", target.username),
        "already" => format!("Account @{} already active", target.username),
        "switched" => format!("Account opened @{}", target.username),
        _ => return Err("Incorrect account confirmation".into()),
    };
    if !home {
        note.push_str(". Return to tape unconfirmed");
    }
    tx.execute("INSERT INTO account_switch_attempt(task,session,phase,outcome) VALUES(?,?,'confirmed',?)
        ON CONFLICT(task) DO UPDATE SET phase='confirmed',outcome=excluded.outcome,session=excluded.session",
        params![id,session,note]).map_err(err)?;
    tx.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status,remark)
        VALUES(?1,?2,'switch_account',?3,?4,'switch_account','success',?5)",params![
        target.serial,platform.name(),json!({"username":target.username,"package":target.package,
            "android_user":target.android_user,"result":status,"home":home}).to_string(),id,note
    ]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(note)
}

pub(crate) fn settle(
    db: &Connection,
    id: i64,
    state: &str,
    detail: &str,
) -> Result<(String, String), String> {
    Ok(match attempt(db, id)? {
        Some((phase, note)) if phase == "confirmed" => ("completed".into(), note),
        Some(_) => (
            "failed".into(),
            format!("Switching not confirmed.Repeat will check active account.{detail}"),
        ),
        None => (state.into(), detail.into()),
    })
}

pub(crate) fn recover(db: &Connection, active: &[i64]) -> Result<(), String> {
    let active = serde_json::to_string(active).map_err(err)?;
    db.execute("UPDATE warmup_tasks SET
        state=CASE (SELECT phase FROM account_switch_attempt WHERE task=id)
          WHEN 'confirmed' THEN 'completed' WHEN 'armed' THEN 'failed'
          ELSE CASE state WHEN 'cancelling' THEN 'cancelled' ELSE 'failed' END END,
        message=CASE (SELECT phase FROM account_switch_attempt WHERE task=id)
          WHEN 'confirmed' THEN (SELECT outcome FROM account_switch_attempt WHERE task=id)
          WHEN 'armed' THEN 'Switching is not confirmed. Repeat will check the active account.'
          ELSE CASE state WHEN 'cancelling' THEN 'cancel' ELSE 'Switching interrupted before admission' END END,
        finished=unixepoch() WHERE state IN ('running','cancelling')
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='switch_account'
        AND id NOT IN (SELECT value FROM json_each(?))",[active]).map_err(err)?;
    Ok(())
}

async fn touch(app: &AppHandle, id: i64, session: &str) -> Result<(), String> {
    let session = session.to_owned();
    library(app.clone(), move |lib| check_active(&lib.db, id, &session)).await
}

async fn log_step(app: &AppHandle, id: i64, session: &str, text: impl Into<String>) {
    let session = session.to_owned();
    let text = text.into();
    if let Err(error) = library(app.clone(), move |lib| {
        activity::task_message(&lib.db, id, &session, &text)
    })
    .await
    {
        log::warn!("Switching log {id}: {error}");
    }
}

async fn validate_binding(
    app: &AppHandle,
    device: &ScopedTarget,
    options: &Options,
    target: &Destination,
) -> Result<(), String> {
    device.verify(app).await?;
    if device.device.serial != target.serial
        || device.android_user != target.android_user
        || device.device.user != target.configured_user
    {
        return Err("Android Profile or Physical Device Changed".into());
    }
    if !crate::custom_scripts::package_name(&target.package)
        || !options.accepts_package(&target.package)
    {
        return Err("The saved packet is missing or has changed".into());
    }
    let aliases = assignment::device_aliases(app).await;
    let platform = options.platform;
    let target = target.clone();
    library(app.clone(), move |lib| {
        binding(&lib.db, platform, &aliases, &target)
    })
    .await
}

fn binding(
    db: &Connection,
    platform: Platform,
    aliases: &HashMap<String, String>,
    target: &Destination,
) -> Result<(), String> {
    check_saved_binding(&saved_accounts(db, platform, aliases)?, target)
}

fn check_saved_binding(rows: &[SavedAccount], target: &Destination) -> Result<(), String> {
    let mut candidates = rows.iter().filter(|a| {
        a.serial == target.serial
            && a.package == target.package
            && a.username == target.username
            && a.android_user
                .is_none_or(|user| user == target.android_user)
    });
    if candidates
        .next()
        .is_none_or(|account| account.id != target.account_id)
        || candidates.next().is_some()
    {
        return Err("Saved account changed, suspended or linked ambiguously".into());
    }
    Ok(())
}

struct Relay {
    port: u16,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Relay {
    async fn open(route: AgentRoute) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(err)?;
        let port = listener.local_addr().map_err(err)?.port();
        let task = tokio::spawn(async move {
            let mut active = JoinSet::new();
            loop {
                tokio::select! {
                    Some(_) = active.join_next(), if !active.is_empty() => (),
                    accepted = listener.accept() => {
                        let Ok((mut local,_))=accepted else {break};
                        active.spawn(async move {
                            if let Ok(Ok(mut remote))=tokio::time::timeout(ADB_LIMIT,route.connect()).await {
                                let _=tokio::io::copy_bidirectional(&mut local,&mut remote).await;
                            }
                        });
                    }
                }
            }
        });
        Ok(Self { port, task })
    }
}

async fn foreground(device: &ScopedTarget, package: &str) -> Result<(), String> {
    let output=device.device.adb(&["shell","dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'"],ADB_LIMIT).await?;
    if !crate::match_accounts::foreground_matches(&output, package, device.android_user) {
        return Err("Package not confirmed in selected Android profile".into());
    }
    Ok(())
}

async fn open_app(device: &ScopedTarget, package: &str) -> Result<(), String> {
    if foreground(device, package).await.is_ok() {
        return Ok(());
    }
    let user = device.android_user.to_string();
    let resolved = device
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
            ADB_LIMIT,
        )
        .await?;
    let activity = diagnosis::launcher_component(&resolved, package)
        .ok_or("The package is not available in the selected Android profile")?;
    let output = device
        .device
        .adb(
            &[
                "shell", "am", "start", "-W", "--user", &user, "-n", activity,
            ],
            Duration::from_secs(18),
        )
        .await?;
    if ["Error", "Exception", "Permission Denial", "Status: timeout"]
        .iter()
        .any(|value| output.contains(value))
    {
        return Err("Android has not confirmed the opening of the application".into());
    }
    for _ in 0..8 {
        if foreground(device, package).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    Err("The selected application did not come to the forefront".into())
}

async fn check_until<T>(
    stop: &CancellationToken,
    action: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::select! { biased;
        _=stop.cancelled()=>Err("Switching stopped".into()),
        value=action=>value
    }
}

async fn exchange(
    app: &AppHandle,
    id: i64,
    session: &str,
    device: &ScopedTarget,
    options: &Options,
    target: &Destination,
    route: AgentRoute,
    verify_only: bool,
) -> Result<Value, String> {
    let socket = route.connect().await?;
    let (input, mut output) = socket.into_split();
    let request = json!({"action":"switch_saved_account","package":target.package,"platform":options.platform.name(),
        "username":target.username,"android_user":target.android_user,"method":options.switch_account_method,"verify_only":verify_only});
    output
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(err)?;
    let mut reader = BufReader::new(input);
    loop {
        let value: Value =
            serde_json::from_slice(&diagnosis::read_frame(&mut reader).await?).map_err(err)?;
        if let Some(error) = value["error"].as_str() {
            return Err(error.into());
        }
        match value["event"].as_str() {
            Some("switch_account_continue") => {
                touch(app, id, session).await?;
                output.write_all(b"ok\n").await.map_err(err)?;
            }
            Some("switch_account_candidate")
                if !verify_only && value["username"] == target.username =>
            {
                validate_binding(app, device, options, target).await?;
                foreground(device, &target.package).await?;
                let aliases = assignment::device_aliases(app).await;
                let platform = options.platform;
                let target = target.clone();
                let session = session.to_owned();
                library(app.clone(), move |lib| {
                    arm(&mut lib.db, id, &session, &target, platform, &aliases)
                })
                .await?;
                output.write_all(b"permit\n").await.map_err(err)?;
            }
            None if value["result"].is_object() => return Ok(value["result"].clone()),
            _ => return Err("Android’s Surprising Response to Switching".into()),
        }
    }
}

async fn agent_probe(route: AgentRoute, action: &str, expected: Value) -> bool {
    matches!(tokio::time::timeout(Duration::from_millis(850),
        diagnosis::rpc(route,json!({"action":action}))).await,Ok(Ok(value)) if value==expected)
}

async fn start_agent(
    app: &AppHandle,
    device: &ScopedTarget,
    options: &Options,
    target: &Destination,
    route: AgentRoute,
    stop: &CancellationToken,
) -> Result<(), String> {
    ensure_agent(app, device, options, target, route, stop,
        ("switch_saved_account_version", AGENT_PROTOCOL)).await
}

async fn ensure_agent(
    app: &AppHandle,
    device: &ScopedTarget,
    options: &Options,
    target: &Destination,
    route: AgentRoute,
    stop: &CancellationToken,
    (version_action, version): (&str, u64),
) -> Result<(), String> {
    if agent_probe(route, version_action, json!(version)).await {
        return Ok(());
    }
    for agent in [false, true] {
        check_until(stop, validate_binding(app, device, options, target)).await?;
        check_until(
            stop,
            adb::install_companion_on_transport(app, route.transport_id, agent),
        )
        .await?;
    }
    check_until(stop,async {
        if agent_probe(route,version_action,json!(version)).await {return Ok(());}
        if agent_probe(route,"ping",json!("ready")).await {
            let stop_agent=async {
                let mut socket=route.connect().await?;
                socket.write_all(b"{\"action\":\"stop\"}\n").await.map_err(err)?;
                let line=diagnosis::read_frame(&mut BufReader::new(socket)).await?;
                let reply:Value=serde_json::from_slice(&line).map_err(err)?;
                if reply["ok"]==true {Ok::<(),String>(())} else {Err("Previous articleAndroid agent has not confirmed the stop".into())}
            };
            tokio::time::timeout(Duration::from_secs(5),stop_agent).await
                .map_err(|_|"Waiting for the Android agent to stop".to_owned())??;
            let mut remains=true;
            for _ in 0..15 {
                if !agent_probe(route,"ping",json!("ready")).await {remains=false;break;}
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            if remains {return Err("Previous version of Android agent continues to work".into());}
        }
        validate_binding(app,device,options,target).await?;
        let output=device.device.adb(&["shell",
          "am instrument -w local.matrih.plus.test/local.matrih.plus.test.PhoneRunner </dev/null >/dev/null 2>&1 &"],ADB_LIMIT).await?;
        if ["Error","Exception","FAILED"].iter().any(|value|output.contains(value)) {
            return Err("We failed to launch an Android agent".into());
        }
        for _ in 0..24 {
            if agent_probe(route,version_action,json!(version)).await {return Ok(());}
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err("Android Agent Not Confirmed the Right Version".into())
    }).await
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let options: Options = serde_json::from_value(config["switch_options"].clone())
        .map_err(|_| "Switching parameters are missing")?;
    let options = options.checked()?;
    let target: Destination = serde_json::from_value(config["switch_target"].clone())
        .map_err(|_| "No saved account has been assigned. Open a new preview.")?;
    let old = library(app.clone(), move |lib| attempt(&lib.db, id)).await?;
    if let Some((phase, note)) = &old {
        if phase == "confirmed" {
            return Ok(note.clone());
        }
    }
    touch(app, id, session).await?;
    let (devices, _) = check_until(
        stop,
        scoped_selection(app, std::slice::from_ref(&target.serial)),
    )
    .await?;
    let device = devices
        .first()
        .ok_or("Selected device or Android profile not available")?;
    check_until(stop, validate_binding(app, device, &options, &target)).await?;
    let verify_only = old.is_some();
    log_step(
        app,
        id,
        session,
        format!(
            "{} · @{} · {} · Android {}",
            options.platform.name(),
            target.username,
            target.package,
            target.android_user
        ),
    )
    .await;
    let transport = &device.device.transport;
    let physical = crate::match_accounts::assignment_scope(app, transport, &target.serial).await?;
    if physical != target.configured_user {
        return Err("Android’s working profile has changed".into());
    }
    if !verify_only && options.rotate_proxy {
        check_until(
            stop,
            crate::feed::rotation::before(app, transport, Some(&target.username)),
        )
        .await?;
    }
    let route = AgentRoute {
        port: adb::server_port(),
        transport_id: device.device.transport_id,
    };
    start_agent(app, device, &options, &target, route, stop).await?;
    if let Some(script) = options
        .before_task_custom_script_id
        .filter(|_| !verify_only)
    {
        let relay = check_until(stop, Relay::open(route)).await?;
        check_until(
            stop,
            warmup::hooks::before_script_on_transport(
                route.transport_id,
                relay.port,
                app,
                transport,
                &target.package,
                options.platform.name(),
                Some(&target.username),
                Some(script),
                options.before_task_wait_secs,
                options.before_task_continue_on_error,
            ),
        )
        .await?;
    }
    check_until(stop, validate_binding(app, device, &options, &target)).await?;
    check_until(stop, open_app(device, &target.package)).await?;
    if options.dialog_wait_time != 0 && !verify_only {
        check_until(stop, async {
            tokio::time::sleep(Duration::from_secs(options.dialog_wait_time)).await;
            Ok(())
        })
        .await?;
    }
    let result = check_until(stop, async {
        tokio::time::timeout(
            Duration::from_secs(145),
            exchange(
                app,
                id,
                session,
                device,
                &options,
                &target,
                route,
                verify_only,
            ),
        )
        .await
        .map_err(|_| "Android did not confirm the result on time".to_owned())?
    })
    .await;
    let report=async {
        let result=result?;
        let status=result["status"].as_str().unwrap_or("");
        match status {
            "login_required"=>return Err("Account login required".into()),
            "challenge"=>return Err("The application requires a security check".into()),
            "not_found"=>return Err("Account not found in inbound profile selector".into()),
            "ambiguous"=>return Err("In the selector, several matches or a line has changed".into()),
            "selector_unavailable"=>return Err("The account selector did not open".into()),
            "current_unavailable"=>return Err("I was unable to read my active profile".into()),
            "unconfirmed"=>return Err("Target account not confirmed after selection".into()),
            "not_tapped"=>{
                let key=session.to_owned();
                library(app.clone(),move |lib| {
                    check_active(&lib.db,id,&key)?;
                    lib.db.execute("DELETE FROM account_switch_attempt WHERE task=? AND session=? AND phase='armed'",params![id,key]).map_err(err)?;
                    Ok(())
                }).await?;
                return Err("The target line or interface area has changed. The choice is not made".into());
            }
            "already"|"switched" if result["username"]==target.username && result["home"].is_boolean()=>(),
            _=>return Err("Android has not confirmed the correct account".into()),
        }
        check_until(stop,validate_binding(app,device,&options,&target)).await?;
        check_until(stop,foreground(device,&target.package)).await?;
        let (key,account,platform,status,home)=(session.to_owned(),target.clone(),options.platform,status.to_owned(),result["home"]==true);
        let aliases=assignment::device_aliases(app).await;
        library(app.clone(),move |lib|confirmed(&mut lib.db,id,&key,&account,platform,&aliases,&status,home)).await
    }.await;
    if options.close_app && !stop.is_cancelled() {
        let close = check_until(stop, async {
            validate_binding(app, device, &options, &target).await?;
            let user = target.android_user.to_string();
            let response = device
                .device
                .adb(
                    &[
                        "shell",
                        "am",
                        "force-stop",
                        "--user",
                        &user,
                        &target.package,
                    ],
                    ADB_LIMIT,
                )
                .await?;
            if ["Error", "Exception", "Permission Denial"]
                .iter()
                .any(|value| response.contains(value))
            {
                return Err("Android has not confirmed the closure of the application".into());
            }
            Ok(())
        })
        .await;
        if let Err(error) = close {
            log_step(app, id, session, format!("Closure of the annex: {error}")).await;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options() -> Options {
        serde_json::from_value(json!({"platform":"instagram","official_packages":["org.z.app","com.instagram.android","org.z.app"],
            "clone_package_prefix":"  org.z. ","switch_account_method":"Settings"})).unwrap()
    }
    fn device() -> ScopedTarget {
        ScopedTarget {
            device: super::super::Target {
                serial: "PHYS".into(),
                transport: "192.0.2.10:5555".into(),
                transport_id: 19,
                user: Some("10".into()),
            },
            android_user: 10,
        }
    }
    fn fixture() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        warmup::queue::initialize(&db).unwrap();
        db
    }
    #[test]
    fn named_plan_scopes_alias_package_platform_and_work_profile() {
        let db = fixture();
        db.execute_batch(
            "INSERT INTO account(id,email,pwd,username,device,packagename,platform,status)
            VALUES (1,'one','password','@ALICE','PHYS','com.instagram.android','instagram',0),
                   (2,'two','password','clone','192.0.2.10:5555','org.z.app','instagram',0),
                   (3,'three','password','pause','PHYS','org.z.app','instagram',1),
                   (4,'four','password','alice','PHYS','org.z.app','threads',0),
                   (5,'five','password','five','PHYS','org.z.app','instagram',0),
                   (6,'six','password','other_profile','PHYS','org.z.app','instagram',0);
            INSERT INTO account_match_binding VALUES (6,'PHYS','org.z.app',12);",
        )
        .unwrap();
        let aliases = [("192.0.2.10:5555".into(), "PHYS".into())].into();
        let accounts = saved_accounts(&db, Platform::Instagram, &aliases).unwrap();
        assert!(!serde_json::to_string(&accounts)
            .unwrap()
            .contains("password"));
        let opts = options().checked().unwrap();
        assert_eq!(opts.switch_account_method, "profile");
        let mut issues = assignment::Created::default();
        let targets = destinations(&[device()], &accounts, &opts, &mut issues);
        assert_eq!(
            targets.iter().map(|row| row.account_id).collect::<Vec<_>>(),
            [2, 1]
        );
        assert_eq!(targets[1].username, "alice");
        assert_eq!(targets[0].android_user, 10);
        assert_eq!(issues.errors.len(), 2);
        let mut opts = opts;
        opts.account_id = Some(1);
        let targets = destinations(
            &[device()],
            &accounts,
            &opts,
            &mut assignment::Created::default(),
        );
        assert_eq!(
            targets.iter().map(|row| row.account_id).collect::<Vec<_>>(),
            [1]
        );
        db.execute(
            "UPDATE account SET username='clone',email='other' WHERE id=5",
            [],
        )
        .unwrap();
        let accounts = saved_accounts(&db, Platform::Instagram, &aliases).unwrap();
        opts.account_id = Some(2);
        assert!(destinations(
            &[device()],
            &accounts,
            &opts,
            &mut assignment::Created::default()
        )
        .is_empty());
    }

    #[test]
    fn recovered_attempt_only_accepts_current_receipt_and_journals_once() {
        let mut db = fixture();
        let cfg = json!({"script":KIND}).to_string();
        db.execute(
            "INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(1,'PHYS',?,0,'running')",
            [cfg],
        )
        .unwrap();
        db.execute(
            "UPDATE activity_session SET token='run-one' WHERE task=1",
            [],
        )
        .unwrap();
        let aliases = HashMap::new();
        db.execute(
            "INSERT INTO account(id,email,pwd,username,device,packagename,platform) VALUES
            (1,'','','alice','PHYS','com.instagram.android','instagram')",
            [],
        )
        .unwrap();
        let target = Destination {
            account_id: 1,
            username: "alice".into(),
            serial: "PHYS".into(),
            package: "com.instagram.android".into(),
            android_user: 10,
            configured_user: Some("10".into()),
        };
        assert!(arm(&mut db, 1, "wrong", &target, Platform::Instagram, &aliases).is_err());
        assert!(confirmed(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases,
            "switched",
            true
        )
        .is_err());
        db.execute("UPDATE account SET status=1 WHERE id=1", [])
            .unwrap();
        assert!(arm(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases
        )
        .is_err());
        assert!(attempt(&db, 1).unwrap().is_none());
        db.execute("UPDATE account SET status=0 WHERE id=1", [])
            .unwrap();
        arm(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases,
        )
        .unwrap();
        db.execute("UPDATE account SET status=1 WHERE id=1", [])
            .unwrap();
        assert!(confirmed(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases,
            "switched",
            true
        )
        .is_err());
        db.execute("UPDATE account SET status=0 WHERE id=1", [])
            .unwrap();
        assert!(arm(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases
        )
        .is_err());
        assert_eq!(settle(&db, 1, "cancelled", "cancel").unwrap().0, "failed");
        recover(&db, &[]).unwrap();
        assert!(confirmed(
            &mut db,
            1,
            "run-one",
            &target,
            Platform::Instagram,
            &aliases,
            "switched",
            true
        )
        .is_err());
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        db.execute(
            "UPDATE activity_session SET token='run-two' WHERE task=1",
            [],
        )
        .unwrap();
        assert!(arm(
            &mut db,
            1,
            "run-two",
            &target,
            Platform::Instagram,
            &aliases
        )
        .is_err());
        assert!(confirmed(
            &mut db,
            1,
            "run-two",
            &target,
            Platform::Instagram,
            &aliases,
            "switched",
            true
        )
        .is_err());
        let note = confirmed(
            &mut db,
            1,
            "run-two",
            &target,
            Platform::Instagram,
            &aliases,
            "already",
            false,
        )
        .unwrap();
        assert!(note.contains("Confirmed active account @alice"));
        assert!(note.contains("Return to tape unconfirmed"));
        assert_eq!(
            confirmed(
                &mut db,
                1,
                "run-two",
                &target,
                Platform::Instagram,
                &aliases,
                "already",
                true
            )
            .unwrap(),
            note
        );
        assert_eq!(db.query_row("SELECT count(*) FROM activity_log WHERE action_type='switch_account' AND task_id=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        recover(&db, &[]).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "completed"
        );
    }
}
