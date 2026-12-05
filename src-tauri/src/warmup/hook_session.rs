use crate::adb;
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::{net::TcpListener, process::Command};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Clone)]
struct DeviceSession {
    serial: String,
    transport_id: Option<u64>,
    adb_enabled: bool,
    port: u16,
    id: String,
    expires: Arc<Mutex<Instant>>,
    end: CancellationToken,
}
pub(super) struct Lease {
    pub base: String,
    pub id: String,
    end: CancellationToken,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.end.cancel();
    }
}
impl DeviceSession {
    fn valid(&self, headers: &HeaderMap, serial: &str) -> bool {
        !self.end.is_cancelled()
            && serial == self.serial
            && headers.get("x-session-id").and_then(|s| s.to_str().ok()) == Some(self.id.as_str())
            && !headers.contains_key(header::ORIGIN)
            && self.expires.lock().is_ok_and(|e| *e > Instant::now())
    }
}
pub(super) async fn open(
    serial: &str,
    adb_enabled: bool,
    port: u16,
    transport_id: Option<u64>,
) -> Result<Lease, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| e.to_string())?;
    let base = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let id = Uuid::new_v4().to_string();
    let end = CancellationToken::new();
    let session = DeviceSession {
        port,
        serial: serial.to_owned(),
        transport_id,
        adb_enabled,
        id: id.clone(),
        expires: Arc::new(Mutex::new(Instant::now() + Duration::from_secs(120))),
        end: end.clone(),
    };
    let heartbeat = session.expires.clone();
    let router = Router::new()
        .route("/api/v1/rpc/hierarchy", get(hierarchy))
        .route("/api/v1/rpc/screenshot", get(screenshot))
        .route("/api/v1/rpc/jsonrpc", post(jsonrpc))
        .route("/api/v1/rpc/adb", post(session_adb))
        .with_state(session);
    let finish = end.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(finish.cancelled_owned())
            .await;
    });
    let finish = end.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {_=finish.cancelled()=>return,_=tokio::time::sleep(Duration::from_secs(30))=>{if let Ok(mut e)=heartbeat.lock(){*e=Instant::now()+Duration::from_secs(120);}}}
        }
    });
    Ok(Lease { base, id, end })
}

pub(crate) fn session_adb_allowed(command: &str) -> bool {
    matches!(
        command,
        "shell"
            | "exec-out"
            | "exec-in"
            | "push"
            | "pull"
            | "install"
            | "install-multiple"
            | "uninstall"
            | "logcat"
            | "get-state"
            | "get-serialno"
            | "get-devpath"
            | "forward"
            | "reverse"
            | "reboot"
            | "bugreport"
    )
}

#[derive(Deserialize)]
struct AdbRequest {
    serial: String,
    args: Vec<String>,
}
async fn session_adb(
    State(session): State<DeviceSession>,
    headers: HeaderMap,
    Json(req): Json<AdbRequest>,
) -> Response {
    if !session.valid(&headers, &req.serial) || !session.adb_enabled {
        return StatusCode::FORBIDDEN.into_response();
    }
    // This session owns one device transport. Host-management commands and global transport selectors are outside it.
    let Some(command) = req.args.first() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !session_adb_allowed(command) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let args = req.args.iter().map(String::as_str).collect::<Vec<_>>();
    let result = tokio::select! {
        biased;
        _=session.end.cancelled()=>return StatusCode::FORBIDDEN.into_response(),
        result=async {
            match session.transport_id {
                Some(id)=>adb::run_on_transport(id,&args,Duration::from_secs(12)).await,
                None=>adb::run(Some(&req.serial),&args).await,
            }
        }=>result,
    };
    match result {
        Ok(output) => Json(json!({"result":output})).into_response(),
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({"error":error}))).into_response(),
    }
}

