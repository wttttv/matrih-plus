// The Mac calls the owner's IP-rotation endpoint before the pre-task script.
use crate::{adb, materials::library};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tokio::{io::AsyncWriteExt, process::Command, time::sleep};

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Config {
    device_serial: String,
    rotation_url: String,
    method: String,
    headers: Value,
    body: Option<Value>,
    timeout_ms: u64,
    wait_secs: u64,
    cooldown_secs: u64,
    #[serde(default)]
    last_status: Option<String>,
    #[serde(default)]
    last_message: Option<String>,
    #[serde(default)]
    last_rotated_at: Option<i64>,
    #[serde(default)]
    last_username: Option<String>,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS proxy_rotations(device_serial TEXT PRIMARY KEY,config TEXT NOT NULL,
        last_status TEXT,last_message TEXT,last_rotated_at INTEGER,last_username TEXT)").map_err(err)
}
fn load(db: &Connection, serial: &str) -> Result<Option<Config>, String> {
    initialize(db)?;
    let row=db.query_row("SELECT config,last_status,last_message,last_rotated_at,last_username FROM proxy_rotations WHERE device_serial=?",[serial],
        |r|Ok((r.get::<_,String>(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(err)?;
    let Some((raw, status, message, at, user)) = row else {
        return Ok(None);
    };
    let mut config: Config = serde_json::from_str(&raw).map_err(err)?;
    config.last_status = status;
    config.last_message = message;
    config.last_rotated_at = at;
    config.last_username = user;
    Ok(Some(config))
}
async fn physical(app: &AppHandle, serial: String) -> String {
    app.state::<adb::DeviceCache>()
        .0
        .lock()
        .await
        .iter()
        .find(|((s, _), _)| s == &serial)
        .map(|(_, id)| id.clone())
        .unwrap_or(serial)
}
#[tauri::command]
pub(crate) async fn get_rotation(app: AppHandle, serial: String) -> Result<Option<Config>, String> {
    let serial = physical(&app, serial).await;
    library(app, move |lib| load(&lib.db, &serial)).await
}
#[tauri::command]
pub(crate) async fn save_rotation(app: AppHandle, mut config: Config) -> Result<(), String> {
    config.device_serial = physical(&app, config.device_serial).await;
    library(app,move|lib|{
        initialize(&lib.db)?;
        let raw=serde_json::to_string(&config).map_err(err)?;
        lib.db.execute("INSERT INTO proxy_rotations(device_serial,config) VALUES(?,?) ON CONFLICT(device_serial) DO UPDATE SET config=excluded.config",params![config.device_serial,raw]).map_err(err)?;
        Ok(())
    }).await
}
#[tauri::command]
pub(crate) async fn remove_rotation(app: AppHandle, serial: String) -> Result<(), String> {
    let serial = physical(&app, serial).await;
    library(app, move |lib| {
        initialize(&lib.db)?;
        lib.db
            .execute(
                "DELETE FROM proxy_rotations WHERE device_serial=?",
                [serial],
            )
            .map_err(err)?;
        Ok(())
    })
    .await
}
#[tauri::command]
pub(crate) async fn missing_rotations(
    app: AppHandle,
    serials: Vec<String>,
) -> Result<Vec<String>, String> {
    let mut missing = vec![];
    for serial in serials {
        if !get_rotation(app.clone(), serial.clone())
            .await?
            .is_some_and(|c| !c.rotation_url.trim().is_empty())
        {
            missing.push(serial);
        }
    }
    Ok(missing)
}

async fn request(c: &Config) -> Result<(u16, String), String> {
    use crate::warmup::completion::quoted;
    let url = c.rotation_url.trim();
    let method = c.method.trim().to_ascii_uppercase();
    if url.chars().any(char::is_control)
        || !(url.starts_with("http://") || url.starts_with("https://"))
    {
        return Err("Incorrect URL of IP change".into());
    }
    if axum::http::Method::from_bytes(method.as_bytes()).is_err() {
        return Err("The Incorrect HTTP Method".into());
    }
    let mut input = format!("url = \"{}\"\nrequest = \"{}\"\n", quoted(url), method);
    for (key, v) in c.headers.as_object().into_iter().flatten() {
        let Some(value) = v.as_str() else { continue };
        if axum::http::HeaderName::try_from(key).is_err()
            || axum::http::HeaderValue::try_from(value).is_err()
        {
            return Err("Incorrect HTTP header".into());
        }
        input.push_str(&format!(
            "header = \"{}\"\n",
            quoted(&format!("{key}: {value}"))
        ));
    }
    if let Some(body) = c.body.as_ref().filter(|_| method == "POST") {
        if !c
            .headers
            .as_object()
            .is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case("content-type")))
        {
            input.push_str("header = \"Content-Type: application/json\"\n");
        }
        input.push_str(&format!(
            "data-binary = \"{}\"\n",
            quoted(&body.to_string())
        ));
    }
    let mut child = Command::new("/usr/bin/curl")
        .args([
            "-q",
            "--proto",
            "=http,https",
            "--silent",
            "--location",
            "--max-redirs",
            "10",
            "--write-out",
            "\n%{http_code}",
            "--max-time",
            &format!("{:.3}", c.timeout_ms.max(1) as f64 / 1000.),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(err)?;
    let mut stdin = child.stdin.take().ok_or("Unable to open an HTTP request")?;
    stdin.write_all(input.as_bytes()).await.map_err(err)?;
    drop(stdin);
    let out = child.wait_with_output().await.map_err(err)?;
    let reply = String::from_utf8_lossy(&out.stdout);
    let Some((body, code)) = reply.rsplit_once('\n') else {
        return Err(format!(
            "Proxy rotation request failed: curl exit {}",
            out.status
        ));
    };
    let status: u16 = code.parse().map_err(err)?;
    if status == 0 {
        return Err(format!(
            "Proxy rotation request failed: curl exit {}",
            out.status
        ));
    }
    Ok((
        status,
        if out.status.success() {
            body.to_owned()
        } else {
            "<unable to read body>".into()
        },
    ))
}
fn outcome(response: Result<(u16, String), String>) -> (Result<String, String>, String) {
    match response {
        Ok((status, body)) => {
            let mut chars = body.chars();
            let mut message: String = chars.by_ref().take(1024).collect();
            if chars.next().is_some() {
                message.push_str("...");
            }
            let result = if (200..300).contains(&status) {
                Ok(format!("HTTP {status}"))
            } else {
                let code = axum::http::StatusCode::from_u16(status)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|_| status.to_string());
                let suffix = if body.is_empty() {
                    String::new()
                } else {
                    format!(": {message}")
                };
                Err(format!("Proxy rotation failed with status {code}{suffix}"))
            };
            (result, message)
        }
        Err(error) => (Err(error.clone()), error),
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
async fn run(
    app: &AppHandle,
    c: &Config,
    user: Option<&str>,
    trial: bool,
) -> Result<String, String> {
    let user = user
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if !trial {
        if user.is_some() && user == c.last_username {
            return Ok("Same account".into());
        }
        if let Some(at) = c.last_rotated_at {
            let elapsed = now().saturating_sub(at).max(0) as u64;
            sleep(Duration::from_secs(c.cooldown_secs.saturating_sub(elapsed))).await;
        }
    }
    let (result, message) = outcome(request(c).await);
    let serial = c.device_serial.clone();
    let status = if result.is_ok() { "success" } else { "failure" };
    library(app.clone(),move|lib|{
        initialize(&lib.db)?;
        lib.db.execute("UPDATE proxy_rotations SET last_status=?,last_message=?,last_rotated_at=?,last_username=COALESCE(?,last_username) WHERE device_serial=?",
            params![status,message,now(),user,serial]).map_err(err)?;
        Ok(())
    }).await?;
    if result.is_ok() && !trial {
        sleep(Duration::from_secs(c.wait_secs)).await;
    }
    result
}
pub(crate) async fn before(
    app: &AppHandle,
    serial: &str,
    user: Option<&str>,
) -> Result<(), String> {
    if let Some(c) = get_rotation(app.clone(), serial.into())
        .await?
        .filter(|c| !c.rotation_url.trim().is_empty())
    {
        run(app, &c, user, false).await?;
    }
    Ok(())
}
#[tauri::command]
pub(crate) async fn test_rotation(app: AppHandle, config: Config) -> Result<String, String> {
    run(&app, &config, None, true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_error_body_matches_saved_message() {
        let (result, message) = outcome(Ok((500, "я".repeat(2048))));
        assert_eq!(message, format!("{}...", "я".repeat(1024)));
        assert_eq!(
            result.unwrap_err(),
            format!("Proxy rotation failed with status 500 Internal Server Error: {message}")
        );
    }

    #[tokio::test]
    async fn http_request_uses_saved_method_headers_and_json() {
        use axum::{
            http::{HeaderMap, StatusCode},
            routing::{get, post},
            Json, Router,
        };
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let routes = Router::new()
            .route(
                "/rotate",
                post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                    if headers["x-fixture"] == "present" && body["mode"] == "local" {
                        StatusCode::CREATED
                    } else {
                        StatusCode::BAD_REQUEST
                    }
                }),
            )
            .route(
                "/denied",
                get(|| async { (StatusCode::FORBIDDEN, "denied") }),
            );
        let worker = tokio::spawn(async move {
            axum::serve(server, routes).await.unwrap();
        });
        let mut config:Config=serde_json::from_value(serde_json::json!({
            "device_serial":"fixture","method":"POST","rotation_url":format!("http://{addr}/rotate"),
            "headers":{"x-fixture":"present"},"body":{"mode":"local"},"timeout_ms":5000,"cooldown_secs":0,"wait_secs":0
        })).unwrap();
        assert_eq!(outcome(request(&config).await).0.unwrap(), "HTTP 201");
        config.method = "GET".into();
        config.rotation_url = format!("http://{addr}/denied");
        assert_eq!(
            outcome(request(&config).await).0.unwrap_err(),
            "Proxy rotation failed with status 403 Forbidden: denied"
        );
        worker.abort();
    }
}
