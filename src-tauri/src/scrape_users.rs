mod exports;
mod runner;

use crate::{
    adb,
    materials::library,
    task_settings,
    warmup::{self, assignment, Platform},
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::PathBuf};
use tauri::{AppHandle, Manager};

pub(crate) use exports::{initialize, recover};
pub(crate) use runner::execute;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Followers,
    Following,
    Keyword,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
            Self::Keyword => "keyword",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    mode: Mode,
    term: String,
    limit: u32,
}

impl Settings {
    fn new(mode: Mode, term: &str, limit: u32) -> Result<Self, String> {
        if !(1..=10000).contains(&limit) {
            return Err("The limit should be between 1 and 10,000".into());
        }
        let term = match mode {
            Mode::Keyword => {
                if term.trim().is_empty() || term.len() > 1024 || term.contains('\0') {
                    return Err("Specify a non-empty search query up to 1024 bytes".into());
                }
                term.to_owned()
            }
            _ => assignment::normalized_handle(term)
                .ok_or_else(|| format!("Incorrect account name: {}", term.trim()))?,
        };
        Ok(Self { mode, term, limit })
    }

    pub(crate) fn read(config: &Value) -> Result<Self, String> {
        if !config.is_null() && !config.is_object() {
            return Err("The settings object was expected".into());
        }
        let mode = match config.get("mode").or_else(|| config.get("scrape_mode")) {
            None | Some(Value::Null) => Mode::Followers,
            Some(value) => {
                serde_json::from_value(value.clone()).map_err(|_| "Incorrect collection regime")?
            }
        };
        let limit = match &config["max_scrape_count"] {
            Value::Null => 50,
            value => value
                .as_u64()
                .or_else(|| value.as_str()?.trim().parse().ok())
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("The limit must be an integer")?,
        };
        let term = config[if mode == Mode::Keyword {
            "search_keyword"
        } else {
            "target_username"
        }]
        .as_str()
        .unwrap_or("");
        Self::new(mode, term, limit)
    }

    pub(crate) fn config(&self) -> Value {
        json!({
            "mode": self.mode,
            "target_username": if self.mode==Mode::Keyword {""} else {self.term.as_str()},
            "search_keyword": if self.mode==Mode::Keyword {self.term.as_str()} else {""},
            "max_scrape_count": self.limit,
        })
    }

