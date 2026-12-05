use crate::warmup::Platform;
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const VERSION: u32 = 1;
pub const INTERVALS: [u32; 5] = [10, 15, 20, 30, 60];

pub fn defaults() -> Value {
    json!({
        "version": VERSION,
        "dm": {"enabled": true, "accept_requests": true, "check_filtered_requests": true,
               "max_threads_per_round": 10, "context_messages": 8},
        "comment": {"enabled": true, "source": "notifications", "recent_posts": 3,
                    "baseline_first_run": true, "like_when_replying": true,
                    "skip_emoji_or_link": true, "max_replies_per_round": 15},
        "blocklist": [], "rules": [],
        "ai": {"enabled": false, "knowledge": "", "style": "friendly", "max_dm_chars": 300,
               "max_comment_chars": 120, "language": null, "on_error": "handoff"},
        "fallback": {"enabled": true, "dm": "", "comment": ""},
        "handoff": {"on_ai_unsure": true, "max_auto_rounds": 3, "on_media": true,
                    "soothe_enabled": true, "soothe_text": "", "notify": true},
        "pacing": {"interval_minutes": 20, "work_hours": {"start": "09:00", "end": "23:00"},
                   "weekdays": [1, 2, 3, 4, 5, 6, 7], "busy_policy": "priority",
                   "reply_delay": {"min_secs": 20, "max_secs": 60}},
        "limits": {"daily_replies_per_account": 80, "phrase_uses_per_24h": 20,
                   "pause_after_failed_rounds": 3}
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Dm,
    Comment,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Dm => "dm",
            Self::Comment => "comment",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    Contains,
    Exact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Reply,
    Ai,
    Handoff,
    Ignore,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    pub triggers: Vec<String>,
    pub match_mode: MatchMode,
    pub dm: bool,
    pub comment: bool,
    pub action: Action,
    pub dm_replies: Vec<String>,
    pub comment_replies: Vec<String>,
    pub comment_dm_followup: bool,
    pub soothe_on_handoff: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            triggers: Vec::new(),
            match_mode: MatchMode::Contains,
            dm: true,
            comment: true,
            action: Action::Reply,
            dm_replies: Vec::new(),
            comment_replies: Vec::new(),
            comment_dm_followup: false,
            soothe_on_handoff: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dm {
    pub enabled: bool,
    pub accept_requests: bool,
    pub check_filtered_requests: bool,
    pub max_threads_per_round: usize,
    pub context_messages: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentSource {
    Notifications,
    RecentPosts,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Comment {
    pub enabled: bool,
    pub source: CommentSource,
    pub recent_posts: usize,
    pub baseline_first_run: bool,
    pub like_when_replying: bool,
    pub skip_emoji_or_link: bool,
    pub max_replies_per_round: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiError {
    Handoff,
    Fallback,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ai {
    pub enabled: bool,
    pub knowledge: String,
    pub style: String,
    pub max_dm_chars: usize,
    pub max_comment_chars: usize,
    pub language: Option<String>,
    pub on_error: AiError,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fallback {
    pub enabled: bool,
    pub dm: String,
    pub comment: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Handoff {
    pub on_ai_unsure: bool,
    pub max_auto_rounds: u32,
    pub on_media: bool,
    pub soothe_enabled: bool,
    pub soothe_text: String,
    pub notify: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusyPolicy {
    Priority,
    Queue,
    Skip,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkHours {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Delay {
    pub min_secs: u64,
    pub max_secs: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pacing {
    pub interval_minutes: u32,
    pub work_hours: Option<WorkHours>,
    pub weekdays: Vec<u8>,
    pub busy_policy: BusyPolicy,
    pub reply_delay: Delay,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Limits {
    pub daily_replies_per_account: u32,
    pub phrase_uses_per_24h: u32,
    pub pause_after_failed_rounds: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    pub dm: Dm,
    pub comment: Comment,
    pub rules: Vec<Rule>,
    pub blocklist: Vec<String>,
    pub ai: Ai,
    pub fallback: Fallback,
    pub handoff: Handoff,
    pub pacing: Pacing,
    pub limits: Limits,
}

fn merge(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (base, patch) => *base = patch,
    }
}

impl Config {
    pub fn decode(input: Value) -> Result<Self, String> {
        if !input.is_object() {
            return Err("Incorrect format of autoresponse settings".into());
        }
        let mut value = defaults();
        merge(&mut value, input);
        let config: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if config.version > VERSION {
            return Err("Profile created by a newer version of the application".into());
        }
        Ok(config)
    }

    pub fn channel_enabled(&self, channel: Channel) -> bool {
        match channel {
            Channel::Dm => self.dm.enabled,
            Channel::Comment => self.comment.enabled,
        }
    }

    fn validate(&self) -> Result<(), String> {
        fn range(value: u64, min: u64, max: u64, field: &str) -> Result<(), String> {
            if (min..=max).contains(&value) {
                Ok(())
            } else {
                Err(format!("{field} – from {min} to {max}"))
            }
        }
        if !self.dm.enabled && !self.comment.enabled {
            return Err("Turn on at least one channel".into());
        }
        range(
            self.dm.max_threads_per_round as u64,
            1,
            50,
            "Dialogues per round",
        )?;
        range(
            self.dm.context_messages as u64,
            1,
            30,
            "Number of context messages",
        )?;
        range(
            self.comment.recent_posts as u64,
            1,
            10,
            "Number of recent publications",
        )?;
        range(
            self.comment.max_replies_per_round as u64,
            1,
            50,
            "Comments for the round",
        )?;
        let mut names = HashSet::new();
        let has_lines = |lines: &[String]| lines.iter().any(|s| !s.trim().is_empty());
        for rule in &self.rules {
            let name = rule.name.trim();
            if name.is_empty() || !names.insert(name.to_lowercase()) {
                return Err("Specify different non-empty rule names".into());
            }
            if !rule.enabled {
                continue;
            }
            if (!rule.dm && !rule.comment) || !has_lines(&rule.triggers) {
                return Err(format!("In the rule “{name}” specify the channel and keywords"));
            }
            if rule.action == Action::Reply {
                let dm = has_lines(&rule.dm_replies);
                let comment = has_lines(&rule.comment_replies);
                if (!(rule.dm && dm) && !(rule.comment && comment))
                    || (rule.comment && rule.comment_dm_followup && !dm)
                {
                    return Err(format!("Add the text of the answer to the rule \"{name}\""));
                }
            }
        }
        range(
            self.ai.max_dm_chars as u64,
            20,
            1000,
            "Length of personal response model",
        )?;
        range(
            self.ai.max_comment_chars as u64,
            20,
            500,
            "Length of model comment",
        )?;
        if self.ai.enabled && self.ai.knowledge.trim().is_empty() {
            return Err("Add information to the model's answers".into());
        }
        range(
            self.handoff.max_auto_rounds.into(),
            0,
            20,
            "Automatic Answers in Dialogue",
        )?;
        let pacing = &self.pacing;
        if !INTERVALS.contains(&pacing.interval_minutes)
            || pacing.weekdays.is_empty()
            || pacing.weekdays.iter().any(|d| !(1..=7).contains(d))
        {
            return Err("Check the interval and round days".into());
        }
        if let Some(hours) = &pacing.work_hours {
            let valid = |s: &str| s.len() == 5 && NaiveTime::parse_from_str(s, "%H:%M").is_ok();
            if !valid(&hours.start) || !valid(&hours.end) || hours.start == hours.end {
                return Err("Specify different start and end hours in the format ChCh:MM".into());
            }
        }
        range(
            pacing.reply_delay.max_secs,
            pacing.reply_delay.min_secs,
            600,
            "Delayed response, with",
        )?;
        range(
            self.limits.daily_replies_per_account.into(),
            1,
            1000,
            "Daily response limit",
        )?;
        range(
            self.limits.phrase_uses_per_24h.into(),
            1,
            1000,
            "Repeat phrases per day",
        )?;
        range(
            self.limits.pause_after_failed_rounds.into(),
            1,
            20,
            "Pause after mistakes",
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeMode {
    #[default]
    Groups,
    Devices,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Scope {
    pub mode: ScopeMode,
    pub group_ids: Vec<i64>,
    pub serials: Vec<String>,
    pub all_accounts: bool,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            mode: ScopeMode::Groups,
            group_ids: Vec::new(),
            serials: Vec::new(),
            all_accounts: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: Option<i64>,
    pub name: String,
    pub enabled: bool,
    pub dry_run: bool,
    pub platforms: Vec<Platform>,
    pub scope: Scope,
    pub config: Value,
}

impl Profile {
    pub fn validate(&mut self) -> Result<Config, String> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            return Err("Enter the name of the autoresponse profile".into());
        }
        if self.platforms.is_empty() {
            return Err("Select platforms".into());
        }
        let mut seen = HashSet::new();
        self.platforms
            .retain(|platform| seen.insert(platform.name()));
        for serial in &mut self.scope.serials {
            *serial = serial.trim().to_owned();
        }
        self.scope.serials.retain(|s| !s.is_empty());
        self.scope.serials.sort_unstable();
        self.scope.serials.dedup();
        self.scope.group_ids.retain(|i| *i > 0);
        self.scope.group_ids.sort_unstable();
        self.scope.group_ids.dedup();
        if match self.scope.mode {
            ScopeMode::Groups => self.scope.group_ids.is_empty(),
            ScopeMode::Devices => self.scope.serials.is_empty(),
        } {
            return Err("Select groups or devices for profile".into());
        }
        let config = Config::decode(self.config.clone())?;
        config.validate()?;
        self.config = serde_json::to_value(&config).map_err(|e| e.to_string())?;
        Ok(config)
    }
}
