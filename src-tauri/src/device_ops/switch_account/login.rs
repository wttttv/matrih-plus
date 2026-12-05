use super::*;
use rusqlite::TransactionBehavior;

const SCRIPT: &str = "login";
const VERSION_ACTION: &str = "saved_account_login_version";
const PROTOCOL: u64 = 5;
const ON_HOLD: &str = "No sign-in. Repeat will only check the active profile.";

#[tauri::command]
pub async fn preview_account_login(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
) -> Result<Preview, String> {
    let mut preview = prepare(&app, &serials, options).await?;
    preview.token = super::super::issue_confirmation(&app, SCRIPT, &preview.plan)?;
    Ok(preview)
}

#[tauri::command]
pub async fn create_account_login(
    app: AppHandle,
    serials: Vec<String>,
    options: Options,
    token: String,
) -> Result<assignment::Created, String> {
    let Preview { plan, issues, .. } = prepare(&app, &serials, options).await?;
    super::super::use_confirmation(&app, SCRIPT, &token, &plan)?;
    let aliases = assignment::device_aliases(&app).await;
    let result = library(app.clone(), move |lib| {
        warmup::queue::initialize(&lib.db)?;
        insert_confirmed_plan(&mut lib.db, plan, issues, &aliases)
    })
    .await?;
    let _ = app.emit("reload_tasks", ());
    Ok(result)
}

fn insert_confirmed_plan(
    db: &mut Connection,
    plan: Plan,
    issues: assignment::Created,
    aliases: &HashMap<String, String>,
) -> Result<assignment::Created, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let accounts = saved_accounts(&tx, plan.options.platform, aliases)?;
    validate_bindings(&accounts, &plan.targets)
        .map_err(|reason| format!("{reason}Update the preview."))?;
    let result = insert_plan(&tx, plan, issues, SCRIPT)?;
    tx.commit().map_err(err)?;
    Ok(result)
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ExternalPlan {
    pub(super) options: Options,
    pub(super) destinations: Vec<Destination>,
}

impl ExternalPlan {
    #[cfg(test)]
    pub(crate) fn synthetic_fixture(platform: Platform) -> Self {
        let options =
            serde_json::from_value(json!({"platform":platform,"close_app":false})).unwrap();
        Self {
            options,
            destinations: [(41, "alice"), (42, "bob")]
                .into_iter()
                .map(|(account_id, username)| Destination {
                    account_id,
                    username: username.into(),
                    serial: "REAL".into(),
                    package: platform.package().into(),
                    android_user: 10,
                    configured_user: Some("10".into()),
                })
                .collect(),
        }
    }

    pub(crate) fn targets(&self) -> Vec<assignment::Target> {
        self.destinations
            .iter()
            .map(|target| assignment::Target {
                serial: target.serial.clone(),
                package: Some(target.package.clone()),
                username: Some(target.username.clone()),
            })
            .collect()
    }

    pub(crate) fn android_users(&self) -> HashMap<String, u32> {
        self.destinations
            .iter()
            .map(|target| (target.serial.clone(), target.android_user))
            .collect()
    }

    pub(crate) fn enqueue(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        due: &rusqlite::types::Value,
        source: &str,
        remark: &str,
        start_time: Option<&str>,
    ) -> Result<Vec<i64>, String> {
        use crate::feed::api::storage_error;

        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage_error)?;
        let accounts =
            saved_accounts(&tx, self.options.platform, aliases).map_err(storage_error)?;
        validate_bindings(&accounts, &self.destinations)
            .map_err(|reason| format!("{reason}Create a new plan."))?;
        let mut ids = Vec::with_capacity(self.destinations.len());
        for target in &self.destinations {
            let mut config = task_config(SCRIPT, &self.options, target);
            config["source"] = json!(source);
            if let Some(start) = start_time.filter(|value| !value.is_empty()) {
                config["start_time"] = json!(start);
            }
            let config = config.to_string();
            tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,?)",
                params![target.serial, config, due, remark],
            )
            .map_err(storage_error)?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",
                params![id, config],
            )
            .map_err(storage_error)?;
            ids.push(id);
        }
        tx.commit().map_err(storage_error)?;
        Ok(ids)
    }
}

