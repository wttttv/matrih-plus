use super::{
    assignment, check_saved_binding, err, library, params, prepare, saved_accounts, AppHandle,
    Connection, Destination, OptionalExtension, Options, Platform,
};
use rusqlite::TransactionBehavior;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod discovery;
mod execute;
mod lifecycle;
mod message;
mod runner;
mod steps;

pub(crate) use execute::run;
pub(crate) use lifecycle::{recover, settle, stop_batch};

pub(super) fn guard_step_parent(db: &Connection, task: i64) -> Result<(), String> {
    steps::guard_parent(db, task)
}

const MAX_IMPORT: usize = 100_000;
const NAME: &str = "super_marketing";
const AGENT_VERSION: (&str, u64) = ("super_marketing_version", 4);

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DataType {
    Usernames,
    PostLinks,
}

impl DataType {
    fn name(self) -> &'static str {
        match self {
            Self::Usernames => "usernames",
            Self::PostLinks => "post_links",
        }
    }

    fn read(value: String) -> rusqlite::Result<Self> {
        match value.as_str() {
            "usernames" => Ok(Self::Usernames),
            "post_links" => Ok(Self::PostLinks),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }

    fn normalize(self, value: &str) -> Option<(String, String)> {
        if self == Self::Usernames {
            return assignment::normalized_handle(value).map(|name| (name.clone(), name));
        }
        [Platform::Instagram, Platform::Threads]
            .into_iter()
            .find_map(|platform| {
                let post = super::post_actions::post_url(value, platform).ok()?;
                Some((format!("{}:{}", platform.name(), post.code), post.url))
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Strategy {
    SharedPool,
    ConsumeOnce,
}

impl Strategy {
    fn name(self) -> &'static str {
        match self {
            Self::SharedPool => "shared_pool",
            Self::ConsumeOnce => "consume_once",
        }
    }

    fn read(value: String) -> rusqlite::Result<Self> {
        match value.as_str() {
            "shared_pool" => Ok(Self::SharedPool),
            "consume_once" => Ok(Self::ConsumeOnce),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum ImportMode {
    #[default]
    Append,
    Replace,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
enum Access {
    #[default]
    Search,
    Direct,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(default)]
struct Features {
    #[serde(alias = "followUsers")]
    follow_users: bool,
    #[serde(alias = "unfollowUsers")]
    unfollow_users: bool,
    #[serde(alias = "sendDM")]
    send_dm: bool,
    #[serde(alias = "boostPosts")]
    boost_posts: bool,
    #[serde(alias = "massComment")]
    mass_comment: bool,
    #[serde(alias = "reportAccount")]
    report_account: bool,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
struct Posts {
    skip_posts_count: usize,
    max_posts_count: usize,
    repeat_times: usize,
    view_durations: [u64; 2],
    enable_like: bool,
    enable_favorite: bool,
    enable_repost: bool,
    enable_share: bool,
}

impl Default for Posts {
    fn default() -> Self {
        Self {
            skip_posts_count: 0,
            max_posts_count: 1,
            repeat_times: 1,
            view_durations: [5, 30],
            enable_like: false,
            enable_favorite: false,
            enable_repost: false,
            enable_share: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
enum TextOrder {
    #[default]
    Random,
    Sequential,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
enum MessageFormat {
    #[default]
    Multiline,
    Spintax,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(default)]
struct Message {
    message_contents: String,
    message_order: TextOrder,
    message_format: MessageFormat,
    insert_emoji: bool,
    generate_by_chatgpt: bool,
    chatgpt_prompt: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(default)]
struct Comment {
    comment_content: String,
    comment_order: TextOrder,
    insert_emoji: bool,
    generate_by_chatgpt: bool,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    #[serde(alias = "accessMethod")]
    access_method: Access,
    features: Features,
    #[serde(alias = "postSettings")]
    post_settings: Posts,
    #[serde(alias = "dmSettings")]
    dm_settings: Message,
    #[serde(alias = "commentSettings")]
    comment_settings: Comment,
    task_finish_wait_time: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            access_method: Access::default(),
            features: Features::default(),
            post_settings: Posts::default(),
            dm_settings: Message::default(),
            comment_settings: Comment::default(),
            task_finish_wait_time: 30,
        }
    }
}

impl Settings {
    fn checked(self, data_type: DataType, platform: Platform) -> Result<Self, String> {
        let features = &self.features;
        let post = &self.post_settings;
        if features.report_account
            || post.enable_share
            || (platform == Platform::Instagram && post.enable_repost)
        {
            return Err("There is an unsupported action in the settings".into());
        }
        let profiles = features.follow_users || features.unfollow_users || features.send_dm;
        if data_type == DataType::PostLinks && profiles {
            return Err("For actions with the account, select a set of profiles".into());
        }
        if !profiles && self.post_actions().is_empty() {
            return Err("Choose at least one action".into());
        }
        if post.skip_posts_count > 8
            || !(1..=50).contains(&post.max_posts_count)
            || !(1..=20).contains(&post.repeat_times)
            || post.view_durations[0] > post.view_durations[1]
            || post.view_durations[1] > 300
            || self.task_finish_wait_time > 300
        {
            return Err("Check the limits of publications, repetitions, and expectations".into());
        }
        let message = &self.dm_settings;
        if features.send_dm
            && message.message_contents.trim().is_empty()
            && (!message.generate_by_chatgpt || message.chatgpt_prompt.trim().is_empty())
        {
            return Err("Specify the text of the message or instructions for generation".into());
        }
        let comment = &self.comment_settings;
        if features.mass_comment
            && !comment.generate_by_chatgpt
            && comment.comment_content.trim().is_empty()
        {
            return Err("Include the text of the comment".into());
        }
        Ok(self)
    }

    fn profile_actions(&self, platform: Platform) -> Vec<StepAction> {
        use StepAction::*;
        let flags = &self.features;
        let middle = match platform {
            Platform::Instagram => [(flags.send_dm, Message), (flags.unfollow_users, Unfollow)],
            Platform::Threads => [(flags.unfollow_users, Unfollow), (flags.send_dm, Message)],
        };
        std::iter::once((flags.follow_users, Follow))
            .chain(middle)
            .filter_map(|(enabled, action)| enabled.then_some(action))
            .collect()
    }

    fn post_actions(&self) -> Vec<StepAction> {
        use StepAction::*;
        let boost = self.features.boost_posts;
        let post = &self.post_settings;
        [
            (boost && post.view_durations[1] > 0, View),
            (boost && post.enable_like, Like),
            (boost && post.enable_favorite, Favorite),
            (boost && post.enable_repost, Repost),
            (self.features.mass_comment, Comment),
        ]
        .into_iter()
        .filter_map(|(enabled, action)| enabled.then_some(action))
        .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepAction {
    Follow,
    Message,
    Unfollow,
    View,
    Like,
    Favorite,
    Repost,
    Comment,
}

#[derive(Deserialize)]
pub(crate) struct Import {
    dataset_id: Option<i64>,
    data_type: DataType,
    strategy: Strategy,
    label: Option<String>,
    #[serde(default)]
    entries: Vec<String>,
    #[serde(default, alias = "rawText")]
    raw_text: String,
    #[serde(default)]
    mode: ImportMode,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Dataset {
    id: i64,
    data_type: DataType,
    strategy: Strategy,
    label: String,
    total: i64,
    consumed: i64,
    available: i64,
}

#[derive(Default, Serialize)]
struct ImportSummary {
    inserted: usize,
    duplicates: usize,
    skipped_empty: usize,
    invalid: usize,
    removed: usize,
    truncated: usize,
    rejections: Vec<ImportRejection>,
}

#[derive(Serialize)]
struct ImportRejection {
    line: usize,
    reason: &'static str,
    value: String,
}

impl ImportSummary {
    fn reject(&mut self, line: usize, value: &str, reason: &'static str) {
        self.rejections.push(ImportRejection {
            line,
            reason,
            value: value.chars().take(120).collect(),
        });
    }
}

#[derive(Serialize)]
pub(crate) struct Imported {
    pub(crate) dataset: Option<Dataset>,
    summary: ImportSummary,
}

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    id: i64,
    value: String,
    consumed: bool,
}

#[derive(Deserialize)]
pub(crate) struct Launch {
    serials: Vec<String>,
    options: Options,
    dataset_id: i64,
    #[serde(default)]
    merge_same_username_tasks: bool,
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    previous_target: Option<Destination>,
    #[serde(skip)]
    one_per_device: bool,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Preferences {
    data_type: DataType,
    settings: Settings,
    #[serde(default)]
    merge_same_username_tasks: bool,
    #[serde(default)]
    usernames_dataset: Option<i64>,
    #[serde(default)]
    post_links_dataset: Option<i64>,
    #[serde(default)]
    task_interval: [u64; 2],
}

#[derive(Deserialize)]
pub(crate) struct ExternalRun {
    serials: Vec<String>,
    dataset_id: i64,
    #[serde(default)]
    enable_multi_account: bool,
    #[serde(default)]
    merge_same_username_tasks: bool,
    #[serde(default)]
    script_config: Settings,
    #[serde(flatten)]
    launch_options: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
struct Assignment {
    executor_index: usize,
    start: usize,
    end: usize,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
struct Plan {
    options: Options,
    dataset: Dataset,
    settings: Settings,
    profile_actions: Vec<StepAction>,
    post_actions: Vec<StepAction>,
    targets: Vec<Destination>,
    entries: Vec<Entry>,
    assignments: Vec<Assignment>,
    merge_same_username_tasks: bool,
    assignment_count: usize,
    task_count: usize,
}

#[derive(Clone, Deserialize, Serialize)]
struct Job {
    campaign_id: String,
    dataset_id: i64,
    data_type: DataType,
    #[serde(default)]
    strategy: Option<Strategy>,
    target: Destination,
    options: Options,
    settings: Settings,
    entries: Vec<Entry>,
    target_job_counts: Vec<usize>,
    tolerant_failures: bool,
}

impl Job {
    fn link_passes(&self) -> Vec<(usize, usize)> {
        let targets = 0..self.entries.len();
        let repeats = 0..if self.settings.features.boost_posts {
            self.settings.post_settings.repeat_times
        } else {
            1
        };
        if self.options.platform == Platform::Instagram {
            repeats
                .flat_map(|repeat| targets.clone().map(move |target| (target, repeat)))
                .collect()
        } else {
            targets
                .flat_map(|target| repeats.clone().map(move |repeat| (target, repeat)))
                .collect()
        }
    }
}

impl Plan {
    fn jobs(&self, campaign_id: &str) -> Vec<Job> {
        let mut jobs = Vec::with_capacity(self.task_count);
        for assignment in &self.assignments {
            let entries = &self.entries[assignment.start..assignment.end];
            let batch_size = if self.merge_same_username_tasks {
                entries.len()
            } else {
                1
            };
            for (index, group) in entries.chunks(batch_size).enumerate() {
                let first = index * batch_size + assignment.start;
                jobs.push(Job {
                    campaign_id: campaign_id.into(),
                    dataset_id: self.dataset.id,
                    data_type: self.dataset.data_type,
                    strategy: Some(self.dataset.strategy),
                    target: self.targets[assignment.executor_index].clone(),
                    options: self.options.clone(),
                    settings: self.settings.clone(),
                    entries: group.to_vec(),
                    target_job_counts: (first..first + group.len()).collect(),
                    tolerant_failures: self.merge_same_username_tasks,
                });
            }
        }
        jobs
    }

    fn enqueue(
        &self,
        db: &mut Connection,
        aliases: &std::collections::HashMap<String, String>,
        source: &str,
        due: i64,
    ) -> Result<Vec<i64>, String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let current = dataset(&tx, self.dataset.id)?;
        let (entries, _) = eligible_entries(
            ordered_entries(&tx, &current)?,
            current.data_type,
            self.options.platform,
        );
        if current != self.dataset || entries != self.entries || self.task_count == 0 {
            return Err("Target set changed. Update the preview.".into());
        }
        let accounts = saved_accounts(&tx, self.options.platform, aliases).map_err(err)?;
        for assignment in &self.assignments {
            check_saved_binding(&accounts, &self.targets[assignment.executor_index])
                .map_err(|reason| format!("{reason}Update the preview."))?;
        }
        let campaign_id = uuid::Uuid::new_v4().to_string();
        if self.dataset.strategy == Strategy::ConsumeOnce {
            reserve_entries(&tx, self.dataset.id, &self.entries, &campaign_id)?;
        }
        let mut at = due;
        let mut rows = Vec::with_capacity(self.task_count);
        for job in self.jobs(&campaign_id) {
            let config = json!({"script":NAME,"platform":job.options.platform,"source":source,
                "package":job.target.package,"username":job.target.username,"campaign":job});
            rows.push((job.target.serial, config.to_string(), at));
            at = at.saturating_add(
                60 * super::warmup::choose(self.options.min_interval, self.options.max_interval)
                    as i64,
            );
        }
        let mut ids = Vec::with_capacity(rows.len());
        for (serial, config, at) in rows.into_iter().rev() {
            tx.execute(
                "INSERT INTO warmup_tasks(serial,config,due) VALUES(?,?,?)",
                params![serial, config, at],
            )
            .map_err(err)?;
            let id = tx.last_insert_rowid();
            if source != "ui" {
                tx.execute(
                    "INSERT INTO api_task_params(task_id,script_config) VALUES(?,?)",
                    params![id, config],
                )
                .map_err(err)?;
            }
            ids.push(id);
        }
        tx.commit().map_err(err)?;
        ids.reverse();
        Ok(ids)
    }
}

#[derive(Serialize)]
pub(crate) struct Preview {
    plan: Plan,
    issues: assignment::Created,
    token: String,
}

fn distribute(executors: usize, entries: usize, strategy: Strategy) -> Vec<Assignment> {
    let mut start = 0;
    (0..executors)
        .filter_map(|executor_index| {
            if strategy == Strategy::SharedPool {
                return (entries > 0).then_some(Assignment {
                    executor_index,
                    start: 0,
                    end: entries,
                });
            }
            let end =
                start + entries / executors + usize::from(executor_index < entries % executors);
            let assignment = (start < end).then_some(Assignment {
                executor_index,
                start,
                end,
            });
            start = end;
            assignment
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct DatasetPage {
    dataset: Dataset,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum DatasetChange {
    Edit { label: String, strategy: Strategy },
    Clear,
    RemoveEntry { entry_id: i64 },
    ReleaseEntry { entry_id: i64 },
    Delete,
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    initialize_datasets(db)?;
    steps::initialize(db)?;
    message::initialize(db)?;
    discovery::initialize(db)?;
    lifecycle::initialize(db)
}

fn initialize_datasets(db: &Connection) -> Result<(), String> {
    let needs_migration = |db: &Connection| {
        db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table'
        AND name='super_marketing_reservation')",
            [],
            |row| row.get(0),
        )
        .map_err(err)
    };
    let upgrade = if db.is_autocommit() && needs_migration(db)? {
        Some(
            rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)
                .map_err(err)?,
        )
    } else {
        None
    };
    let db = upgrade.as_deref().unwrap_or(db);
    let migrate: bool = needs_migration(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS super_marketing_dataset (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            data_type TEXT NOT NULL CHECK(data_type IN ('usernames','post_links')),
            strategy TEXT NOT NULL CHECK(strategy IN ('shared_pool','consume_once')),
            label TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS super_marketing_entry (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            dataset_id INTEGER NOT NULL REFERENCES super_marketing_dataset(id) ON DELETE CASCADE,
            identity TEXT NOT NULL,
            value TEXT NOT NULL,
            consumed_by TEXT,
            consumed_at REAL,
            updated_at REAL NOT NULL DEFAULT (unixepoch('subsec')),
            UNIQUE(dataset_id,identity)
        );
        CREATE INDEX IF NOT EXISTS super_marketing_entry_available
            ON super_marketing_entry(dataset_id,updated_at,id) WHERE consumed_by IS NULL;
        CREATE TABLE IF NOT EXISTS super_marketing_reservation (
            dataset_id INTEGER NOT NULL REFERENCES super_marketing_dataset(id) ON DELETE CASCADE,
            identity TEXT NOT NULL, original_entry INTEGER NOT NULL,
            campaign TEXT NOT NULL, consumed_at REAL,
            PRIMARY KEY(dataset_id,identity)
        );
        CREATE TABLE IF NOT EXISTS super_marketing_released (
            campaign TEXT NOT NULL, original_entry INTEGER NOT NULL,
            PRIMARY KEY(campaign,original_entry)
        );
        CREATE TRIGGER IF NOT EXISTS super_marketing_reserve_identity AFTER UPDATE OF consumed_by ON super_marketing_entry
        WHEN OLD.consumed_by IS NULL AND NEW.consumed_by IS NOT NULL
        BEGIN INSERT INTO super_marketing_reservation(dataset_id,identity,original_entry,campaign,consumed_at)
            VALUES(NEW.dataset_id,NEW.identity,NEW.id,NEW.consumed_by,NEW.consumed_at); END;",
    )
    .map_err(err)?;
    if migrate {
        db.execute("INSERT OR IGNORE INTO super_marketing_reservation(dataset_id,identity,original_entry,campaign,consumed_at)
            SELECT dataset_id,identity,id,consumed_by,consumed_at FROM super_marketing_entry WHERE consumed_by IS NOT NULL",[]).map_err(err)?;
    }
    if let Some(upgrade) = upgrade {
        upgrade.commit().map_err(err)?;
    }
    Ok(())
}

fn dataset_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Dataset> {
    let total = row.get(4)?;
    let consumed = row.get(5)?;
    Ok(Dataset {
        id: row.get(0)?,
        data_type: DataType::read(row.get(1)?)?,
        strategy: Strategy::read(row.get(2)?)?,
        label: row.get(3)?,
        total,
        consumed,
        available: total - consumed,
    })
}

const DATASETS: &str = "SELECT d.id,d.data_type,d.strategy,d.label,count(e.id),count(e.consumed_by)
    FROM super_marketing_dataset d LEFT JOIN super_marketing_entry e ON e.dataset_id=d.id";

fn dataset(db: &Connection, id: i64) -> Result<Dataset, String> {
    db.query_row(
        &format!("{DATASETS} WHERE d.id=? GROUP BY d.id"),
        [id],
        dataset_row,
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "Target set not found".into())
}

fn list(db: &Connection, data_type: Option<DataType>) -> Result<Vec<Dataset>, String> {
    let mut statement = db
        .prepare(&format!(
            "{DATASETS}
        WHERE (?1 IS NULL OR d.data_type=?1) GROUP BY d.id ORDER BY d.id DESC"
        ))
        .map_err(err)?;
    let rows = statement
        .query_map([data_type.map(DataType::name)], dataset_row)
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        value: row.get(1)?,
        consumed: row.get(2)?,
    })
}

fn page(db: &Connection, id: i64, page: u32, limit: u32) -> Result<DatasetPage, String> {
    let dataset = dataset(db, id)?;
    let limit = i64::from(limit.clamp(1, 100));
    let offset = i64::from(page.saturating_sub(1)) * limit;
    let mut statement = db
        .prepare(
            "SELECT id,value,consumed_by IS NOT NULL FROM super_marketing_entry
        WHERE dataset_id=? ORDER BY id LIMIT ? OFFSET ?",
        )
        .map_err(err)?;
    let entries = statement
        .query_map(params![id, limit, offset], entry_row)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(DatasetPage { dataset, entries })
}

fn ordered_entries(db: &Connection, dataset: &Dataset) -> Result<Vec<Entry>, String> {
    let sql = match dataset.strategy {
        Strategy::SharedPool => "SELECT id,value,consumed_by IS NOT NULL FROM super_marketing_entry WHERE dataset_id=? ORDER BY id",
        Strategy::ConsumeOnce => "SELECT id,value,0 FROM super_marketing_entry WHERE dataset_id=? AND consumed_by IS NULL ORDER BY updated_at,id",
    };
    let mut statement = db.prepare(sql).map_err(err)?;
    let rows = statement.query_map([dataset.id], entry_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn eligible_entries(
    entries: Vec<Entry>,
    data_type: DataType,
    platform: Platform,
) -> (Vec<Entry>, Vec<String>) {
    if data_type == DataType::Usernames {
        return (entries, Vec::new());
    }
    let mut errors = Vec::new();
    let valid = entries
        .into_iter()
        .filter(|entry| {
            if super::post_actions::post_url(&entry.value, platform).is_ok() {
                return true;
            }
            errors.push(format!(
                "The link refers to another platform: {}",
                entry.value
            ));
            false
        })
        .collect();
    (valid, errors)
}

fn reserve_entries(
    tx: &rusqlite::Transaction<'_>,
    dataset: i64,
    entries: &[Entry],
    campaign_id: &str,
) -> Result<(), String> {
    let mut update = tx
        .prepare(
            "UPDATE super_marketing_entry SET
        consumed_by=?1,consumed_at=unixepoch('subsec'),updated_at=unixepoch('subsec')
        WHERE dataset_id=?2 AND id=?3 AND consumed_by IS NULL",
        )
        .map_err(err)?;
    for entry in entries {
        if update
            .execute(params![campaign_id, dataset, entry.id])
            .map_err(err)?
            != 1
        {
            return Err("Target's already assigned to another campaign.".into());
        }
    }
    Ok(())
}

fn label(value: &str) -> Result<&str, String> {
    let value = value.trim();
    if value.contains('\0') || value.chars().count() > 200 {
        return Err("Check the name of the set".into());
    }
    Ok(value)
}

fn import(db: &mut Connection, request: Import) -> Result<Imported, String> {
    let mut summary = ImportSummary::default();
    let mut values = Vec::new();
    for (index, value) in request
        .entries
        .iter()
        .map(String::as_str)
        .chain(request.raw_text.trim_start_matches('\u{feff}').lines())
        .enumerate()
    {
        if index >= MAX_IMPORT {
            summary.truncated += 1;
        } else if value.trim().is_empty() {
            summary.skipped_empty += 1;
            summary.reject(index + 1, "", "empty");
        } else if let Some(target) = request.data_type.normalize(
            value
                .trim()
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value.trim())
                .trim(),
        ) {
            values.push((index + 1, value, target));
        } else {
            summary.invalid += 1;
            let reason = match request.data_type {
                DataType::Usernames => "invalid_profile",
                DataType::PostLinks => "invalid_link",
            };
            summary.reject(index + 1, value, reason);
        }
    }
    if values.is_empty() {
        return Ok(Imported {
            dataset: None,
            summary,
        });
    }
    let label = request.label.as_deref().map(label).transpose()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let id = if let Some(id) = request.dataset_id {
        if dataset(&tx, id)?.data_type != request.data_type {
            return Err("The type of existing set is different".into());
        }
        tx.execute(
            "UPDATE super_marketing_dataset SET strategy=?,label=coalesce(?,label) WHERE id=?",
            params![request.strategy.name(), label, id],
        )
        .map_err(err)?;
        id
    } else {
        tx.execute(
            "INSERT INTO super_marketing_dataset(data_type,strategy,label) VALUES(?,?,?)",
            params![
                request.data_type.name(),
                request.strategy.name(),
                label.unwrap_or_default()
            ],
        )
        .map_err(err)?;
        tx.last_insert_rowid()
    };
    if matches!(request.mode, ImportMode::Replace) {
        summary.removed = tx
            .execute("DELETE FROM super_marketing_entry WHERE dataset_id=?", [id])
            .map_err(err)?;
    }
    {
        let mut statement = tx
            .prepare(
                "INSERT INTO super_marketing_entry(dataset_id,identity,value,consumed_by,consumed_at)
            VALUES(?1,?2,?3,
                (SELECT campaign FROM super_marketing_reservation WHERE dataset_id=?1 AND identity=?2),
                (SELECT consumed_at FROM super_marketing_reservation WHERE dataset_id=?1 AND identity=?2))
            ON CONFLICT(dataset_id,identity) DO NOTHING",
            )
            .map_err(err)?;
        for (line, input, (identity, value)) in values {
            let inserted = statement
                .execute(params![id, identity, value])
                .map_err(err)?;
            summary.inserted += inserted;
            if inserted == 0 {
                summary.duplicates += 1;
                summary.reject(line, input, "duplicate");
            }
        }
    }
    summary.rejections.sort_unstable_by_key(|row| row.line);
    let result = Imported {
        dataset: Some(dataset(&tx, id)?),
        summary,
    };
    tx.commit().map_err(err)?;
    Ok(result)
}

fn change(db: &mut Connection, id: i64, request: DatasetChange) -> Result<Option<Dataset>, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    dataset(&tx, id)?;
    let deleted = matches!(request, DatasetChange::Delete);
    match request {
        DatasetChange::Edit {
            label: name,
            strategy,
        } => {
            tx.execute(
                "UPDATE super_marketing_dataset SET label=?,strategy=? WHERE id=?",
                params![label(&name)?, strategy.name(), id],
            )
            .map_err(err)?;
        }
        DatasetChange::Clear => {
            tx.execute("DELETE FROM super_marketing_entry WHERE dataset_id=?", [id])
                .map_err(err)?;
        }
        DatasetChange::RemoveEntry { entry_id } => {
            if tx
                .execute(
                    "DELETE FROM super_marketing_entry WHERE dataset_id=? AND id=?",
                    params![id, entry_id],
                )
                .map_err(err)?
                != 1
            {
                return Err("Target not found in this set".into());
            }
        }
        DatasetChange::ReleaseEntry { entry_id } => {
            let identity = tx.query_row("UPDATE super_marketing_entry AS e SET consumed_by=NULL,consumed_at=NULL,updated_at=unixepoch('subsec')
                WHERE dataset_id=? AND id=? AND consumed_by IS NOT NULL AND NOT EXISTS(
                    SELECT 1 FROM warmup_tasks w JOIN json_each(json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign.entries')) j
                    WHERE json_extract(CASE WHEN json_valid(w.config) THEN w.config ELSE '{}' END,'$.campaign.campaign_id')=e.consumed_by
                    AND json_extract(j.value,'$.id')=coalesce((SELECT original_entry FROM super_marketing_reservation r
                        WHERE r.dataset_id=e.dataset_id AND r.identity=e.identity),e.id)
                    AND (w.state IN ('pending','running','cancelling','uncertain') OR EXISTS(
                        SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task WHERE s.parent=w.id AND t.state='uncertain')))
                AND NOT EXISTS(SELECT 1 FROM super_marketing_legacy_hold h JOIN warmup_tasks w ON w.id=h.task
                    WHERE h.dataset_id=e.dataset_id AND h.identity=e.identity AND
                        (w.state IN ('pending','running','cancelling','uncertain') OR EXISTS(
                          SELECT 1 FROM super_marketing_step s JOIN warmup_tasks t ON t.id=s.task
                          WHERE s.parent=w.id AND t.state='uncertain')))
                RETURNING identity",params![id,entry_id],|row|row.get::<_,String>(0)).optional().map_err(err)?
                .ok_or("Target not assigned or campaign still active or awaiting verification")?;
            tx.execute("INSERT OR IGNORE INTO super_marketing_released(campaign,original_entry)
                SELECT campaign,original_entry FROM super_marketing_reservation WHERE dataset_id=? AND identity=?",
                params![id,identity]).map_err(err)?;
            tx.execute(
                "DELETE FROM super_marketing_reservation WHERE dataset_id=? AND identity=?",
                params![id, identity],
            )
            .map_err(err)?;
        }
        DatasetChange::Delete => {
            tx.execute("DELETE FROM super_marketing_dataset WHERE id=?", [id])
                .map_err(err)?;
        }
    }
    let result = if deleted {
        None
    } else {
        Some(dataset(&tx, id)?)
    };
    tx.commit().map_err(err)?;
    Ok(result)
}

#[tauri::command]
pub(crate) async fn list_super_marketing_datasets(
    app: AppHandle,
    data_type: Option<DataType>,
) -> Result<Vec<Dataset>, String> {
    library(app, move |lib| {
        initialize_datasets(&lib.db)?;
        list(&lib.db, data_type)
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_super_marketing_dataset(
    app: AppHandle,
    id: i64,
    page_no: Option<u32>,
    limit: Option<u32>,
) -> Result<DatasetPage, String> {
    library(app, move |lib| {
        initialize_datasets(&lib.db)?;
        let tx = lib.db.transaction().map_err(err)?;
        page(&tx, id, page_no.unwrap_or(1), limit.unwrap_or(20))
    })
    .await
}

#[tauri::command]
pub(crate) async fn import_super_marketing_dataset(
    app: AppHandle,
    request: Import,
) -> Result<Imported, String> {
    library(app, move |lib| {
        initialize_datasets(&lib.db)?;
        import(&mut lib.db, request)
    })
    .await
}

#[tauri::command]
pub(crate) async fn change_super_marketing_dataset(
    app: AppHandle,
    id: i64,
    change_request: DatasetChange,
) -> Result<Option<Dataset>, String> {
    library(app, move |lib| {
        initialize_datasets(&lib.db)?;
        if matches!(change_request, DatasetChange::ReleaseEntry { .. }) {
            crate::warmup::queue::initialize(&lib.db)?;
        }
        change(&mut lib.db, id, change_request)
    })
    .await
}

#[tauri::command]
pub(crate) async fn resolve_super_marketing_legacy_review(
    app: AppHandle,
    id: i64,
    keep: bool,
) -> Result<(), String> {
    use tauri::Emitter;
    library(app.clone(), move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        lifecycle::resolve_legacy_review(&mut lib.db, id, keep)
    })
    .await?;
    let _ = app.emit("tasks_changed", ());
    Ok(())
}

async fn preview(app: &AppHandle, launch: Launch) -> Result<Preview, String> {
    let id = launch.dataset_id;
    let (dataset, entries) = library(app.clone(), move |lib| {
        initialize_datasets(&lib.db)?;
        let tx = lib.db.transaction().map_err(err)?;
        let dataset = dataset(&tx, id)?;
        let entries = ordered_entries(&tx, &dataset)?;
        Ok((dataset, entries))
    })
    .await?;
    let settings = launch
        .settings
        .checked(dataset.data_type, launch.options.platform)?;
    if entries.is_empty() {
        return Err("There are no available targets in the set".into());
    }
    let super::Preview {
        plan: mut executor_plan,
        mut issues,
        ..
    } = prepare(app, &launch.serials, launch.options).await?;
    if launch.one_per_device {
        let mut serials = std::collections::HashSet::new();
        executor_plan
            .targets
            .retain(|target| serials.insert(target.serial.clone()));
    }
    let platform = executor_plan.options.platform;
    super::profile_actions::check_copied_target(
        &executor_plan.targets,
        launch.previous_target.as_ref(),
    )?;
    let profile_actions = settings.profile_actions(platform);
    let post_actions = settings.post_actions();
    if profile_actions.is_empty() && post_actions.is_empty() {
        return Err(
            "Select a post action or a positive viewing duration".into(),
        );
    }
    let (entries, errors) = eligible_entries(entries, dataset.data_type, platform);
    issues.errors.extend(errors);
    let assignments = distribute(executor_plan.targets.len(), entries.len(), dataset.strategy);
    let assignment_count = assignments
        .iter()
        .map(|assignment| assignment.end - assignment.start)
        .sum();
    let task_count = if launch.merge_same_username_tasks {
        assignments.len()
    } else {
        assignment_count
    };
    Ok(Preview {
        plan: Plan {
            options: executor_plan.options,
            dataset,
            settings,
            profile_actions,
            post_actions,
            targets: executor_plan.targets,
            entries,
            assignments,
            merge_same_username_tasks: launch.merge_same_username_tasks,
            assignment_count,
            task_count,
        },
        issues,
        token: String::new(),
    })
}

#[tauri::command]
pub(crate) async fn preview_super_marketing(
    app: AppHandle,
    launch: Launch,
) -> Result<Preview, String> {
    let mut preview = preview(&app, launch).await?;
    if preview.plan.task_count > 0 {
        preview.token = super::super::issue_confirmation(&app, NAME, &preview.plan)?;
    }
    Ok(preview)
}

#[tauri::command]
pub(crate) async fn create_super_marketing(
    app: AppHandle,
    launch: Launch,
    token: String,
) -> Result<assignment::Created, String> {
    let Preview {
        plan, mut issues, ..
    } = preview(&app, launch).await?;
    super::super::use_confirmation(&app, NAME, &token, &plan)?;
    let aliases = assignment::device_aliases(&app).await;
    library(app, move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        let due = lib
            .db
            .query_row("SELECT unixepoch()", [], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        issues.ids = plan.enqueue(&mut lib.db, &aliases, "ui", due)?;
        Ok(issues)
    })
    .await
}

pub(crate) async fn create_external(
    app: AppHandle,
    request: ExternalRun,
) -> Result<assignment::Created, String> {
    if request.dataset_id <= 0 || request.serials.is_empty() {
        return Err("We do. dataset_id and serials".into());
    }
    let mut options = request.launch_options;
    if !options.contains_key("platform") {
        let platform = options.remove("selectedPlatform").unwrap_or_else(|| {
            json!(crate::feed::api::supported_platforms()
                .first()
                .copied()
                .unwrap_or("instagram"))
        });
        options.insert("platform".into(), platform);
    }
    let options = serde_json::from_value(serde_json::Value::Object(options)).map_err(err)?;
    let launch = Launch {
        serials: request.serials,
        options,
        dataset_id: request.dataset_id,
        merge_same_username_tasks: request.merge_same_username_tasks,
        settings: request.script_config,
        previous_target: None,
        one_per_device: !request.enable_multi_account,
    };
    let Preview {
        plan, mut issues, ..
    } = preview(&app, launch).await?;
    if plan.task_count == 0 {
        return Err("Campaign objectives not set".into());
    }
    let aliases = assignment::device_aliases(&app).await;
    library(app, move |lib| {
        crate::warmup::queue::initialize(&lib.db)?;
        let due = lib
            .db
            .query_row("SELECT unixepoch()", [], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        issues.ids = plan.enqueue(&mut lib.db, &aliases, "api", due)?;
        Ok(issues)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_and_repeat_order_follow_each_platform() {
        use StepAction::*;
        let settings: Settings = serde_json::from_value(json!({
            "features":{"followUsers":true,"unfollowUsers":true,"sendDM":true,"boostPosts":true,"massComment":true},
            "postSettings":{"repeat_times":2,"enable_like":true,"enable_favorite":true,"view_durations":[0,0]},
            "dmSettings":{"message_contents":"hello"},"commentSettings":{"comment_content":"hi"}
        })).unwrap();
        assert_eq!(
            settings.profile_actions(Platform::Instagram),
            [Follow, Message, Unfollow]
        );
        assert_eq!(
            settings.profile_actions(Platform::Threads),
            [Follow, Unfollow, Message]
        );
        assert_eq!(settings.post_actions(), [Like, Favorite, Comment]);
        let target = serde_json::from_value(json!({"account_id":1,"username":"owner","serial":"A",
            "package":"com.fixture.instagram","android_user":0}))
        .unwrap();
        let mut job = Job {
            campaign_id: "fixture".into(),
            dataset_id: 1,
            data_type: DataType::PostLinks,
            strategy: Some(Strategy::SharedPool),
            target,
            options: serde_json::from_value(json!({"platform":"instagram"})).unwrap(),
            settings,
            entries: vec![
                Entry {
                    id: 1,
                    value: "L1".into(),
                    consumed: false,
                },
                Entry {
                    id: 2,
                    value: "L2".into(),
                    consumed: false,
                },
            ],
            target_job_counts: vec![0, 1],
            tolerant_failures: true,
        };
        assert_eq!(job.link_passes(), [(0, 0), (1, 0), (0, 1), (1, 1)]);
        job.options.platform = Platform::Threads;
        assert_eq!(job.link_passes(), [(0, 0), (0, 1), (1, 0), (1, 1)]);
        job.settings.features.boost_posts = false;
        assert_eq!(job.settings.post_actions(), [Comment]);
        assert_eq!(job.link_passes(), [(0, 0), (1, 0)]);
    }

    #[test]
    fn reserving_once_and_creating_queue_rows_are_one_transaction() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        super::super::warmup::queue::initialize(&db).unwrap();
        let imported = import(
            &mut db,
            Import {
                dataset_id: None,
                data_type: DataType::Usernames,
                strategy: Strategy::ConsumeOnce,
                entries: vec!["alice".into(), "bob".into(), "carol".into()],
                raw_text: String::new(),
                mode: ImportMode::Append,
                label: None,
            },
        )
        .unwrap()
        .dataset
        .unwrap();
        let mut targets = Vec::new();
        for (id, name, serial) in [(7, "owner_a", "A"), (8, "owner_b", "B")] {
            db.execute(
                "INSERT INTO account(id,email,pwd,username,device,packagename,platform)
                VALUES(?,'','',?,?,?,'instagram')",
                params![id, name, serial, "com.fixture.instagram"],
            )
            .unwrap();
            targets.push(
                serde_json::from_value(json!({"account_id":id,"username":name,"serial":serial,
                "package":"com.fixture.instagram","android_user":0}))
                .unwrap(),
            );
        }
        let options = serde_json::from_value(json!({"platform":"instagram"})).unwrap();
        let settings = serde_json::from_value(json!({"features":{"follow_users":true}})).unwrap();
        let entries = ordered_entries(&db, &imported).unwrap();
        let mut plan = Plan {
            options,
            settings,
            profile_actions: vec![StepAction::Follow],
            post_actions: Vec::new(),
            dataset: imported,
            targets,
            entries,
            assignments: distribute(2, 3, Strategy::ConsumeOnce),
            merge_same_username_tasks: true,
            assignment_count: 3,
            task_count: 2,
        };
        plan.merge_same_username_tasks = false;
        plan.task_count = 3;
        assert_eq!(
            plan.jobs("fixture")
                .iter()
                .map(|job| job.target_job_counts.clone())
                .collect::<Vec<_>>(),
            [vec![0], vec![1], vec![2]]
        );
        plan.merge_same_username_tasks = true;
        plan.task_count = 2;
        assert_eq!(
            plan.jobs("fixture")
                .iter()
                .map(|job| job.target_job_counts.clone())
                .collect::<Vec<_>>(),
            [vec![0, 1], vec![2]]
        );
        db.execute_batch(
            "CREATE TRIGGER broken_campaign BEFORE INSERT ON warmup_tasks WHEN NEW.serial='A'
            BEGIN SELECT RAISE(FAIL,'fixture failed insert'); END;",
        )
        .unwrap();
        assert!(plan.enqueue(&mut db, &Default::default(), "ui", 1).is_err());
        assert_eq!(dataset(&db, plan.dataset.id).unwrap().available, 3);
        assert_eq!(
            db.query_row("SELECT count(*) FROM warmup_tasks", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute_batch("DROP TRIGGER broken_campaign").unwrap();
        let ids = plan.enqueue(&mut db, &Default::default(), "ui", 1).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(dataset(&db, plan.dataset.id).unwrap().available, 0);
        assert!(plan.enqueue(&mut db, &Default::default(), "ui", 2).is_err());
        let replaced = import(
            &mut db,
            Import {
                dataset_id: Some(plan.dataset.id),
                data_type: DataType::Usernames,
                strategy: Strategy::ConsumeOnce,
                label: None,
                raw_text: "@Alice\nbob\ncarol".into(),
                entries: Vec::new(),
                mode: ImportMode::Replace,
            },
        )
        .unwrap()
        .dataset
        .unwrap();
        assert_eq!((replaced.total, replaced.available), (3, 0));
        assert!(ordered_entries(&db, &replaced).unwrap().is_empty());
        let alice = page(&db, plan.dataset.id, 1, 1).unwrap().entries[0].id;
        assert_ne!(alice, plan.entries[0].id);
        assert!(change(
            &mut db,
            plan.dataset.id,
            DatasetChange::ReleaseEntry { entry_id: alice }
        )
        .is_err());
        db.execute(
            "UPDATE warmup_tasks SET state='cancelled' WHERE id=?",
            [ids[0]],
        )
        .unwrap();
        assert_eq!(
            change(
                &mut db,
                plan.dataset.id,
                DatasetChange::ReleaseEntry { entry_id: alice }
            )
            .unwrap()
            .unwrap()
            .available,
            1
        );
        let only_released = db.query_row("INSERT INTO warmup_tasks(serial,config,due,state)
            SELECT serial,json_set(config,'$.campaign.entries',json_array(json_extract(config,'$.campaign.entries[0]'))),due,'cancelled'
            FROM warmup_tasks WHERE id=? RETURNING id", [ids[0]], |row| row.get::<_,i64>(0)).unwrap();
        assert_eq!(
            crate::tasks::retry_task_row(&db, only_released, "A").unwrap(),
            0
        );
        assert_eq!(crate::tasks::retry_task_row(&db, ids[0], "A").unwrap(), 1);
        for (index, (id, expected)) in ids
            .into_iter()
            .zip([vec!["alice", "bob"], vec!["carol"]])
            .enumerate()
        {
            let config = db
                .query_row("SELECT config FROM warmup_tasks WHERE id=?", [id], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap();
            let raw: serde_json::Value = serde_json::from_str(&config).unwrap();
            let job: Job = serde_json::from_value(raw["campaign"].clone()).unwrap();
            let released = lifecycle::released(&db, &job.campaign_id).unwrap();
            assert_eq!(
                released,
                std::collections::HashSet::from([plan.entries[0].id])
            );
            assert_eq!(
                job.entries.iter().any(|entry| released.contains(&entry.id)),
                index == 0
            );
            assert_eq!(
                job.entries
                    .iter()
                    .map(|entry| entry.value.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    fn groups(executors: usize, entries: usize, strategy: Strategy) -> Vec<(usize, usize, usize)> {
        distribute(executors, entries, strategy)
            .iter()
            .map(|assignment| (assignment.executor_index, assignment.start, assignment.end))
            .collect()
    }

    #[test]
    fn legacy_queue_can_only_retry_the_recorded_reservation_owner() {
        for (held, edited_strategy, completed, keep, read_back) in [
            (false, false, false, false, false),
            (true, false, false, false, false),
            (false, true, false, false, false),
            (false, false, true, true, false),
            (false, false, true, false, false),
            (false, false, true, true, true),
        ] {
            let mut db = Connection::open_in_memory().unwrap();
            super::super::warmup::queue::initialize(&db).unwrap();
            db.execute_batch("DROP TRIGGER super_marketing_reserve_identity;
                DROP TABLE super_marketing_reservation; DELETE FROM super_marketing_migrations;
                INSERT INTO super_marketing_dataset(id,data_type,strategy,label) VALUES
                    (1,'usernames','consume_once','legacy'),(2,'usernames','shared_pool','shared');
                INSERT INTO super_marketing_entry(id,dataset_id,identity,value,consumed_by,consumed_at)
                    VALUES(2,1,'alice','alice','legacy-b',10);").unwrap();
            for (id, campaign, dataset) in [
                (1, "legacy-a", 1),
                (2, "legacy-b", 1),
                (3, "shared-a", 2),
                (4, "shared-b", 2),
            ] {
                let config = json!({"script":"super_marketing","campaign": {"campaign_id":campaign,"dataset_id":dataset,
                    "entries":[{"id":id,"value":"alice","consumed":false}]}});
                let state = if id == 2 && completed && keep {
                    "running"
                } else {
                    "pending"
                };
                db.execute(
                    "INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES(?,'A',?,1,?)",
                    params![id, config.to_string(), state],
                )
                .unwrap();
            }
            if held {
                db.execute_batch("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES
                    (5,'A','{\"script\":\"super_marketing_message\",\"super_marketing_parent\":1}',1,'uncertain');
                    INSERT INTO super_marketing_step VALUES(1,'{\"target_index\":0}',5,'old');").unwrap();
            }
            if completed {
                db.execute_batch("UPDATE warmup_tasks SET state='completed' WHERE id=1;
                    INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES
                    (5,'A','{\"script\":\"super_marketing_message\",\"super_marketing_parent\":1}',1,'completed');
                    INSERT INTO super_marketing_step VALUES(1,'{\"target_index\":0}',5,'old');").unwrap();
            }
            if read_back {
                db.execute_batch("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES
                    (6,'A','{\"script\":\"super_marketing_message\",\"super_marketing_parent\":2}',1,'uncertain');
                    INSERT INTO super_marketing_step VALUES(2,'{\"target_index\":0}',6,'old');").unwrap();
            }
            if edited_strategy {
                db.execute(
                    "UPDATE super_marketing_dataset SET strategy='consume_once' WHERE id=2",
                    [],
                )
                .unwrap();
            }
            initialize(&db).unwrap();
            lifecycle::recover(&mut db, &[]).unwrap();
            initialize(&db).unwrap();
            if read_back {
                assert_eq!(lifecycle::verification_targets(&db, 2).unwrap(), [0]);
                assert_eq!(crate::tasks::retry_task_row(&db, 2, "A").unwrap(), 1);
                assert!(lifecycle::resolve_legacy_review(&mut db, 2, true).is_err());
                db.execute("UPDATE warmup_tasks SET state='completed' WHERE id=6", [])
                    .unwrap();
                let (state, note) =
                    lifecycle::settle(&db, 2, "failed", "readback fixture").unwrap();
                db.execute(
                    "UPDATE warmup_tasks SET state=?,message=? WHERE id=2",
                    params![state, note],
                )
                .unwrap();
            }
            assert_eq!(
                lifecycle::released(&db, "legacy-a").unwrap().contains(&1),
                !completed
            );
            assert_eq!(
                lifecycle::released(&db, "legacy-b").unwrap().contains(&2),
                held
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM warmup_tasks WHERE state='pending'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                if held || completed { 2 } else { 3 }
            );
            assert_eq!(
                crate::tasks::retry_task_row(&db, 1, "A").unwrap(),
                usize::from(held)
            );
            assert_eq!(
                crate::tasks::retry_task_row(&db, 2, "A").unwrap(),
                usize::from(!(held || completed))
            );
            if held {
                assert_eq!(lifecycle::verification_targets(&db, 1).unwrap(), [0]);
                assert!(change(&mut db, 1, DatasetChange::ReleaseEntry { entry_id: 2 }).is_err());
            }
            if completed {
                assert_eq!(db.query_row("SELECT json_extract(config,'$.campaign_review') FROM warmup_tasks WHERE id=2", [],
                    |row| row.get::<_,String>(0)).unwrap(), "open");
                lifecycle::resolve_legacy_review(&mut db, 2, keep).unwrap();
                assert_eq!(
                    db.query_row("SELECT state FROM warmup_tasks WHERE id=2", [], |row| {
                        row.get::<_, String>(0)
                    })
                    .unwrap(),
                    if keep { "pending" } else { "cancelled" }
                );
                assert_eq!(
                    crate::tasks::retry_task_row(&db, 2, "A").unwrap(),
                    usize::from(keep)
                );
                assert!(lifecycle::resolve_legacy_review(&mut db, 2, keep).is_err());
                db.execute("DELETE FROM super_marketing_migrations WHERE name='legacy_reservation_review_v5'",[]).unwrap();
                initialize(&db).unwrap();
                assert_eq!(
                    db.query_row("SELECT state FROM warmup_tasks WHERE id=2", [], |row| {
                        row.get::<_, String>(0)
                    })
                    .unwrap(),
                    if keep { "pending" } else { "cancelled" }
                );
            }
        }
    }

    #[test]
    fn legacy_reconciliation_repairs_an_earlier_upgrade_and_keeps_lost_armed_reservations() {
        let mut db = Connection::open_in_memory().unwrap();
        super::super::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("DELETE FROM super_marketing_migrations;
            INSERT INTO super_marketing_migrations VALUES('legacy_reservation_ownership');
            INSERT INTO super_marketing_dataset(id,data_type,strategy,label) VALUES
                (1,'usernames','consume_once','armed'),(2,'usernames','consume_once','former shared');
            INSERT INTO super_marketing_entry(id,dataset_id,identity,value) VALUES
                (2,1,'alice','alice'), (3,2,'bob','bob');").unwrap();
        for (id, campaign, dataset, entry, value, state) in [
            (1, "legacy-a", 1, 1, "alice", "uncertain"),
            (2, "old-shared-a", 2, 3, "bob", "cancelled"),
            (3, "old-shared-b", 2, 3, "bob", "cancelled"),
            (4, "operator-cancelled", 2, 3, "bob", "cancelled"),
        ] {
            let config = json!({"script":"super_marketing","campaign": {"campaign_id":campaign,"dataset_id":dataset,
                "entries":[{"id":entry,"value":value,"consumed":false}]}});
            let note = if [2, 3].contains(&id) {
                "The old assignment no longer owns the recruitment reserve"
            } else {
                "cancel"
            };
            db.execute("INSERT INTO warmup_tasks(id,serial,config,due,state,message) VALUES(?,'A',?,1,?,?)",
                params![id,config.to_string(),state,note]).unwrap();
            if id != 1 {
                db.execute(
                    "INSERT INTO super_marketing_released VALUES(?,?)",
                    params![campaign, entry],
                )
                .unwrap();
            }
        }
        db.execute_batch("INSERT INTO warmup_tasks(id,serial,config,due,state) VALUES
            (5,'A','{\"script\":\"super_marketing_message\",\"super_marketing_parent\":1}',1,'uncertain');
            INSERT INTO super_marketing_step VALUES(1,'{\"target_index\":0}',5,'old');").unwrap();
        initialize(&db).unwrap();
        initialize(&db).unwrap();
        assert_eq!(dataset(&db, 1).unwrap().available, 0);
        assert_eq!(db.query_row("SELECT campaign,original_entry FROM super_marketing_reservation WHERE dataset_id=1", [],
            |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?))).unwrap(), ("legacy-a".into(),1));
        assert_eq!(lifecycle::verification_targets(&db, 1).unwrap(), [0]);
        assert!(change(&mut db, 1, DatasetChange::ReleaseEntry { entry_id: 2 }).is_err());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM warmup_tasks WHERE id IN (2,3) AND state='pending'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(crate::tasks::retry_task_row(&db, 4, "A").unwrap(), 0);
    }

    #[test]
    fn distributes_shared_and_once_targets_in_original_order() {
        assert_eq!(groups(2, 3, Strategy::SharedPool), [(0, 0, 3), (1, 0, 3)]);
        assert_eq!(groups(2, 3, Strategy::ConsumeOnce), [(0, 0, 2), (1, 2, 3)]);
        assert_eq!(groups(2, 1, Strategy::ConsumeOnce), [(0, 0, 1)]);
        assert!(groups(2, 0, Strategy::SharedPool).is_empty());
        assert!(groups(0, 3, Strategy::ConsumeOnce).is_empty());
    }

    #[test]
    fn dataset_import_and_selection_preserve_identity_and_strategy_order() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        initialize_datasets(&db).unwrap();
        let imported = import(
            &mut db,
            Import {
                dataset_id: None,
                data_type: DataType::Usernames,
                strategy: Strategy::SharedPool,
                entries: vec!["@Alice".into()],
                raw_text: "\u{feff}alice\r\n\r\nbob\r\ncarol\r\ninvalid title".into(),
                mode: ImportMode::Append,
                label: Some(" Profiles ".into()),
            },
        )
        .unwrap();
        assert_eq!(imported.summary.inserted, 3);
        assert_eq!(imported.summary.duplicates, 1);
        assert_eq!(imported.summary.skipped_empty, 1);
        assert_eq!(imported.summary.invalid, 1);
        assert_eq!(
            imported
                .summary
                .rejections
                .iter()
                .map(|row| (row.line, row.reason))
                .collect::<Vec<_>>(),
            [(2, "duplicate"), (3, "empty"), (6, "invalid_profile")]
        );
        let imported = imported.dataset.unwrap();
        assert_eq!(imported.label, "Profiles");
        let id = imported.id;
        let rejected = import(
            &mut db,
            Import {
                dataset_id: Some(id),
                data_type: DataType::Usernames,
                strategy: Strategy::ConsumeOnce,
                entries: vec!["not a profile".into()],
                raw_text: String::new(),
                mode: ImportMode::Replace,
                label: None,
            },
        )
        .unwrap();
        assert!(rejected.dataset.is_none());
        assert_eq!(rejected.summary.rejections[0].line, 1);
        assert_eq!(dataset(&db, id).unwrap().total, 3);
        db.execute(
            "UPDATE super_marketing_entry SET consumed_by='earlier' WHERE value='bob'",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE super_marketing_entry SET updated_at=0 WHERE value='carol'",
            [],
        )
        .unwrap();
        let shared = dataset(&db, id).unwrap();
        assert_eq!((shared.total, shared.consumed, shared.available), (3, 1, 2));
        assert_eq!(
            ordered_entries(&db, &shared)
                .unwrap()
                .iter()
                .map(|entry| entry.value.as_str())
                .collect::<Vec<_>>(),
            ["alice", "bob", "carol"]
        );
        let once = change(
            &mut db,
            id,
            DatasetChange::Edit {
                label: "Profiles".into(),
                strategy: Strategy::ConsumeOnce,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            ordered_entries(&db, &once)
                .unwrap()
                .iter()
                .map(|entry| entry.value.as_str())
                .collect::<Vec<_>>(),
            ["carol", "alice"]
        );
        assert_eq!(page(&db, id, 2, 1).unwrap().entries[0].value, "bob");
        assert_eq!(list(&db, Some(DataType::Usernames)).unwrap().len(), 1);
        assert!(change(&mut db, id, DatasetChange::Delete)
            .unwrap()
            .is_none());
        assert_eq!(
            db.query_row("SELECT count(*) FROM super_marketing_entry", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
    }
}
