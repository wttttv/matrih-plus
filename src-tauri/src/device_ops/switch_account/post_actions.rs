use super::*;
use crate::boost_comments::links;
use rusqlite::{types::Value as SqlValue, TransactionBehavior};

mod journal;
mod runner;

pub(crate) use journal::{initialize, recover, settle};
pub(crate) use runner::execute;
pub(super) use runner::open_post;
pub(crate) const SCRIPTS: [&str; 5] = ["view", "like", "favorite", "comment", "repost"];
const PREVIEW: &str = "post_actions";

pub(crate) fn matches(name: &str) -> bool {
    SCRIPTS.contains(&name)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    View,
    Like,
    Favorite,
    Comment,
    Repost,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Like => "like",
            Self::Favorite => "favorite",
            Self::Comment => "comment",
            Self::Repost => "repost",
        }
    }

    fn check(self, platform: Platform) -> Result<(), String> {
        if self == Self::Repost && platform != Platform::Threads {
            return Err("Repost by link is available in Threads".into());
        }
        Ok(())
    }
}

pub(crate) fn schema(name: &str, platform: Platform) -> Result<Value, String> {
    let action: Action = serde_json::from_value(json!(name)).map_err(err)?;
    action.check(platform)?;
    let mut properties = json!({
        "target_post_urls":{"type":"array","items":{"type":"string"},"description":"Publication URLs. A nonempty list takes precedence."},
        "target_post_url":{"type":"string","description":"Publication URLs separated by commas or newlines."}
    });
    let mut required = Vec::<&str>::new();
    let summary = match action {
        Action::View => {
            properties["view_duration"] = json!({"type":"integer","default":10,"minimum":1,"description":"Seconds on the publication."});
            properties["view_durations"] = json!({"type":"array","items":{"type":"integer","minimum":1},"minItems":2,"maxItems":2,
                "description":"Inclusive minimum and maximum seconds. Overrides view_duration."});
            "View each publication for the specified time."
        }
        Action::Comment => {
            properties["comment_content"] = json!({"type":"string","description":"Comment alternatives separated by newlines."});
            properties["comment_order"] =
                json!({"type":"string","enum":["random","sequential"],"default":"random"});
            properties["insert_emoji"] = json!({"type":"boolean","default":false});
            required.push("comment_content");
            "Write a new top-level comment on each publication."
        }
        Action::Like => "Like each publication.",
        Action::Favorite => "Save each publication.",
        Action::Repost => "Repost each Threads publication.",
    };
    let fields: Vec<_> = properties
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| {
            let mut field =
                json!({"key":key,"type":value["type"],"required":required.contains(&key.as_str())});
            for property in ["description", "default", "enum"] {
                if let Some(value) = value.get(property) {
                    field[property] = value.clone();
                }
            }
            field
        })
        .collect();
    let platforms = if action == Action::Repost {
        vec!["threads"]
    } else {
        vec!["instagram", "threads"]
    };
    Ok(
        json!({"name":name,"internal_name":name,"available":true,"platforms":platforms,"summary":summary,
        "fan_out":{"kind":"per_target"},"fields":fields,"config_schema":{"type":"object","properties":properties,"required":required,
            "anyOf":[{"required":["target_post_urls"]},{"required":["target_post_url"]}]}}),
    )
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Post {
    pub(super) url: String,
    pub(super) code: String,
}

pub(super) fn post_url(value: &str, platform: Platform) -> Result<Post, &'static str> {
    if let Some((_, rest)) = value.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.contains(':') || authority.contains('@') {
            return Err("The link to the publication indicates the port or user");
        }
    }
    let link = links::parse(value, platform)?;
    if link.comment.is_some() {
        return Err("I need a link to the entire publication");
    }
    Ok(Post {
        url: link.url,
        code: link.post,
    })
}