fn validate_bindings(accounts: &[SavedAccount], targets: &[Destination]) -> Result<(), String> {
    for target in targets {
        check_saved_binding(accounts, target)?;
    }
    Ok(())
}

pub(crate) fn check_external(
    config: &Value,
    names: &[String],
    multi: bool,
) -> Result<Option<String>, String> {
    if config
        .as_object()
        .is_some_and(|fields| fields.keys().any(|field| field != "username"))
    {
        return Err(
            "For the entrance script_config Only accepts the username of the saved account".into(),
        );
    }
    let explicit = config
        .get("username")
        .map(|raw| {
            raw.as_str()
                .and_then(assignment::normalized_handle)
                .ok_or("Incorrect account name")
        })
        .transpose()?;
    for name in names {
        let name = assignment::normalized_handle(name).ok_or("Incorrect name in usernames")?;
        if explicit.as_ref().is_some_and(|explicit| explicit != &name) {
            return Err("Usernames and usernames indicate different accounts".into());
        }
    }
    if names.is_empty() && !multi && explicit.is_none() {
        return Err("Enter the username of the saved account".into());
    }
    Ok(explicit)
}

fn external_accounts(
    accounts: &[SavedAccount],
    serials: &[String],
    names: &[String],
    explicit: Option<&str>,
    aliases: &HashMap<String, String>,
) -> Vec<SavedAccount> {
    let requested: HashSet<_> = serials
        .iter()
        .map(|serial| {
            let serial = serial.trim();
            aliases.get(serial).map(String::as_str).unwrap_or(serial)
        })
        .collect();
    let named: HashSet<_> = names
        .iter()
        .filter_map(|name| assignment::normalized_handle(name))
        .collect();
    accounts
        .iter()
        .filter(|account| {
            !account.username.is_empty()
                && crate::custom_scripts::package_name(&account.package)
                && explicit.is_none_or(|username| username == account.username)
                && if named.is_empty() {
                    requested.contains(account.serial.as_str())
                } else {
                    named.contains(&account.username)
                }
        })
        .cloned()
        .collect()
}

pub(crate) async fn external_plan(
    app: &AppHandle,
    platform: Platform,
    serials: &[String],
    names: &[String],
    explicit: Option<&str>,
    close_app: bool,
) -> Result<ExternalPlan, String> {
    let options = serde_json::from_value::<Options>(json!({"platform":platform,"close_app":close_app}))
        .map_err(err)?;
    external_plan_with_options(app, serials, names, explicit, options).await
}

pub(super) async fn external_plan_with_options(
    app: &AppHandle,
    serials: &[String],
    names: &[String],
    explicit: Option<&str>,
    options: Options,
) -> Result<ExternalPlan, String> {
    let options = options.checked()?;
    let platform = options.platform;
    let aliases = assignment::device_aliases(app).await;
    let (accounts, matched) = library(app.clone(), {
        let (serials, names, explicit) = (
            serials.to_vec(),
            names.to_vec(),
            explicit.map(str::to_owned),
        );
        move |lib| {
            let accounts = saved_accounts(&lib.db, platform, &aliases)?;
            let matched =
                external_accounts(&accounts, &serials, &names, explicit.as_deref(), &aliases);
            Ok((accounts, matched))
        }
    })
    .await?;
    let serials = matched
        .iter()
        .map(|account| account.serial.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if serials.is_empty() {
        return Err("No suitable saved accounts".into());
    }
    let (devices, mut issues) =
        scoped_selection(app, &serials.into_iter().collect::<Vec<_>>()).await?;
    let ids = matched
        .iter()
        .map(|account| account.id)
        .collect::<HashSet<_>>();
    let destinations = destinations(&devices, &accounts, &options, &mut issues)
        .into_iter()
        .filter(|target| ids.contains(&target.account_id))
        .collect::<Vec<_>>();
    if destinations.is_empty() {
        return Err(issues
            .errors
            .first()
            .cloned()
            .unwrap_or_else(|| "There are no confirmed assignments for entry".into()));
    }
    Ok(ExternalPlan {
        options,
        destinations,
    })
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS account_login_attempt(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            session TEXT NOT NULL,
            phase TEXT NOT NULL CHECK(phase IN ('staged','armed','operator','confirmed')),
            outcome TEXT NOT NULL DEFAULT ''
        )",
    )
    .map_err(err)
}

