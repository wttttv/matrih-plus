use super::*;
use rusqlite::{types::Value as SqlValue, TransactionBehavior};

mod ledger;
mod runner;

pub(crate) use ledger::{initialize, recover, settle};
pub(crate) use runner::execute;

pub(crate) const NAME: &str = "follow_back";
pub(crate) const SCHEMA: &str = include_str!("../../feed/mcp_follow_back.json");

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    enable_send_message: bool,
    message_content: String,
    insert_emoji: bool,
    max_follow_count: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enable_send_message: false,
            message_content: String::new(),
            insert_emoji: false,
            max_follow_count: 20,
        }
    }
}

impl Settings {
    pub(crate) fn read(raw: &Value) -> Result<Self, String> {
        if raw.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value::<Self>(raw.clone()).map_err(err)?.checked()
    }

    fn checked(mut self) -> Result<Self, String> {
        self.max_follow_count = self.max_follow_count.clamp(1, 10_000);
        if self.enable_send_message {
            self.message_content = self.message_content.trim().to_owned();
            if self.message_content.is_empty() || self.message_content.len() > 4000
                || self.message_content.contains('\0')
            {
                return Err("Enter a non-empty message up to 4,000 bytes".into());
            }
        }
        Ok(self)
    }
}

#[derive(Serialize)]
pub struct FollowPreview {
    plan: FollowPlan,
    issues: assignment::Created,
    token: String,
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(crate) struct FollowPlan {
    options: Options,
    settings: Settings,
    targets: Vec<Destination>,
}

impl FollowPlan {
    pub(crate) fn targets(&self) -> Vec<assignment::Target> {
        self.targets.iter().map(|target| assignment::Target {
            serial: target.serial.clone(),
            package: Some(target.package.clone()),
            username: Some(target.username.clone()),
        }).collect()
    }

    pub(crate) fn android_users(&self) -> HashMap<String, u32> {
        self.targets.iter().map(|target| (target.serial.clone(), target.android_user)).collect()
    }

    pub(crate) fn effective_settings(&self) -> Value {
        json!(self.settings)
    }

    fn config(&self, target: &Destination, source: &str, start: Option<&str>) -> Value {
        let mut config = json!({"script": NAME, "platform": self.options.platform,
            "username": target.username, "package": target.package, "source": source,
            "follow_back_target": target, "follow_back_options": self.options,
            "follow_back_settings": self.settings});
        if let Some(start) = start.filter(|value| !value.is_empty()) {
            config["start_time"] = json!(start);
        }
        config
    }

    pub(crate) fn enqueue(
        &self, db: &mut Connection, aliases: &HashMap<String, String>, due: &SqlValue,
        source: &str, start: Option<&str>,
    ) -> Result<Vec<i64>, String> {
        use crate::feed::api::storage_error;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage_error)?;
        let accounts = saved_accounts(&tx, self.options.platform, aliases).map_err(storage_error)?;
        for target in &self.targets {
            check_saved_binding(&accounts, target)
                .map_err(|reason| format!("{reason}Update the preview."))?;
        }
        let mut dates = Vec::with_capacity(self.targets.len());
        let mut at = due.clone();
        for target in &self.targets {
            dates.push((target, at.clone()));
            if let SqlValue::Integer(timestamp) = &mut at {
                *timestamp += 60 * warmup::choose(self.options.min_interval, self.options.max_interval) as i64;
            }
        }
        let mut ids = Vec::with_capacity(dates.len());
        for (target, at) in dates.into_iter().rev() {
            let config = self.config(target, source, start).to_string();
            tx.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES(?,?,?)",
                params![target.serial, config, at]).map_err(storage_error)?;
            let id = tx.last_insert_rowid();
            if source != "ui" {
                tx.execute("INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",
                    params![id, config]).map_err(storage_error)?;
            }
            ids.push(id);
        }
        tx.commit().map_err(storage_error)?;
        ids.reverse();
        Ok(ids)
    }
}

pub(crate) fn scheduled_configurations(
    db: &Connection,
    serials: &[String],
    aliases: &HashMap<String, String>,
    raw: &Value,
    snapshot: &Value,
    start: &str,
) -> Result<(Vec<(String, Value)>, Vec<String>), String> {
    let options = serde_json::from_value::<Options>(raw.clone()).map_err(err)?.checked()?;
    let settings = scheduled_settings(snapshot)?;
    let (targets, errors) = scheduled_destinations(db, serials, aliases, &options, raw["enable_multi_account"] == true)?;
    let plan = FollowPlan { options, settings, targets };
    let jobs = plan.targets.iter().map(|target| (target.serial.clone(), plan.config(target, "schedule", Some(start)))).collect();
    Ok((jobs, errors))
}

pub(crate) fn scheduled_settings(snapshot: &Value) -> Result<Settings, String> {
    let mut settings = json!({});
    for key in ["enable_send_message", "message_content", "insert_emoji", "max_follow_count"] {
        if let Some(value) = snapshot.get(key).filter(|value| !value.is_null()) {
            settings[key] = value.clone();
        }
    }
    Settings::read(&settings)
}

async fn preview(app: &AppHandle, serials: &[String], options: Options, settings: Settings) -> Result<FollowPreview, String> {
    let settings = settings.checked()?;
    let Preview { plan, issues, .. } = prepare(app, serials, options).await?;
    Ok(FollowPreview {
        plan: FollowPlan { options: plan.options, settings, targets: plan.targets },
        issues,
        token: String::new(),
    })
}

#[tauri::command]
pub async fn preview_follow_back(app: AppHandle, serials: Vec<String>, options: Options, settings: Settings) -> Result<FollowPreview, String> {
    let mut result = preview(&app, &serials, options, settings).await?;
    result.token = super::super::issue_confirmation(&app, NAME, &result.plan)?;
    Ok(result)
}

#[tauri::command]
pub async fn create_follow_back(app: AppHandle, serials: Vec<String>, options: Options, settings: Settings, token: String) -> Result<assignment::Created, String> {
    let FollowPreview { plan, mut issues, .. } = preview(&app, &serials, options, settings).await?;
    super::super::use_confirmation(&app, NAME, &token, &plan)?;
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

pub(crate) async fn external_plan(
    app: &AppHandle, platform: Platform, serials: &[String], names: &[String], multi: bool,
    close_app: bool, settings: &Value,
) -> Result<FollowPlan, String> {
    if names.iter().any(|name| assignment::normalized_handle(name).is_none()) {
        return Err("Incorrect username account".into());
    }
    let settings = Settings::read(settings)?;
    let plan = login::external_plan(app, platform, serials, names, None, close_app).await?;
    if !multi && names.is_empty() {
        let mut used = HashSet::new();
        if plan.destinations.iter().any(|target| !used.insert(&target.serial)) {
            return Err("For a multi-reference device, specify accounts or enable multi-account mode".into());
        }
    }
    Ok(FollowPlan { options: plan.options, settings, targets: plan.destinations })
}

#[cfg(test)]
mod tests;
