use super::{media::Profile, Task};
use crate::{
    adb::OnlineDevices,
    materials::library,
    warmup::{
        assignment::{device_aliases,targets_with_aliases, Context, Target, Created},
        plans, queue,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

#[derive(Deserialize, Serialize)]
pub struct Launch {
    #[serde(deserialize_with="launch_profile")]
    pub(super) profile: Profile,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub(super) group_zero_overrides: Option<serde_json::Map<String,serde_json::Value>>,
    pub(super) group_settings: bool,
    pub(super) tasks_per_account: u32,
    pub(super) close_app: bool,
    #[serde(flatten)]
    pub(super) hook: super::Hook,
    pub(super) switch_account_method: String,
}

fn launch_profile<'de,D:serde::Deserializer<'de>>(deserializer:D)->Result<Profile,D::Error>{
    let raw=serde_json::Map::deserialize(deserializer)?;
    let mut profile:Profile=serde_json::from_value(serde_json::Value::Object(raw.clone())).map_err(serde::de::Error::custom)?;
    profile.supplied=raw;
    Ok(profile)
}
impl Launch {
    fn resolved_profile(
        &self,
        app: &AppHandle,
        group: i64,
        platform: crate::warmup::Platform,
    ) -> Result<Profile, String> {
        if self.group_settings && group <= 0 {
            if self.profile.is_reel(){
                let mut manual=crate::task_settings::load_post_profile(app.clone(),None)?;
                let supplied=self.group_zero_overrides.as_ref().unwrap_or(&self.profile.supplied);
                manual.extend(supplied.clone());
                return Profile::decode_for(serde_json::Value::Object(manual),platform)

            }
            return Err("The device has no main group".into());
        }
        if !self.group_settings {
            return Ok(self.profile.clone());
        }
        self.overlay_profile(
            crate::task_settings::group_post_overlay(app, group as u64)?,
            platform,
        )
    }

    pub(super) fn overlay_profile(
        &self,
        mut overlay: serde_json::Map<String, serde_json::Value>,
        platform: crate::warmup::Platform,
    ) -> Result<Profile, String> {
        let mut values = serde_json::to_value(&self.profile).map_err(|e| e.to_string())?;
        let reel=platform==crate::warmup::Platform::Instagram && overlay.get("placement").map_or(self.profile.is_reel(),|v|v=="reel");
        if !reel {
        if let Some(title) = overlay.get("title").cloned() {
            overlay.insert("captions".into(), title);
        }
        if let Some(kind) = overlay.get("publish_type").cloned() {
            overlay.insert("content_type".into(), kind);
        }
        }
        values
            .as_object_mut()
            .ok_or("Incorrect profile")?
            .extend(overlay);
        Profile::decode_for(values, platform)
    }
}

#[derive(Serialize)]
pub struct Preview {
    errors: Vec<String>,
    per_device: std::collections::BTreeMap<String, u32>,
    warnings: Vec<String>,
    first_due: u64,
    last_due: u64,
    targets: Vec<Target>,
    tasks: usize,
}

pub(super) fn validate(context: &Context, launch: &Launch) -> Result<(), String> {
    validate_source(context, launch, false)
}
pub(super) fn validate_source(
    context: &Context,
    launch: &Launch,
    group_targets: bool,
) -> Result<(), String> {
    if (context.serials.is_empty() && !group_targets)
        || context.serials.iter().any(|s| s.trim().is_empty())
    {
        return Err("Select the device".into());
    }
    if context.platform == crate::warmup::Platform::Instagram && launch.profile.content_type == 2 {
        return Err("Text Mode Available in Threads".into());
    }
    if context.min_interval > context.max_interval || context.max_interval > 1440 {
        return Err("Check the interval".into());
    }
    if !(1..=9999).contains(&launch.tasks_per_account) {
        return Err("Allows 1 to 9999 tasks per account".into());
    }
    if !launch.group_settings {
        launch.profile.validate()?;
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_feed_assignment(
    app: AppHandle,
    context: Context,
    launch: Launch,
) -> Result<Preview, String> {
    validate(&context, &launch)?;
    let online = app.state::<OnlineDevices>().0.lock().await.clone();
    let aliases=device_aliases(&app).await;
    let handle = app.clone();
    library(app, move |lib| {
        queue::initialize(&lib.db)?;
        let groups = plans::primary_groups(&lib.db)?;
        let candidates = targets_with_aliases(&lib.db,&context,&aliases)?;
        let mut targets = Vec::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let first_due = context.start_at.unwrap_or(now) / 60 * 60;
        let mut errors: Vec<String> = context
            .serials
            .iter()
            .filter(|serial| !online.contains(serial))
            .map(|serial| format!("{serial} : Device disabled"))
            .collect();
        let mut per_device = std::collections::BTreeMap::new();
        let mut warnings = Vec::new();
        for target in &candidates {
            if !online.contains(&target.serial) {
                continue;
            }
            let group = groups.get(&target.serial).copied().unwrap_or_default();
            let profile = match launch.resolved_profile(&handle, group, context.platform) {
                Ok(profile) => profile,
                Err(error) => {
                    errors.push(format!("{}: {error}", target.serial));
                    continue;
                }
            };
            targets.push(target.clone());
            *per_device.entry(target.serial.clone()).or_insert(0) += launch.tasks_per_account;
            if profile.content_type == 2 {
                continue;
            }
            let need = (if profile.content_type == 1 {
                profile.image_count
            } else {
                1
            })
            .saturating_mul(launch.tasks_per_account as usize);
            match profile.available(&lib.db, group, target.username.as_deref().unwrap_or("")) {
                Ok(count) if count < need => warnings.push(format!(
                    "{}: {count} is available, all tasks require {need}",
                    target.serial
                )),
                Err(e) => {
                    warnings.push(format!("{}: failed to estimate the stock: {e}", target.serial))
                }
                _ => (),
            }
        }
        let total = targets.len() * launch.tasks_per_account as usize;
        if total == 0 {
            errors.push("No assignments for selected performers".into());
        }
        let mut last_due = first_due;
        for _ in 1..total {
            last_due += 60 * crate::warmup::choose(context.min_interval, context.max_interval);
        }
        Ok(Preview {
            errors,
            per_device,
            tasks: total,
            targets,
            warnings,
            first_due,
            last_due,
        })
    })
    .await
}

#[tauri::command]
pub async fn create_feed_assignment(
    app: AppHandle,
    context: Context,
    launch: Launch,
    expected: Vec<Target>,
) -> Result<Created, String> {
    validate(&context, &launch)?;
    let online: HashSet<_> = app
        .state::<OnlineDevices>()
        .0
        .lock()
        .await
        .iter()
        .cloned()
        .collect();
    let aliases=device_aliases(&app).await;
    let handle = app.clone();
    library(app, move |lib| {
        queue::initialize(&lib.db)?;
        let db = &lib.db;
        let current = targets_with_aliases(db,&context,&aliases)?;
        if current.is_empty() || current != expected {
            return Err("The assignment has changed".into());
        }
        let groups = plans::primary_groups(db)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let mut due = context.start_at.unwrap_or(now) / 60 * 60;
        let mut result = Created::default();
        for target in current {
            if !online.contains(&target.serial) {
                result.unavailable(aliases.get(&target.serial).unwrap_or(&target.serial));
                continue;
            }
            let group = groups.get(&target.serial).copied().unwrap_or_default();
            let profile = match launch.resolved_profile(&handle, group, context.platform).and_then(|profile| {
                profile.validate()?;
                Ok(profile)
            }) {
                Ok(profile) => profile,
                Err(error) => {
                    result.failed(aliases.get(&target.serial).unwrap_or(&target.serial),&error);
                    continue;
                }
            };
            for job_count in 0..launch.tasks_per_account {
                let start_time: String = if context.start_at.is_some() {
                    db.query_row("SELECT datetime(?,'unixepoch','localtime')",[i64::try_from(due).map_err(|e|e.to_string())?], |row|row.get(0)).map_err(|e|e.to_string())?
                } else { String::new() };
                let task = Task {
                    platform:context.platform,
                    script: "post".into(),
                    expand_prefix: target
                        .package
                        .is_none()
                        .then(|| context.prefix.clone())
                        .filter(|p| !p.trim().is_empty()),
                    package: target
                        .package
                        .clone()
                        .unwrap_or_else(|| context.platform.package().into()),
                    username: target.username.clone(),
                    switch_account_method: launch.switch_account_method.clone(),
                    group,
                    launch_options: serde_json::json!({"tasks_per_account":launch.tasks_per_account,"start_time":start_time,
                        "settings":if launch.group_settings { "group" } else { "custom" },
                        "official_packages":context.packages,"clone_package_prefix":context.prefix,
                        "enable_multi_account":context.multi,"min_interval":context.min_interval,"max_interval":context.max_interval}).as_object().cloned().unwrap_or_default(),
                    job_count: job_count as usize,
                    close_app: launch.close_app,
                    hook: launch.hook.clone(),
                    profile: profile.clone(),
                };
                let config = serde_json::to_string(&task).map_err(|e| e.to_string())?;
                result.insert(db,aliases.get(&target.serial).unwrap_or(&target.serial),&config,due,|db,id|task.save_snapshot(db,id));
                due += 60 * crate::warmup::choose(context.min_interval, context.max_interval);
            }
        }

        Ok(result)
    })
    .await
}