fn check_running(db: &Connection, task: i64, session: &str) -> Result<(), String> {
    let running = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
          WHERE t.id=? AND s.token=? AND t.state='running' AND json_extract(t.config,'$.script')='login')",
        params![task, session], |row| row.get::<_, bool>(0),
    ).map_err(err)?;
    if !running {
        return Err("Entrance stopped".into());
    }
    Ok(())
}

fn state(db: &Connection, task: i64) -> Result<Option<(String, String, String)>, String> {
    db.query_row(
        "SELECT phase,session,outcome FROM account_login_attempt WHERE task=?",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
    .map_err(err)
}

#[derive(Serialize, PartialEq, Eq)]
struct Credentials {
    identifier: String,
    password: String,
}

fn credentials(db: &Connection, target: &Destination) -> Result<Credentials, String> {
    let (email, password): (String, String) = db
        .query_row(
            "SELECT email,pwd FROM account WHERE id=?",
            [target.account_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| "Saved login data is not available")?;
    if password.is_empty() || password.len() > 4096 || password.contains('\0') {
        return Err("This account requires a valid saved password".into());
    }
    let identifier = email.trim();
    if identifier.len() > 320 || identifier.chars().any(char::is_control) {
        return Err("Saved login identifier incorrect".into());
    }
    Ok(Credentials {
        identifier: if identifier.is_empty() {
            target.username.clone()
        } else {
            identifier.into()
        },
        password,
    })
}

struct Run<'a> {
    task: i64,
    key: &'a str,
    options: &'a Options,
    target: &'a Destination,
}

impl Run<'_> {
    fn guard(&self, db: &Connection, aliases: &HashMap<String, String>) -> Result<(), String> {
        check_running(db, self.task, self.key)?;
        binding(db, self.options.platform, aliases, self.target)
    }

    fn stage_secret(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
    ) -> Result<Credentials, String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        self.guard(&tx, aliases)?;
        let secret = credentials(&tx, self.target)?;
        self.new_phase(&tx, "staged")?;
        tx.commit().map_err(err)?;
        Ok(secret)
    }

    fn new_phase(&self, db: &Connection, phase: &str) -> Result<(), String> {
        let changed = db
            .execute(
                "INSERT OR IGNORE INTO account_login_attempt(task,session,phase) VALUES(?,?,?)",
                params![self.task, self.key, phase],
            )
            .map_err(err)?;
        if changed != 1 {
            return Err("Only an active account is available for this purpose".into());
        }
        Ok(())
    }

    fn permit(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        staged: Option<&Credentials>,
    ) -> Result<(), String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        self.guard(&tx, aliases)?;
        if let Some(secret) = staged {
            if &credentials(&tx, self.target)? != secret {
                return Err("The stored data changed during the preparation of the entrance".into());
            }
            let changed = tx.execute(
                "UPDATE account_login_attempt SET phase='armed' WHERE task=? AND session=? AND phase='staged'",
                params![self.task,self.key],
            ).map_err(err)?;
            if changed != 1 {
                return Err("Entry permit has already been issued".into());
            }
        } else {
            self.new_phase(&tx, "armed")?;
        }
        tx.commit().map_err(err)
    }

    fn verify(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        submitted: bool,
    ) -> Result<String, String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        self.guard(&tx, aliases)?;
        let prior = state(&tx, self.task)?;
        if let Some((phase, _, note)) = &prior {
            if phase == "confirmed" {
                return Ok(note.clone());
            }
        }
        if submitted
            && !prior
                .as_ref()
                .is_some_and(|(phase, key, _)| phase == "armed" && key == self.key)
        {
            return Err("Entry was not allowed in the current session".into());
        }
        let platform = self.options.platform.name();
        let target = self.target;
        let result = if submitted {
            "signed_in"
        } else if prior.is_some() {
            "verified"
        } else {
            "already"
        };
        let note = if result == "already" {
            format!("Account @{} already active", target.username)
        } else {
            format!("Confirmed entry to @{}", target.username)
        };
        let changed = tx.execute(
            "UPDATE account SET logined=1,last_login_time=CURRENT_TIMESTAMP WHERE id=? AND platform=?",
            params![target.account_id, platform],
        ).map_err(err)?;
        if changed != 1 {
            return Err("The saved account has changed".into());
        }
        tx.execute(
            "INSERT INTO account_login_attempt(task,session,phase,outcome) VALUES(?,?,'confirmed',?)
             ON CONFLICT(task) DO UPDATE SET phase='confirmed',session=excluded.session,outcome=excluded.outcome",
            params![self.task,self.key,note],
        ).map_err(err)?;
        tx.execute(
            "INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status,remark)
             VALUES(?1,?2,'login',?3,?4,'login','success',?5)",
            params![target.serial,platform,json!({"username":target.username,"package":target.package,
                "android_user":target.android_user,"result":result}).to_string(),self.task,note],
        ).map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(note)
    }
}