#[derive(Deserialize)]
struct Target {
    serial: String,
}
async fn capture(
    session: &DeviceSession,
    headers: &HeaderMap,
    target: Target,
    args: &[&str],
    mime: &str,
) -> Response {
    if !session.valid(headers, &target.serial) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut command = Command::new(adb::executable());
    if let Some(id) = session.transport_id {
        command.arg("-t").arg(id.to_string());
    } else {
        command.arg("-s").arg(&target.serial);
    }
    command.args(args).kill_on_drop(true);
    let result = tokio::select! {
        biased;
        _=session.end.cancelled()=>return StatusCode::FORBIDDEN.into_response(),
        result=tokio::time::timeout(Duration::from_secs(15),command.output())=>result,
    };
    match result {
        Ok(Ok(out)) if out.status.success() => {
            let mut bytes = out.stdout;
            if mime == "application/xml" {
                let Some(end) = bytes.windows(12).position(|s| s == b"</hierarchy>") else {
                    return StatusCode::BAD_GATEWAY.into_response();
                };
                bytes.truncate(end + 12);
            }
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        _ => StatusCode::BAD_GATEWAY.into_response(),
    }
}
async fn hierarchy(
    State(s): State<DeviceSession>,
    h: HeaderMap,
    Query(t): Query<Target>,
) -> Response {
    capture(
        &s,
        &h,
        t,
        &["exec-out", "uiautomator", "dump", "/dev/tty"],
        "application/xml",
    )
    .await
}
async fn screenshot(
    State(s): State<DeviceSession>,
    h: HeaderMap,
    Query(t): Query<Target>,
) -> Response {
    capture(&s, &h, t, &["exec-out", "screencap", "-p"], "image/png").await
}

#[derive(Deserialize)]
struct Request {
    serial: String,
    method: String,
    timeout: Option<i32>,
    #[serde(default)]
    params: Vec<Value>,
}
async fn jsonrpc(
    State(s): State<DeviceSession>,
    headers: HeaderMap,
    Json(input): Json<Request>,
) -> Response {
    if !s.valid(&headers, &input.serial) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if input.method.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":400,"message":"method is required","data":null})),
        )
            .into_response();
    }
    let result = tokio::select! {
        biased;
        _=s.end.cancelled()=>return StatusCode::FORBIDDEN.into_response(),
        result=super::rpc_with_timeout(
            s.port,
            json!({"jsonrpc":"2.0","id":1,"method":input.method,"params":input.params}),
            input.timeout.unwrap_or(5).max(1) as u64,
        )=>result,
    };
    match result {
        Ok(v) => Json(json!({"code":0,"message":"success","data":v})).into_response(),
        Err(message) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"code":500,"message":format!("jsonrpc failed: {message}"),"data":null})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn local_rpc_preserves_false_and_the_original_request_envelope() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let mock = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = mock.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (socket, _) = mock.accept().await.unwrap();
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            socket.read_line(&mut line).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap(),
                json!({"jsonrpc":"2.0","id":1,"method":"pressKey","params":["BACK"]})
            );
            socket
                .get_mut()
                .write_all(b"{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":false}\n")
                .await
                .unwrap();
        });
        let lease = open("fixture", false, port, None).await.unwrap();
        let mut client = tokio::net::TcpStream::connect(lease.base.trim_start_matches("http://"))
            .await
            .unwrap();
        let body = r#"{"serial":"fixture","method":"pressKey","params":["BACK"],"timeout":7}"#;
        let request=format!("POST /api/v1/rpc/jsonrpc HTTP/1.1\r\nHost: localhost\r\nx-session-id: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",lease.id,body.len());
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).await.unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200"));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"code":0,"message":"success","data":false})
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn unbound_requests_are_rejected_before_transport() {
        let lease = open("offline-fixture", false, 0, None).await.unwrap();
        for (path, body) in [
            (
                "/api/v1/rpc/jsonrpc",
                r#"{"serial":"different","method":"pressKey","params":["back"]}"#,
            ),
            (
                "/api/v1/rpc/adb",
                r#"{"serial":"offline-fixture","args":["get-state"]}"#,
            ),
        ] {
            let mut con = tokio::net::TcpStream::connect(lease.base.trim_start_matches("http://"))
                .await
                .unwrap();
            let request=format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nx-session-id: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",lease.id,body.len());
            con.write_all(request.as_bytes()).await.unwrap();
            let mut reply = String::new();
            con.read_to_string(&mut reply).await.unwrap();
            assert!(reply.starts_with("HTTP/1.1 403"));
        }
    }

    #[tokio::test]
    async fn dropping_lease_revokes_an_in_flight_rpc() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

        let mock = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let lease = open("fixture", false, mock.local_addr().unwrap().port(), None)
            .await
            .unwrap();
        let base = lease.base.clone();
        let token = lease.id.clone();
        let request = tokio::spawn(async move {
            let mut stream = tokio::net::TcpStream::connect(base.trim_start_matches("http://"))
                .await
                .unwrap();
            let body = r#"{"serial":"fixture","method":"fixture","timeout":5}"#;
            let headers = format!("POST /api/v1/rpc/jsonrpc HTTP/1.1\r\nHost: localhost\r\nx-session-id: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(body.as_bytes()).await.unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).await.unwrap();
            reply
        });
        let (socket, _) = tokio::time::timeout(Duration::from_secs(2), mock.accept())
            .await
            .unwrap()
            .unwrap();
        let mut target = BufReader::new(socket);
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(2), target.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert!(line.contains("\"method\":\"fixture\""));

        drop(lease);
        let reply = tokio::time::timeout(Duration::from_secs(2), request)
            .await
            .unwrap()
            .unwrap();
        assert!(reply.starts_with("HTTP/1.1 403"));
    }
}
