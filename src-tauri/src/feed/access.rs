use crate::materials::library;
use rusqlite::{params, Connection};
use serde::Serialize;
use tauri::{AppHandle, Manager};

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS feed_access(id INTEGER PRIMARY KEY CHECK(id=1),
        mcp INTEGER NOT NULL DEFAULT 0, agent INTEGER NOT NULL DEFAULT 1);
        INSERT OR IGNORE INTO feed_access(id) VALUES(1);
        CREATE TABLE IF NOT EXISTS developer_api_access(id INTEGER PRIMARY KEY CHECK(id=1),
        enabled INTEGER NOT NULL DEFAULT 1);
        INSERT OR IGNORE INTO developer_api_access(id) VALUES(1)",
    )
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct Status {
    pub mcp: bool,
    pub agent: bool,
    pub developer_api: bool,
}
#[tauri::command]
pub async fn feed_access_status(app: AppHandle) -> Result<Status, String> {
    library(app, |lib| {
        initialize(&lib.db)?;
        lib.db
            .query_row("SELECT mcp,agent,(SELECT enabled FROM developer_api_access WHERE id=1) FROM feed_access WHERE id=1", [], |r| {
                Ok(Status {
                    mcp: r.get(0)?,
                    agent: r.get(1)?,
                    developer_api: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
pub async fn set_feed_access(
    app: AppHandle,
    mcp: bool,
    agent: bool,
    developer_api: Option<bool>,
) -> Result<(), String> {
    let leases = app.state::<crate::materials::external_rpc::Leases>();
    let _access_update = leases.access_updates.lock().await;
    library(app.clone(), move |lib| {
        initialize(&lib.db)?;
        let tx = lib.db.transaction().map_err(|error| error.to_string())?;
        tx.execute(
            "UPDATE feed_access SET mcp=?,agent=? WHERE id=1",
            params![mcp, agent],
        )
        .map_err(|e| e.to_string())?;
        if let Some(enabled) = developer_api {
            tx.execute(
                "UPDATE developer_api_access SET enabled=? WHERE id=1",
                [enabled],
            )
            .map_err(|error| error.to_string())?;
        }
        tx.commit().map_err(|error| error.to_string())
    })
    .await?;
    if developer_api == Some(false) {
        leases.revoke_all()?;
    }
    Ok(())
}