pub(crate) fn settle(
    db: &Connection,
    task: i64,
    status: &str,
    detail: &str,
) -> Result<(String, String), String> {
    Ok(match state(db, task)? {
        Some((phase, _, note)) if phase == "confirmed" => ("completed".into(), note),
        Some(_) => ("failed".into(), format!("{ON_HOLD} {detail}")),
        None => (status.into(), detail.into()),
    })
}

pub(crate) fn recover(db: &Connection, active: &[i64]) -> Result<(), String> {
    db.execute(
        "UPDATE warmup_tasks SET
            state=CASE (SELECT phase FROM account_login_attempt WHERE task=id)
              WHEN 'confirmed' THEN 'completed' ELSE CASE WHEN state='cancelling'
                AND NOT EXISTS(SELECT 1 FROM account_login_attempt WHERE task=id)
                THEN 'cancelled' ELSE 'failed' END END,
            message=CASE
              WHEN (SELECT phase FROM account_login_attempt WHERE task=id)='confirmed'
                THEN (SELECT outcome FROM account_login_attempt WHERE task=id)
              WHEN EXISTS(SELECT 1 FROM account_login_attempt WHERE task=id) THEN ?2
              WHEN state='cancelling' THEN 'cancel' ELSE 'Entrance interrupted before admission' END,
            finished=unixepoch()
         WHERE state IN ('running','cancelling')
           AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='login'
           AND id NOT IN (SELECT value FROM json_each(?1))",
        params![json!(active).to_string(),ON_HOLD],
    ).map_err(err)?;
    Ok(())
}