    fn input(mode: Mode, names: &str, keyword: &str, limit: i64) -> Result<Vec<Self>, String> {
        let input = if mode == Mode::Keyword {
            keyword
        } else {
            names
        };
        let result = input
            .lines()
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .map(|term| Self::new(mode, term, limit.clamp(1, 10000) as u32))
            .collect::<Result<Vec<_>, _>>()?;
        if result.is_empty() {
            return Err(if mode == Mode::Keyword {
                "Enter the search query"
            } else {
                "Enter account names"
            }
            .into());
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    serial: String,
    user: Option<String>,
    term: String,
}

#[derive(Serialize)]
pub struct Preview {
    targets: Vec<Assignment>,
    issues: assignment::Created,
}

fn distribute(inputs: &[Settings], devices: &[(String, Option<String>)]) -> Vec<Assignment> {
    let mut targets = Vec::new();
    if devices.is_empty() {
        return targets;
    }
    let mut remaining = inputs.iter();
    let each = inputs.len() / devices.len();
    let extra = inputs.len() % devices.len();
    for (index, (serial, user)) in devices.iter().enumerate() {
        targets.extend(
            remaining
                .by_ref()
                .take(each + usize::from(index < extra))
                .map(|input| Assignment {
                    serial: serial.clone(),
                    user: user.clone(),
                    term: input.term.clone(),
                }),
        );
    }
    targets
}

async fn plan(
    app: &AppHandle,
    serials: Vec<String>,
    platform: Platform,
    inputs: &[Settings],
) -> Result<Preview, String> {
    if !crate::feed::api::supported_platforms().contains(&platform.name()) {
        return Err("Platform unavailable".into());
    }
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    let aliases = assignment::device_aliases(app).await;
    let mapping = task_settings::work_users_snapshot(app)?;
    let mut issues = assignment::Created::default();
    let mut seen = HashSet::new();
    let mut devices = Vec::new();
    for serial in serials {
        let serial = serial.trim();
        let serial = aliases.get(serial).map_or(serial, String::as_str);
        if serial.is_empty() || !seen.insert(serial.to_owned()) {
            continue;
        }
        devices.push((serial.to_owned(), None));
    }
    let mut targets = Vec::new();
    for mut target in distribute(inputs, &devices) {
        let serial = target.serial.as_str();
        if !online
            .iter()
            .any(|id| id == serial || aliases.get(id).is_some_and(|id| id == serial))
        {
            issues.unavailable(serial);
            continue;
        }
        if serial.contains(':') || serial.contains("._adb-") {
            issues.failed(serial, "Hardware identifier not confirmed");
            continue;
        }
        match assignment::scoped_android_user(serial, &online, &aliases, &mapping) {
            Ok(user) => {
                target.user = user;
                targets.push(target);
            }
            Err(error) => issues.failed(serial, &error),
        }
    }
    Ok(Preview { targets, issues })
}

#[tauri::command]
pub async fn preview_scrape_now(
    app: AppHandle,
    serials: Vec<String>,
    target_username: String,
    mode: Mode,
    search_keyword: String,
    max_scrape_count: i64,
    selected_platform: Platform,
) -> Result<Preview, String> {
    let inputs = Settings::input(mode, &target_username, &search_keyword, max_scrape_count)?;
    plan(&app, serials, selected_platform, &inputs).await
}

#[tauri::command]
pub async fn scrape_now(
    app: AppHandle,
    serials: Vec<String>,
    target_username: String,
    mode: Mode,
    search_keyword: String,
    max_scrape_count: i64,
    selected_platform: Platform,
    expected: Option<Vec<Assignment>>,
) -> Result<assignment::Created, String> {
    let inputs = Settings::input(mode, &target_username, &search_keyword, max_scrape_count)?;
    let Preview {
        targets,
        issues: mut created,
    } = plan(&app, serials, selected_platform, &inputs).await?;
    if expected.is_some_and(|saved| saved != targets) {
        return Err("Appointments have changed.".into());
    }
    library(app, move |lib| {
        warmup::queue::initialize(&lib.db)?;
        for target in targets {
            let mut config = Settings {
                mode,
                term: target.term,
                limit: max_scrape_count.clamp(1, 10000) as u32,
            }
            .config();
            config["script"] = json!("scrape_users");
            config["platform"] = json!(selected_platform);
            config["package"] = json!(selected_platform.package());
            config["scrape_device"] = json!(target.serial);
            config["scrape_android_user"] = json!(target.user);
            let snapshot = config.to_string();
            created.insert(&lib.db, &target.serial, &snapshot, 0, |db, id| {
                db.execute(
                    "INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?1,?2)",
                    params![id, snapshot],
                )
                .map(|_| ())
                .map_err(err)
            });
        }
        Ok(created)
    })
    .await
}

pub(crate) fn directory(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(exports::collection_folder(
        &app.path().app_data_dir().map_err(err)?,
    ))
}

#[tauri::command]
pub async fn open_scrape_download(app: AppHandle) -> Result<(), String> {
    let folder = directory(&app)?;
    exports::ensure_directory(&folder)?;
    open(&folder, false).await
}

#[tauri::command]
pub async fn open_scrape_result(app: AppHandle, id: i64) -> Result<(), String> {
    let folder = directory(&app)?;
    let file = library(app, move |lib| exports::publish(&mut lib.db, id, &folder))
        .await?
        .ok_or("There are no names collected for this task yet")?;
    open(&file, true).await
}

async fn open(file: &std::path::Path, reveal: bool) -> Result<(), String> {
    let mut command = tokio::process::Command::new("open");
    if reveal {
        command.arg("-R");
    }
    let status = command.arg(file).status().await.map_err(err)?;
    if status.success() {
        Ok(())
    } else {
        Err("Couldn't open the unloading folder".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_rows_are_trimmed_and_distributed_in_contiguous_blocks() {
        let devices = [("A".into(), Some("10".into())), ("B".into(), None)];
        let rows = Settings::input(
            Mode::Followers,
            " @First\r\n\nSECOND \n@first\nThird\n fourth ",
            "",
            0,
        )
        .unwrap();
        assert_eq!(rows[0].limit, 1);
        let actual = distribute(&rows, &devices);
        let expected = [
            ("A", "first"),
            ("A", "second"),
            ("A", "first"),
            ("B", "third"),
            ("B", "fourth"),
        ];
        assert_eq!(
            actual
                .iter()
                .map(|row| (row.serial.as_str(), row.term.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(actual[2].user.as_deref(), Some("10"));
        assert_eq!(actual[3].user, None);
        let rows = Settings::input(
            Mode::Keyword,
            "",
            " blue moon \r\n \n second phrase ",
            10001,
        )
        .unwrap();
        assert_eq!(rows[0].limit, 10000);
        assert_eq!(rows[0].term, "blue moon");
        assert_eq!(distribute(&rows[..1], &devices)[0].serial, "A");
    }

    #[test]
    fn external_configuration_preserves_one_keyword_and_legacy_mode() {
        let request = json!({"scrape_mode":"keyword","search_keyword":"alpha\nbeta"});
        let settings = Settings::read(&request).unwrap();
        assert_eq!(settings.term, "alpha\nbeta");
        assert_eq!(settings.limit, 50);
        assert_eq!(
            Settings::read(&json!({"target_username":"@EX_A" }))
                .unwrap()
                .term,
            "ex_a"
        );
        assert!(Settings::read(&json!({"mode":"unknown","scrape_mode":"keyword"})).is_err());
        assert!(Settings::read(&json!({"target_username":"alice\nbob"})).is_err());
        assert!(
            Settings::read(&json!({"target_username":"alice","max_scrape_count":1.2})).is_err()
        );
    }
}
