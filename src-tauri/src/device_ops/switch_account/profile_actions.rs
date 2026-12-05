use super::*;
use rusqlite::{types::Value as SqlValue, TransactionBehavior};

mod journal;
mod runner;

pub(crate) use journal::{initialize, recover, settle};
pub(crate) use runner::execute;
pub(super) use runner::open_profile;

pub(crate) fn matches(name: &str) -> bool {
    matches!(name, "follow" | "unfollow")
}

pub(crate) fn schema(name: &str) -> Value {
    let mut schema = serde_json::from_str::<Value>(include_str!("../../feed/mcp_profile_action.json"))
        .expect("profile action schema");
    schema["name"] = json!(name);
    schema["internal_name"] = json!(name);
    schema["summary"] = json!(if name == "follow" { "Follow the given users." } else { "Unfollow the given users." });
    schema
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Operation { Follow, Unfollow }

impl Operation {
    fn name(self) -> &'static str {
        match self { Self::Follow => "follow", Self::Unfollow => "unfollow" }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Access { #[default] Direct, Search }

struct Recipients {
    names: Vec<String>,
    invalid: Vec<String>,
}

pub(super) const EXTERNAL_OPTIONS: &[&str] = &["official_packages", "clone_package_prefix", "switch_account_method", "rotate_proxy",
    "dialog_wait_time", "min_interval", "max_interval", "before_task_custom_script_id", "before_task_wait_secs",
    "before_task_continue_on_error"];

fn recipients<'a>(values: impl IntoIterator<Item = &'a str>) -> Result<Recipients, String> {
    let mut names = Vec::new();
    let mut invalid = Vec::new();
    let mut seen = HashSet::new();
    for value in values.into_iter().map(str::trim).filter(|value| !value.is_empty()) {
        if let Some(name) = assignment::normalized_handle(value) {
            if seen.insert(name.clone()) { names.push(name); }
        } else {
            invalid.push(value.chars().take(120).collect());
        }
    }
    if names.is_empty() { return Err("Provide at least one correct profile name".into()); }
    Ok(Recipients { names, invalid })
}

fn external_input(config: &Value) -> Result<(Access, Recipients), String> {
    let fields = config.as_object().ok_or("The script_config object is expected")?;
    if fields.keys().any(|key| !matches!(key.as_str(), "target_users" | "target_user" | "access_method" | "username")
        && !EXTERNAL_OPTIONS.contains(&key.as_str())) {
        return Err("The script contains unsupported fields".into());
    }
    if fields.get("target_users").is_some_and(|value| !value.is_array() && !value.is_null())
        || fields.get("target_user").is_some_and(|value| !value.is_string() && !value.is_null())
    {
        return Err("Specify target_users as an array or target_user as a string".into());
    }
    let method = if config["access_method"].is_null() { Access::Direct }
        else { serde_json::from_value(config["access_method"].clone()).map_err(err)? };
    let values = config["target_users"].as_array().into_iter().flatten()
        .filter_map(Value::as_str).filter(|value| !value.trim().is_empty()).collect::<Vec<_>>();
    let parsed = if values.is_empty() { recipients(config["target_user"].as_str().unwrap_or_default().split([',', '\n']))? }
        else { recipients(values)? };
    if let Some(invalid) = parsed.invalid.first() { return Err(format!("Incorrect profile name of {invalid}")); }
    Ok((method, parsed))
}

pub(crate) fn validate_external(config: &Value) -> Result<(), String> {
    external_input(config).map(|_| ())
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(crate) struct Plan {
    action: Operation,
    method: Access,
    options: Options,
    targets: Vec<Destination>,
    recipients: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    plan: Plan,
    issues: assignment::Created,
    token: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct Job {
    target: Destination,
    options: Options,
    recipient: String,
    method: Access,
    action: Operation,
}

pub(super) fn campaign_step(options: Options, target: Destination, recipient: &str,
    access: &str, action: &str) -> Result<Value, String> {
    let action: Operation = serde_json::from_value(json!(action)).map_err(err)?;
    let method = match access {
        "search" => Access::Search,
        "direct" => Access::Direct,
        _ => return Err("Unknown way to open a profile".into()),
    };
    let recipient = assignment::normalized_handle(recipient).ok_or("The purpose of the campaign is not a profile name")?;
    if recipient == target.username {
        return Err("Performer and purpose match".into());
    }
    let job = Job { target, options, recipient, method, action };
    Ok(json!({"script":action.name(),"platform":job.options.platform,"package":job.target.package,
        "username":job.target.username,"profile_action":job}))
}

impl Plan {
    pub(super) fn following(options: Options, target: Destination, recipients: Vec<String>) -> Self {
        Self { action: Operation::Unfollow, method: Access::Direct, options, targets: vec![target], recipients }
    }

    fn assignments(&self) -> impl Iterator<Item = (&Destination, &String)> {
        self.targets.iter().flat_map(|target| self.recipients.iter()
            .filter(move |recipient| **recipient != target.username)
            .map(move |recipient| (target, recipient)))
    }

    pub(crate) fn targets(&self) -> Vec<assignment::Target> {
        self.targets.iter().filter(|target| self.recipients.iter().any(|name| *name != target.username))
            .map(|target| assignment::Target { serial: target.serial.clone(),
                username: Some(target.username.clone()), package: Some(target.package.clone()) }).collect()
    }

    pub(crate) fn details(&self) -> Value {
        json!(self.assignments().map(|(target, recipient)| json!({
            "serial":target.serial,"username":target.username,"package":target.package,
            "android_user":target.android_user,"recipient":recipient
        })).collect::<Vec<_>>())
    }

    pub(crate) fn task_count(&self) -> usize { self.assignments().count() }

    pub(crate) fn effective_settings(&self, original: &Value) -> Value {
        let mut normalized = original.as_object().cloned().unwrap_or_default();
        normalized.remove("target_user");
        normalized.insert("access_method".into(), json!(self.method));
        normalized.insert("target_users".into(), json!(self.recipients));
        Value::Object(normalized)
    }

    pub(crate) fn enqueue(&self, db: &mut Connection, aliases: &HashMap<String, String>, due: &SqlValue,
        source: &str, start: Option<&str>) -> Result<Vec<i64>, String> {
        self.enqueue_with_batch(db, aliases, due, source, start, None)
    }

    pub(super) fn enqueue_with_batch(&self, db: &mut Connection, aliases: &HashMap<String, String>, due: &SqlValue,
        source: &str, start: Option<&str>, batch: Option<&str>) -> Result<Vec<i64>, String> {
        use crate::feed::api::storage_error;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage_error)?;
        let ids = self.insert_with_batch(&tx, aliases, due, source, start, batch)?;
        tx.commit().map_err(storage_error)?;
        Ok(ids)
    }

    pub(super) fn insert_with_batch(&self, db: &Connection, aliases: &HashMap<String, String>, due: &SqlValue,
        source: &str, start: Option<&str>, batch: Option<&str>) -> Result<Vec<i64>, String> {
        use crate::feed::api::storage_error;
        let accounts = saved_accounts(db, self.options.platform, aliases).map_err(storage_error)?;
        for target in &self.targets {
            check_saved_binding(&accounts, target)
                .map_err(|reason| format!("{reason}Update the preview."))?;
        }
        if let Some(batch) = batch {
            db.execute("INSERT INTO unfollow_all_batch(id) VALUES(?)", [batch]).map_err(storage_error)?;
        }
        let mut at = due.clone();
        let mut rows = Vec::new();
        for (target, recipient) in self.assignments() {
            let job = Job { target: target.clone(), options: self.options.clone(), recipient: recipient.clone(),
                method: self.method, action: self.action };
            let mut config = json!({"script":self.action.name(),"platform":self.options.platform,
                "username":target.username,"package":target.package,"source":source,"profile_action":job,
                "target_users":[recipient],"access_method":self.method});
            if let Some(start) = start.filter(|value| !value.is_empty()) { config["start_time"] = json!(start); }
            if let Some(batch) = batch { config["unfollow_all_batch"] = json!(batch); }
            rows.push((&target.serial, config.to_string(), at.clone()));
            if let SqlValue::Integer(timestamp) = &mut at {
                *timestamp += 60 * warmup::choose(self.options.min_interval, self.options.max_interval) as i64;
            }
        }
        let mut ids = Vec::with_capacity(rows.len());
        for (serial, config, at) in rows.into_iter().rev() {
            db.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES(?,?,?)", params![serial, config, at]).map_err(storage_error)?;
            let id = db.last_insert_rowid();
            if source != "ui" {
                db.execute("INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)", params![id, config]).map_err(storage_error)?;
            }
            ids.push(id);
        }
        ids.reverse();
        Ok(ids)
    }
}

pub(super) fn check_copied_target(current: &[Destination], previous: Option<&Destination>) -> Result<(), String> {
    if previous.is_some_and(|target| current != std::slice::from_ref(target)) {
        return Err("The original purpose has changed. Reassign the account to duplicate.".into());
    }
    Ok(())
}

async fn preview(app: &AppHandle, serials: &[String], action: Operation, method: Access, options: Options,
    list: &str, previous_target: Option<Destination>) -> Result<Preview, String> {
    if options.account_id.is_none() { return Err("Select a saved executor account".into()); }
    let Recipients { mut names, invalid } = recipients(list.split([',', '\n']))?;
    let super::Preview { plan, mut issues, .. } = prepare(app, serials, options).await?;
    check_copied_target(&plan.targets, previous_target.as_ref())?;
    issues.errors.extend(invalid.into_iter().map(|value| format!("Missed incorrect name {value}")));
    names.retain(|name| {
        let keep = !plan.targets.iter().any(|target| &target.username == name);
        if !keep { issues.errors.push(format!("Missed your own profile @ {name}")); }
        keep
    });
    Ok(Preview { plan: Plan { action, method, options: plan.options, targets: plan.targets, recipients: names },
        issues, token: String::new() })
}

#[tauri::command]
pub(crate) async fn preview_profile_actions(app: AppHandle, serials: Vec<String>, action: String, access_method: String,
    options: Options, list: String, previous_target: Option<Destination>) -> Result<Preview, String> {
    let mut result = preview(&app, &serials, serde_json::from_value(json!(action)).map_err(err)?,
        serde_json::from_value(json!(access_method)).map_err(err)?, options, &list, previous_target).await?;
    result.token = super::super::issue_confirmation(&app, "profile_actions", &result.plan)?;
    Ok(result)
}

#[tauri::command]
pub(crate) async fn create_profile_actions(app: AppHandle, serials: Vec<String>, action: String, access_method: String,
    options: Options, list: String, token: String, previous_target: Option<Destination>) -> Result<assignment::Created, String> {
    let Preview { plan, mut issues, .. } = preview(&app, &serials, serde_json::from_value(json!(action)).map_err(err)?,
        serde_json::from_value(json!(access_method)).map_err(err)?, options, &list, previous_target).await?;
    super::super::use_confirmation(&app, "profile_actions", &token, &plan)?;
    let aliases = assignment::device_aliases(&app).await;
    let created = library(app.clone(), move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let due = lib.db.query_row("SELECT unixepoch()", [], |row| row.get::<_, i64>(0)).map_err(err)?;
        issues.ids = plan.enqueue(&mut lib.db, &aliases, &SqlValue::Integer(due), "ui", None)?;
        Ok(issues)
    }).await?;
    let _ = app.emit("reload_tasks", ());
    Ok(created)
}

pub(crate) async fn external_plan(app: &AppHandle, action: &str, platform: Platform,
    serials: &[String], names: &[String], multi: bool, close_app: bool, config: &Value) -> Result<Plan, String> {
    let action = serde_json::from_value(json!(action)).map_err(err)?;
    let (method, recipients) = external_input(config)?;
    let plan = external_saved_scope(app, platform, serials, names, multi, close_app, config).await?;
    Ok(Plan { action, method, options: plan.options, targets: plan.destinations, recipients: recipients.names })
}

pub(super) async fn external_saved_scope(app: &AppHandle, platform: Platform, serials: &[String],
    names: &[String], multi: bool, close_app: bool, config: &Value) -> Result<login::ExternalPlan, String> {
    if names.iter().any(|name| assignment::normalized_handle(name).is_none()) {
        return Err("Incorrect username account".into());
    }
    let explicit = config.get("username").filter(|value| !value.is_null()).map(|value| {
        value.as_str().and_then(assignment::normalized_handle).ok_or("Incorrect Executive Account")
    }).transpose()?;
    if explicit.as_ref().is_some_and(|name| names.iter().any(|raw| assignment::normalized_handle(raw).as_ref()!=Some(name))) {
        return Err("The username is different from the usernames".into());
    }
    let mut launch = json!({"platform":platform,"close_app":close_app});
    for key in EXTERNAL_OPTIONS {
        if let Some(value) = config.get(*key).filter(|value| !value.is_null()) { launch[*key] = value.clone(); }
    }
    let options = serde_json::from_value(launch).map_err(err)?;
    let plan = login::external_plan_with_options(app, serials, names, explicit.as_deref(), options).await?;
    if !multi && names.is_empty() {
        let mut serials = HashSet::new();
        if plan.destinations.iter().any(|target| !serials.insert(&target.serial)) {
            return Err("Specify performer accounts or enable multiple account mode".into());
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests;