async fn exchange(
    app: &AppHandle,
    device: &ScopedTarget,
    run: &Run<'_>,
    route: AgentRoute,
    verify_only: bool,
) -> Result<Value, String> {
    let (input, mut output) = route.connect().await?.into_split();
    let target = run.target;
    let request = json!({"action":"login_saved_account","platform":run.options.platform.name(),
        "package":target.package,"username":target.username,"android_user":target.android_user,
        "verify_only":verify_only});
    output
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(err)?;
    let mut reader = BufReader::new(input);
    let mut staged = None::<Credentials>;
    let mut allowed = false;
    loop {
        let frame = diagnosis::read_frame(&mut reader).await?;
        let value: Value =
            serde_json::from_slice(&frame).map_err(|_| "Incorrect Android response when logging in")?;
        match value["event"].as_str() {
            Some("login_continue") => {
                let (task, key) = (run.task, run.key.to_owned());
                library(app.clone(), move |lib| check_running(&lib.db, task, &key)).await?;
                output.write_all(b"ok\n").await.map_err(err)?;
            }
            Some(event @ ("login_credentials" | "login_submit"))
                if !verify_only && !allowed && value["username"] == target.username =>
            {
                validate_binding(app, device, run.options, target).await?;
                foreground(device, &target.package).await?;
                let aliases = assignment::device_aliases(app).await;
                let (task, key, options, target) = (
                    run.task,
                    run.key.to_owned(),
                    run.options.clone(),
                    target.clone(),
                );
                if event == "login_credentials" && staged.is_none() {
                    let secret = library(app.clone(), move |lib| {
                        Run {
                            task,
                            key: &key,
                            options: &options,
                            target: &target,
                        }
                        .stage_secret(&mut lib.db, &aliases)
                    })
                    .await?;
                    let mut frame = serde_json::to_vec(&secret)
                        .map_err(|_| "I was unable to pass on the saved password")?;
                    frame.push(b'\n');
                    let sent = output.write_all(&frame).await;
                    frame.fill(0);
                    sent.map_err(|_| "Android has not received a login request")?;
                    staged = Some(secret);
                } else if event == "login_submit"
                    && match value["method"].as_str() {
                        Some("password") => staged.is_some(),
                        Some("remembered") => staged.is_none(),
                        _ => false,
                    }
                {
                    let secret = staged.take();
                    library(app.clone(), move |lib| {
                        Run {
                            task,
                            key: &key,
                            options: &options,
                            target: &target,
                        }
                        .permit(&mut lib.db, &aliases, secret.as_ref())
                    })
                    .await?;
                    allowed = true;
                    output.write_all(b"permit\n").await.map_err(err)?;
                } else {
                    return Err("Android sent an unexpected login request".into());
                }
            }
            None if value["result"].is_object() => {
                let result = value["result"].clone();
                if (result["status"] == "signed_in" && !allowed)
                    || (result["status"] == "already" && (allowed || staged.is_some()))
                {
                    return Err("Android reported the result with an uncoordinated entry stage".into());
                }
                return Ok(result);
            }
            _ => return Err("Android connection interrupted at login".into()),
        }
    }
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let options: Options = serde_json::from_value(config["login_options"].clone())
        .map_err(|_| "No entry parameters")?;
    let options = options.checked()?;
    let target: Destination = serde_json::from_value(config["login_target"].clone())
        .map_err(|_| "No account has been assigned. Open a new preview.")?;
    let run = Run {
        task: id,
        key: session,
        options: &options,
        target: &target,
    };
    let key = session.to_owned();
    let prior = library(app.clone(), move |lib| {
        check_running(&lib.db, id, &key)?;
        state(&lib.db, id)
    })
    .await?;
    if let Some((phase, _, note)) = &prior {
        if phase == "confirmed" {
            return Ok(note.clone());
        }
    }
    let verify_only = prior.is_some();
    let (devices, _) = check_until(
        stop,
        scoped_selection(app, std::slice::from_ref(&target.serial)),
    )
    .await?;
    let device = devices
        .first()
        .ok_or("Android Device or Profile Unavailable")?;
    check_until(stop, validate_binding(app, device, &options, &target)).await?;
    let transport = &device.device.transport;
    let proof = check_until(
        stop,
        crate::match_accounts::assignment_scope(app, transport, &target.serial),
    )
    .await?;
    if proof != target.configured_user {
        return Err("Android’s working profile has changed".into());
    }

    let route = AgentRoute {
        port: adb::server_port(),
        transport_id: device.device.transport_id,
    };
    if options.rotate_proxy && !verify_only {
        check_until(
            stop,
            crate::feed::rotation::before(app, transport, Some(&target.username)),
        )
        .await?;
    }
    ensure_agent(
        app,
        device,
        &options,
        &target,
        route,
        stop,
        (VERSION_ACTION, PROTOCOL),
    )
    .await?;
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
    if options.dialog_wait_time > 0 && !verify_only {
        check_until(stop, async {
            tokio::time::sleep(Duration::from_secs(options.dialog_wait_time)).await;
            Ok(())
        })
        .await?;
    }
    let result = check_until(stop, async {
        tokio::time::timeout(
            Duration::from_secs(150),
            exchange(app, device, &run, route, verify_only),
        )
        .await
        .map_err(|_| "Android did not confirm the result of the entry on time".to_owned())?
    })
    .await?;

    let status = result["status"].as_str().unwrap_or_default();
    if matches!(status, "mfa" | "challenge" | "manual_sso") {
        let key = session.to_owned();
        library(app.clone(),move |lib| {
            check_running(&lib.db,id,&key)?;
            lib.db.execute("INSERT OR IGNORE INTO account_login_attempt(task,session,phase) VALUES(?,?,'operator')",
                params![id,key]).map_err(err)?;
            Ok(())
        }).await?;
    }
    let submitted = status == "signed_in";
    match status {
        "already" | "signed_in" if result["username"] == target.username => (),
        "wrong_account" => return Err("Another account is active in the application".into()),
        "wrong_credentials" => {
            return Err("The app rejected the login data. Check the password you saved.".into())
        }
        "mfa" => {
            return Err("The app asks for a code. Complete the login manually and press \"Repeat.\"".into())
        }
        "challenge" => return Err("The application asks you to undergo a manual security check.".into()),
        "manual_sso" => {
            return Err("Complete the entry via Instagram manually, then click “Repeat”.".into())
        }
        "not_tapped" => return Err("The form of entry has changed. The delivery has stopped.".into()),
        "unavailable" => {
            return Err("Failed to confirm login form or active profile".into())
        }
        _ => return Err("Cannot confirm the target account after logging in".into()),
    }
    check_until(stop, validate_binding(app, device, &options, &target)).await?;
    check_until(stop, foreground(device, &target.package)).await?;
    let aliases = assignment::device_aliases(app).await;
    let (key, account, setup) = (session.to_owned(), target.clone(), options.clone());
    let result = library(app.clone(), move |lib| {
        Run {
            task: id,
            key: &key,
            options: &setup,
            target: &account,
        }
        .verify(&mut lib.db, &aliases, submitted)
    })
    .await?;
    if options.close_app && !verify_only && !stop.is_cancelled() {
        if let Err(error) = check_until(stop, async {
            validate_binding(app, device, &options, &target).await?;
            let user = target.android_user.to_string();
            let output = device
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
                .any(|word| output.contains(word))
            {
                return Err("Android has not confirmed the closure of the application".into());
            }
            Ok(())
        })
        .await
        {
            log_step(app, id, session, format!("Closure of the annex: {error}")).await;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Connection, Options, Destination) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute_batch(
            "
            INSERT INTO account(id,email,pwd,username,device,packagename,platform,logined) VALUES
                (11,'','fixture-pass','alice','REAL','fixture.ig','instagram',0),
                (12,'','different','alice','REAL','fixture.ig','threads',0);
            INSERT INTO warmup_tasks(id,serial,config,state,due) VALUES
                (1,'REAL','{\"script\":\"login\"}','running',0);
            UPDATE activity_session SET token='one' WHERE task=1;
        ",
        )
        .unwrap();
        let options = serde_json::from_value(json!({"platform":"instagram"})).unwrap();
        let target =
            serde_json::from_value(json!({"account_id":11,"username":"alice","serial":"REAL",
            "package":"fixture.ig","android_user":10,"configured_user":"10"}))
            .unwrap();
        (db, options, target)
    }

    #[test]
    fn confirmed_queue_plan_rechecks_bindings_before_any_insert() {
        let (mut db, options, target) = fixture();
        db.execute(
            "INSERT INTO account(id,email,pwd,username,device,packagename,platform) VALUES
             (13,'','','bob','REAL','fixture.ig','instagram')",
            [],
        )
        .unwrap();
        let other = Destination {
            account_id: 13,
            username: "bob".into(),
            ..target.clone()
        };
        let old_plan = || Plan {
            options: options.clone(),
            targets: vec![target.clone(), other.clone()],
        };
        let count = |db: &Connection| {
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        db.execute(
            "INSERT INTO account_match_binding VALUES (13,'REAL','fixture.ig',12)",
            [],
        )
        .unwrap();
        let error = insert_confirmed_plan(&mut db, old_plan(), Default::default(), &HashMap::new())
            .err()
            .unwrap();
        assert!(error.contains("Update the preview"));
        assert_eq!(count(&db), 1);

        db.execute(
            "UPDATE account_match_binding SET android_user=10 WHERE account=13",
            [],
        )
        .unwrap();
        let result =
            insert_confirmed_plan(&mut db, old_plan(), Default::default(), &HashMap::new())
                .unwrap();
        assert_eq!(result.ids.len(), 2);
        assert!(result.errors.is_empty());
        assert_eq!(count(&db), 3);
    }

    #[test]
    fn external_queue_keeps_whole_plan_and_snapshots_atomic() {
        for source in ["api", "mcp"] {
            let (mut db, options, target) = fixture();
            db.execute(
                "INSERT INTO account(id,email,pwd,username,device,packagename,platform) VALUES
                 (13,'','','bob','REAL','fixture.ig','instagram')",
                [],
            )
            .unwrap();
            let other = Destination {
                account_id: 13,
                username: "bob".into(),
                ..target.clone()
            };
            let plan = ExternalPlan {
                options,
                destinations: vec![target, other],
            };
            let enqueue = |db: &mut Connection| {
                plan.enqueue(
                    db,
                    &HashMap::new(),
                    &12345.into(),
                    source,
                    "fixture",
                    Some("12:34"),
                )
            };
            let count = |db: &Connection| {
                db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap()
            };

            db.execute(
                "INSERT INTO account_match_binding VALUES (13,'REAL','fixture.ig',12)",
                [],
            )
            .unwrap();
            assert!(enqueue(&mut db)
                .unwrap_err()
                .contains("Create a new plan"));
            assert_eq!(count(&db), 1);

            db.execute(
                "UPDATE account_match_binding SET android_user=10 WHERE account=13",
                [],
            )
            .unwrap();
            db.execute_batch(
                "CREATE TRIGGER rejected_second_snapshot BEFORE INSERT ON api_task_params
                 WHEN json_extract(NEW.script_config,'$.username')='bob'
                 BEGIN SELECT RAISE(ABORT,'fixture snapshot failure'); END;",
            )
            .unwrap();
            assert!(enqueue(&mut db).is_err());
            assert_eq!(count(&db), 1);
            db.execute_batch("DROP TRIGGER rejected_second_snapshot")
                .unwrap();

            let ids = enqueue(&mut db).unwrap();
            assert_eq!(ids.len(), 2);
            assert_eq!(count(&db), 3);
            for (id, account) in ids.into_iter().zip([11, 13]) {
                let (config, snapshot, due): (String, String, i64) = db
                    .query_row(
                        "SELECT t.config,p.script_config,t.due FROM warmup_tasks t
                     JOIN api_task_params p ON p.task_id=t.id WHERE t.id=?",
                        [id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .unwrap();
                assert_eq!(config, snapshot);
                let config: Value = serde_json::from_str(&config).unwrap();
                assert_eq!(config["source"], source);
                assert_eq!(config["start_time"], "12:34");
                assert_eq!(config["login_target"]["account_id"], account);
                assert_eq!(config["login_target"]["android_user"], 10);
                assert_eq!(due, 12345);
            }
        }
    }

    fn verification_after_retry(db: &Connection) {
        db.execute("UPDATE activity_session SET token='two' WHERE task=1", [])
            .unwrap();
        db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
    }

    #[test]
    fn lost_permit_remains_verification_only_and_a_late_receipt_is_rejected() {
        let (mut db, options, target) = fixture();
        let aliases = HashMap::new();
        let original = Run {
            task: 1,
            key: "one",
            options: &options,
            target: &target,
        };
        let secret = original.stage_secret(&mut db, &aliases).unwrap();
        assert_eq!(secret.password, "fixture-pass");
        assert_eq!(secret.identifier, "alice");
        assert!(original.stage_secret(&mut db, &aliases).is_err());
        original.permit(&mut db, &aliases, Some(&secret)).unwrap();
        assert!(original.permit(&mut db, &aliases, None).is_err());
        recover(&db, &[]).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "failed"
        );
        verification_after_retry(&db);
        let retry = Run {
            key: "two",
            ..original
        };
        assert!(original.verify(&mut db, &aliases, true).is_err());
        assert!(retry.verify(&mut db, &aliases, true).is_err());
        assert!(retry.stage_secret(&mut db, &aliases).is_err());
        assert!(retry.permit(&mut db, &aliases, None).is_err());
        retry.verify(&mut db, &aliases, false).unwrap();
        retry.verify(&mut db, &aliases, false).unwrap();
        recover(&db, &[]).unwrap();
        assert_eq!(
            db.query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "completed"
        );
        assert_eq!(
            db.query_row(
                "SELECT group_concat(logined,'') FROM (SELECT logined FROM account ORDER BY id)",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "10"
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM activity_log WHERE action_type='login'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }

    #[test]
    fn credential_and_binding_drift_and_receipt_rollback_are_atomic() {
        let (mut db, options, target) = fixture();
        let aliases = HashMap::new();
        let run = Run {
            task: 1,
            key: "one",
            options: &options,
            target: &target,
        };
        let secret = run.stage_secret(&mut db, &aliases).unwrap();
        db.execute("UPDATE account SET pwd='new' WHERE id=11", [])
            .unwrap();
        assert!(run.permit(&mut db, &aliases, Some(&secret)).is_err());
        db.execute(
            "UPDATE account SET pwd=?,status=1 WHERE id=11",
            [&secret.password],
        )
        .unwrap();
        assert!(run.permit(&mut db, &aliases, Some(&secret)).is_err());
        db.execute(
            "UPDATE account SET status=0,email='fixture@example.invalid' WHERE id=11",
            [],
        )
        .unwrap();
        assert!(run.permit(&mut db, &aliases, Some(&secret)).is_err());
        db.execute("UPDATE account SET email='' WHERE id=11", [])
            .unwrap();
        run.permit(&mut db, &aliases, Some(&secret)).unwrap();
        db.execute_batch(
            "CREATE TRIGGER journal_refused BEFORE INSERT ON activity_log
            BEGIN SELECT RAISE(FAIL,'fixture'); END;",
        )
        .unwrap();
        assert!(run.verify(&mut db, &aliases, true).is_err());
        assert_eq!(state(&db, 1).unwrap().unwrap().0, "armed");
        assert_eq!(
            db.query_row("SELECT logined FROM account WHERE id=11", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute_batch("DROP TRIGGER journal_refused").unwrap();
        run.verify(&mut db, &aliases, true).unwrap();
        let serialized = json!([
            task_config(SCRIPT, &options, &target),
            state(&db, 1).unwrap()
        ])
        .to_string();
        assert!(!serialized.contains("fixture-pass"));
    }

    #[test]
    fn external_names_are_scoped_and_extra_fields_are_rejected() {
        let (db, options, _) = fixture();
        let aliases = HashMap::from([("tcp:5555".into(), "REAL".into())]);
        let rows = saved_accounts(&db, options.platform, &aliases).unwrap();
        assert!(check_external(
            &json!({"username":"alice","password":"fixture-pass"}),
            &[],
            false
        )
        .is_err());
        assert!(check_external(&json!({"username":"alice","otp":"123456"}), &[], false).is_err());
        assert!(check_external(&json!({}), &[], false).is_err());
        assert!(check_external(&json!({}), &[], true).is_ok());
        assert!(check_external(&json!({}), &["ALICE".into()], false).is_ok());
        assert!(check_external(&json!({"username":"bob"}), &["alice".into()], false).is_err());
        assert_eq!(
            external_accounts(&rows, &["tcp:5555".into()], &[], Some("alice"), &aliases)[0].id,
            11
        );
        assert!(
            external_accounts(&rows, &["REAL".into()], &["missing".into()], None, &aliases)
                .is_empty()
        );
        assert_eq!(
            external_accounts(&rows, &["other".into()], &["alice".into()], None, &aliases)[0].id,
            11
        );
    }
}
