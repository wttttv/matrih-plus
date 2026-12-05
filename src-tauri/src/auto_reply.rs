mod config;
pub(crate) mod desk;
pub(crate) mod profiles;
pub(crate) mod rules;
pub(crate) mod runner;
pub(crate) mod schedule;

use crate::materials::library;
use serde_json::{json, Value};
use tauri::AppHandle;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub(crate) fn ar_default_config() -> Value {
    config::defaults()
}

#[tauri::command]
pub(crate) async fn ar_state(app: AppHandle) -> Result<Value, String> {
    library(app, |lib| {
        profiles::initialize(&lib.db)?;
        let paused = profiles::paused(&lib.db)?;
        let waiting: i64 = lib
            .db
            .query_row(
                "SELECT count(*) FROM auto_reply_conversation WHERE status='human'",
                [],
                |row| row.get(0),
            )
            .map_err(err)?;
        Ok(json!({"paused": paused, "waiting": waiting}))
    })
    .await
}