fn post_urls<'a>(
    values: impl IntoIterator<Item = &'a str>,
    platform: Platform,
) -> Result<(Vec<Post>, Vec<String>), String> {
    let mut links = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    for value in values
        .into_iter()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        match post_url(value, platform) {
            Ok(post) if seen.insert(post.code.clone()) => links.push(post),
            Ok(_) => {}
            Err(reason) => errors.push(format!(
                "{} · {}",
                value.chars().take(120).collect::<String>(),
                reason
            )),
        }
    }
    if links.is_empty() {
        Err(errors
            .into_iter()
            .next()
            .unwrap_or_else(|| "Provide at least one link to the publication".into()))
    } else {
        Ok((links, errors))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Settings {
    view_durations: [u64; 2],
    comment_content: String,
    comment_order: String,
    insert_emoji: bool,
}

fn seconds(value: &Value, fallback: u64) -> u64 {
    const MAX_SECONDS: i64 = i64::MAX / 1000;
    if let Some(seconds) = value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
    {
        return seconds.clamp(1, MAX_SECONDS) as u64;
    }
    value
        .as_u64()
        .map_or(fallback, |seconds| seconds.min(MAX_SECONDS as u64))
}

fn variants(value: &str) -> impl Iterator<Item = &str> {
    value.lines().map(str::trim).filter(|line| !line.is_empty())
}

const MAX_COMMENT: usize = 4000;

impl Settings {
    fn read(raw: &Value, actions: &[Action]) -> Result<Self, String> {
        let duration = seconds(&raw["view_duration"], 10);
        let view_durations = match raw["view_durations"].as_array().map(Vec::as_slice) {
            Some([min, max]) => {
                let low = seconds(min, 5);
                let high = seconds(max, 30);
                [low.min(high), high]
            }
            _ => [duration, duration],
        };
        let comment_content = raw["comment_content"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let comment_order = raw["comment_order"].as_str().unwrap_or("random").to_owned();
        let insert_emoji = raw["insert_emoji"].as_bool().unwrap_or(false);
        if actions.contains(&Action::Comment) {
            if !matches!(comment_order.as_str(), "random" | "sequential") {
                return Err("Check the order of comments".into());
            }
            let candidates = variants(&comment_content).collect::<Vec<_>>();
            if candidates.is_empty()
                || candidates
                    .iter()
                    .any(|line| line.len() > MAX_COMMENT || line.contains('\0'))
            {
                return Err(
                    "Specify at least one comment up to 4,000 bytes without zero characters".into(),
                );
            }
        }
        Ok(Self {
            view_durations,
            comment_content,
            comment_order,
            insert_emoji,
        })
    }
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(crate) struct Plan {
    options: Options,
    targets: Vec<Destination>,
    links: Vec<Post>,
    actions: Vec<Action>,
    settings: Settings,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    plan: Plan,
    issues: assignment::Created,
    token: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct Job {
    options: Options,
    target: Destination,
    post: Post,
    action: Action,
    view_seconds: u64,
    comment: Option<String>,
}

pub(super) fn campaign_step(
    options: Options,
    target: Destination,
    url: &str,
    action: &str,
    view_seconds: u64,
    comment: Option<String>,
) -> Result<Value, String> {
    let action: Action = serde_json::from_value(json!(action)).map_err(err)?;
    action.check(options.platform)?;
    let post = post_url(url, options.platform)?;
    let job = Job { options, target, post, action, view_seconds, comment };
    Ok(json!({"script":action.name(),"platform":job.options.platform,"package":job.target.package,
        "username":job.target.username,"target_post_url":job.post.url,"post_action":job}))
}

impl Plan {
    pub(crate) fn targets(&self) -> Vec<assignment::Target> {
        self.targets
            .iter()
            .map(|target| assignment::Target {
                serial: target.serial.clone(),
                username: Some(target.username.clone()),
                package: Some(target.package.clone()),
            })
            .collect()
    }

    pub(crate) fn task_count(&self) -> usize {
        self.targets.len() * self.links.len() * self.actions.len()
    }
    pub(crate) fn link_count(&self) -> usize {
        self.links.len()
    }

    pub(crate) fn details(&self) -> Value {
        let mut details = Vec::with_capacity(self.task_count());
        for target in &self.targets {
            for link in &self.links {
                for action in &self.actions {
                    details.push(json!({"serial":target.serial,"username":target.username,"package":target.package,
                "android_user":target.android_user,"url":link.url,"action":action}));
                }
            }
        }
        json!(details)
    }

    pub(crate) fn effective_settings(&self, original: &Value) -> Value {
        let mut normalized = original.clone();
        normalized
            .as_object_mut()
            .unwrap()
            .remove("target_post_url");
        normalized["target_post_urls"] = json!(self
            .links
            .iter()
            .map(|post| post.url.as_str())
            .collect::<Vec<_>>());
        normalized
    }

    pub(crate) fn enqueue(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        due: &SqlValue,
        source: &str,
        start: Option<&str>,
    ) -> Result<Vec<i64>, String> {
        use crate::feed::api::storage_error;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage_error)?;
        let accounts =
            saved_accounts(&tx, self.options.platform, aliases).map_err(storage_error)?;
        for target in &self.targets {
            check_saved_binding(&accounts, target)
                .map_err(|reason| format!("{reason}Update the preview."))?;
        }
        let candidates = variants(&self.settings.comment_content).collect::<Vec<_>>();
        let mut at = due.clone();
        let mut rows = Vec::with_capacity(self.task_count());
        for target in &self.targets {
            for post in &self.links {
                for &action in &self.actions {
                    let comment = (action == Action::Comment).then(|| {
                        let index = if self.settings.comment_order == "sequential" {
                            (rows.len() + usize::from(source == "api")) % candidates.len()
                        } else {
                            warmup::choose(0, candidates.len() as u64 - 1) as usize
                        };
                        let content = candidates[index];
                        if self.settings.insert_emoji {
                            warmup::text::with_emoji(content)
                        } else {
                            content.to_owned()
                        }
                    });
                    let view_seconds = if action == Action::View {
                        warmup::choose(
                            self.settings.view_durations[0],
                            self.settings.view_durations[1],
                        )
                    } else {
                        0
                    };
                    let job = Job {
                        target: target.clone(),
                        options: self.options.clone(),
                        post: post.clone(),
                        action,
                        view_seconds,
                        comment,
                    };
                    let mut config = json!({"script":action.name(),"platform":self.options.platform,"username":target.username,
                        "package":target.package,"source":source,"post_action":job,"target_post_url":post.url});
                    if let Some(start) = start.filter(|value| !value.is_empty()) {
                        config["start_time"] = json!(start);
                    }
                    rows.push((&target.serial, config.to_string(), at.clone()));
                    if let SqlValue::Integer(timestamp) = &mut at {
                        *timestamp = timestamp.saturating_add(
                            60 * warmup::choose(
                                self.options.min_interval,
                                self.options.max_interval,
                            ) as i64,
                        );
                    }
                }
            }
        }
        let mut ids = Vec::with_capacity(rows.len());
        for (serial, config, at) in rows.into_iter().rev() {
            tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due) VALUES(?,?,?)",
                params![serial, config, at],
            )
            .map_err(storage_error)?;
            let id = tx.last_insert_rowid();
            if source != "ui" {
                tx.execute(
                    "INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",
                    params![id, config],
                )
                .map_err(storage_error)?;
            }
            ids.push(id);
        }
        tx.commit().map_err(storage_error)?;
        ids.reverse();
        Ok(ids)
    }
}

fn external_input(
    name: &str,
    platform: Platform,
    config: &Value,
) -> Result<(Action, Vec<Post>, Settings), String> {
    let action: Action = serde_json::from_value(json!(name)).map_err(err)?;
    let schema = schema(name, platform)?;
    let fields = config.as_object().ok_or("The script_config object is expected")?;
    for (key, value) in fields {
        if key == "username" || profile_actions::EXTERNAL_OPTIONS.contains(&key.as_str()) {
            continue;
        }
        let property = &schema["config_schema"]["properties"][key.as_str()];
        let correct = match property["type"].as_str() {
            Some("string") => value.is_string() || value.is_null(),
            Some("array") => value.is_array() || value.is_null(),
            Some("integer") => {
                value.as_i64().is_some()
                    || value.as_u64().is_some()
                    || value
                        .as_str()
                        .is_some_and(|text| text.trim().parse::<i64>().is_ok())
                    || value.is_null()
            }
            Some("boolean") => value.is_boolean() || value.is_null(),
            _ => false,
        };
        if !correct {
            return Err(format!("Unsupported field or value of {key}"));
        }
    }
    let list = config["target_post_urls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>();
    let (links, issues) = if list.is_empty() {
        post_urls(
            config["target_post_url"]
                .as_str()
                .unwrap_or_default()
                .split([',', '\n']),
            platform,
        )?
    } else {
        post_urls(list, platform)?
    };
    if let Some(issue) = issues.into_iter().next() {
        return Err(issue);
    }
    Ok((action, links, Settings::read(config, &[action])?))
}

pub(crate) fn validate_external(
    name: &str,
    platform: Platform,
    config: &Value,
) -> Result<(), String> {
    external_input(name, platform, config).map(|_| ())
}

pub(crate) async fn external_plan(
    app: &AppHandle,
    name: &str,
    platform: Platform,
    serials: &[String],
    names: &[String],
    multi: bool,
    close_app: bool,
    config: &Value,
) -> Result<Plan, String> {
    let (action, links, settings) = external_input(name, platform, config)?;
    let scope = profile_actions::external_saved_scope(
        app, platform, serials, names, multi, close_app, config,
    )
    .await?;
    Ok(Plan {
        options: scope.options,
        targets: scope.destinations,
        links,
        actions: vec![action],
        settings,
    })
}

#[derive(Deserialize)]
pub(crate) struct Launch {
    options: Options,
    serials: Vec<String>,
    actions: Vec<Action>,
    list: String,
    settings: Value,
    previous_target: Option<Destination>,
}

async fn preview(app: &AppHandle, request: Launch) -> Result<Preview, String> {
    if request.options.account_id.is_none() {
        return Err("Select a saved executor account".into());
    }
    if request.actions.is_empty() {
        return Err("Choose at least one action".into());
    }
    let mut actions = Vec::new();
    for action in request.actions {
        action.check(request.options.platform)?;
        if !actions.contains(&action) {
            actions.push(action);
        }
    }
    let (links, errors) = post_urls(request.list.split([',', '\n']), request.options.platform)?;
    let settings = Settings::read(&request.settings, &actions)?;
    let super::Preview {
        plan, mut issues, ..
    } = prepare(app, &request.serials, request.options).await?;
    profile_actions::check_copied_target(&plan.targets, request.previous_target.as_ref())?;
    issues.errors.extend(errors);
    Ok(Preview {
        plan: Plan {
            options: plan.options,
            targets: plan.targets,
            links,
            actions,
            settings,
        },
        issues,
        token: String::new(),
    })
}

#[tauri::command]
pub(crate) async fn preview_post_actions(
    app: AppHandle,
    request: Launch,
) -> Result<Preview, String> {
    let mut prepared = preview(&app, request).await?;
    prepared.token = super::super::issue_confirmation(&app, PREVIEW, &prepared.plan)?;
    Ok(prepared)
}

#[tauri::command]
pub(crate) async fn create_post_actions(
    app: AppHandle,
    request: Launch,
    token: String,
) -> Result<assignment::Created, String> {
    let Preview {
        plan, mut issues, ..
    } = preview(&app, request).await?;
    super::super::use_confirmation(&app, PREVIEW, &token, &plan)?;
    let aliases = assignment::device_aliases(&app).await;
    let created = library(app.clone(), move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let due = lib
            .db
            .query_row("SELECT unixepoch()", [], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        issues.ids = plan.enqueue(&mut lib.db, &aliases, &SqlValue::Integer(due), "ui", None)?;
        Ok(issues)
    })
    .await?;
    let _ = app.emit("reload_tasks", ());
    Ok(created)
}

#[cfg(test)]
mod tests;
