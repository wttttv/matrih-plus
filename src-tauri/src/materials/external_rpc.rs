use super::{
    api::Service,
    developer_api::{failure, success},
    library,
};
use crate::{
    device_ops::{self, DeveloperIoError, Target},
    feed::approval,
    warmup::assignment,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

const DEFAULT_TTL: u64 = 120;
const MAX_TTL: u64 = 600;

#[derive(Clone)]
struct Lease {
    target: Target,
    label: String,
    expires: Arc<Mutex<Instant>>,
    end: CancellationToken,
    operations: Arc<tokio::sync::Mutex<()>>,
}
impl Lease {
    fn is_live(&self) -> bool {
        !self.end.is_cancelled()
            && self
                .expires
                .lock()
                .is_ok_and(|deadline| *deadline > Instant::now())
    }

    fn response(&self, id: &str) -> Value {
        let remaining = self.expires.lock().map_or(0, |deadline| {
            deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil() as u64
        });
        json!({"session_id":id,"serial":self.target.physical_serial(),"label":self.label,"kind":"external",
            "expires_in_secs":remaining,"max_ttl_secs":MAX_TTL})
    }
}

#[derive(Default)]
pub(crate) struct Leases {
    active: Mutex<HashMap<String, Lease>>,
    approvals: Mutex<HashMap<String, Instant>>,
    pub(crate) access_updates: tokio::sync::Mutex<()>,
}

impl Leases {
    pub(crate) fn revoke_all(&self) -> Result<(), String> {
        let mut active = self.active.lock().map_err(|error| error.to_string())?;
        for (_, lease) in active.drain() {
            lease.end.cancel();
        }
        Ok(())
    }

    fn live(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, Lease>>, String> {
        let mut active = self.active.lock().map_err(|error| error.to_string())?;
        active.retain(|_, lease| {
            if lease.is_live() {
                true
            } else {
                lease.end.cancel();
                false
            }
        });
        Ok(active)
    }

    fn authorized(&self, headers: &HeaderMap, serial: &str) -> Result<Lease, Response> {
        let serial = serial.trim();
        if serial.is_empty() {
            return Err(bad("serial is required"));
        }
        let mut ids = headers.get_all("x-session-id").iter();
        let id = ids
            .next()
            .and_then(|value| value.to_str().ok())
            .filter(|id| !id.is_empty())
            .ok_or_else(forbidden)?;
        if ids.next().is_some() {
            return Err(forbidden());
        }
        let lease = self
            .live()
            .map_err(|_| transport_error())?
            .get(id)
            .cloned()
            .ok_or_else(forbidden)?;
        if serial != lease.target.physical_serial() && serial != lease.target.transport_serial() {
            return Err(forbidden());
        }
        Ok(lease)
    }
}

#[derive(Deserialize)]
struct OpenRequest {
    serial: String,
    label: Option<String>,
    ttl_secs: Option<u64>,
}
#[derive(Deserialize)]
struct Heartbeat {
    ttl_secs: Option<u64>,
}
fn ttl(raw: Option<u64>) -> Duration {
    Duration::from_secs(raw.unwrap_or(DEFAULT_TTL).clamp(1, MAX_TTL))
}

#[derive(Serialize)]
pub(crate) struct OpenApproval {
    target: Target,
    label: String,
    ttl_secs: u64,
}

impl OpenApproval {
    pub(crate) async fn grant(self, app: AppHandle) -> Result<Value, String> {
        let allowed = crate::feed::access::feed_access_status(app.clone())
            .await?
            .developer_api;
        if !allowed {
            return Err("Local Developer API is disabled".into());
        }
        self.target.validate_transport(&app).await?;
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        tokio::spawn(async move {
            let id = uuid::Uuid::new_v4().to_string();
            let target = self.target;
            let check = app.clone();
            let ready = sender.clone();
            let result=device_ops::with_device(&app,target,move |target|async move {
                let leases = check.state::<Leases>();
                let access_update = leases.access_updates.lock().await;
                target.validate_transport(&check).await?;
                if !crate::feed::access::feed_access_status(check.clone()).await?.developer_api {
                    return Err("Local Developer API is disabled".into());
                }
                let end=CancellationToken::new();
                let lease=Lease{target,label:self.label,expires:Arc::new(Mutex::new(Instant::now()+Duration::from_secs(self.ttl_secs))),
                    end:end.clone(),operations:Arc::default()};
                let data=lease.response(&id);
                leases.live()?.insert(id.clone(),lease);
                drop(access_update);
                if ready.send(Ok(data)).await.is_err(){end.cancel();}
                while !end.is_cancelled() {
                    tokio::select! { biased;
                        _=end.cancelled()=>break,
                        _=tokio::time::sleep(Duration::from_secs(1))=>{
                            if !check.state::<Leases>().live()?.contains_key(&id) {break;}
                            if !crate::feed::access::feed_access_status(check.clone()).await.is_ok_and(|status|status.developer_api) {end.cancel();}
                        }
                    }
                }
                check.state::<Leases>().live()?.remove(&id);
                Ok(())
            }).await;
            if let Err(error) = result {
                let _ = sender.send(Err(error)).await;
            }
        });
        receiver
            .recv()
            .await
            .ok_or("Failed to lease the device")?
    }
}

fn bad(message: impl Into<String>) -> Response {
    failure(StatusCode::BAD_REQUEST, 400, message)
}
fn forbidden() -> Response {
    failure(
        StatusCode::FORBIDDEN,
        403,
        "A valid device session is required",
    )
}
fn missing() -> Response {
    failure(StatusCode::NOT_FOUND, 404, "Session not found")
}
fn transport_error() -> Response {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        500,
        "Device operation failed",
    )
}

async fn devices(State(service): State<Service>) -> Response {
    let aliases = assignment::device_aliases(&service.app).await;
    let online = service
        .app
        .state::<crate::adb::OnlineDevices>()
        .0
        .lock()
        .await
        .clone();
    match library(service.app,move |lib| {
        let mut entries=Vec::new();
        for serial in online {
            let physical=aliases.get(&serial).unwrap_or(&serial);
            let busy:bool=lib.db.query_row("SELECT EXISTS(SELECT 1 FROM profile_leases WHERE serial IN (?1,?2)
                UNION ALL SELECT 1 FROM warmup_tasks t LEFT JOIN profile_task_devices p ON t.id=p.task
                 WHERE t.state IN ('running','cancelling') AND (t.serial IN(?1,?2) OR p.physical=?1))",
                [physical,&serial],|row|row.get(0)).map_err(|error|error.to_string())?;
            entries.push(json!({"serial":serial,"real_serial":physical,"busy":busy}));
        }
        Ok(json!(entries))
    }).await {
        Ok(rows)=>success(rows),Err(_)=>transport_error(),
    }
}

async fn list(State(service): State<Service>, headers: HeaderMap) -> Response {
    match service.app.state::<Leases>().live() {
        Ok(leases) => {
            let mut rows: Vec<_> = leases.iter().collect();
            rows.sort_by_key(|(id, _)| *id);
            let mut ids = headers.get_all("x-session-id").iter();
            let owned = ids
                .next()
                .and_then(|value| value.to_str().ok())
                .filter(|_| ids.next().is_none());
            success(json!(rows
                .into_iter()
                .map(|(id, lease)| {
                    let mut row = lease.response(id);
                    if owned != Some(id.as_str()) {
                        row["session_id"] = Value::Null;
                    }
                    row
                })
                .collect::<Vec<_>>()))
        }
        Err(_) => transport_error(),
    }
}

async fn open(State(service): State<Service>, Json(input): Json<OpenRequest>) -> Response {
    let target = match device_ops::developer_target(&service.app, &input.serial).await {
        Ok(target) => target,
        Err(error) => return bad(error),
    };
    let label = input
        .label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or("custom script")
        .to_owned();
    let request = OpenApproval {
        target,
        label,
        ttl_secs: ttl(input.ttl_secs).as_secs(),
    };
    let pending = match approval::request_external_lease(service.app.clone(), request) {
        Ok(pending) => pending,
        Err(_) => return transport_error(),
    };
    let id = pending["approval_id"].as_str().unwrap_or_default();
    if let Ok(mut approvals) = service.app.state::<Leases>().approvals.lock() {
        let now = Instant::now();
        approvals.retain(|_, until| *until > now);
        approvals.insert(id.to_owned(), now + Duration::from_secs(4500));
    } else {
        return transport_error();
    }
    (
        StatusCode::ACCEPTED,
        Json(json!({"code":0,"message":"awaiting approval","data":pending})),
    )
        .into_response()
}

async fn poll_open(State(service): State<Service>, Path(id): Path<String>) -> Response {
    let tracked = service
        .app
        .state::<Leases>()
        .approvals
        .lock()
        .is_ok_and(|approvals| {
            approvals
                .get(&id)
                .is_some_and(|until| *until > Instant::now())
        });
    if !tracked {
        return missing();
    }
    match approval::status(&service.app, &id).await {
        Ok(data) if data.get("approval_id").is_some() => (
            StatusCode::ACCEPTED,
            Json(json!({"code":0,"message":"awaiting approval","data":data})),
        )
            .into_response(),
        Ok(data) => success(data),
        Err(error) if error.contains("busy") => failure(StatusCode::CONFLICT, 409, error),
        Err(error) => failure(StatusCode::FORBIDDEN, 403, error),
    }
}

async fn release(State(service): State<Service>, Path(id): Path<String>) -> Response {
    match service.app.state::<Leases>().live() {
        Ok(mut leases) => {
            let removed = leases.remove(&id);
            if let Some(lease) = &removed {
                lease.end.cancel();
            }
            success(json!({"released":removed.is_some()}))
        }
        Err(_) => transport_error(),
    }
}

async fn heartbeat(
    State(service): State<Service>,
    Path(id): Path<String>,
    Json(input): Json<Heartbeat>,
) -> Response {
    let lease = match service.app.state::<Leases>().live() {
        Ok(leases) => match leases.get(&id) {
            Some(lease) => lease.clone(),
            None => return missing(),
        },
        Err(_) => return transport_error(),
    };
    if lease.target.validate_transport(&service.app).await.is_err() {
        lease.end.cancel();
        return missing();
    }
    if !developer_enabled(&service).await {
        lease.end.cancel();
        return forbidden();
    }
    {
        let Ok(mut deadline) = lease.expires.lock() else {
            return transport_error();
        };
        let now = Instant::now();
        if lease.end.is_cancelled() || *deadline <= now {
            return missing();
        }
        *deadline = now + ttl(input.ttl_secs);
    }
    success(lease.response(&id))
}

fn authorized(service: &Service, headers: &HeaderMap, serial: &str) -> Result<Lease, Response> {
    service.app.state::<Leases>().authorized(headers, serial)
}

async fn developer_enabled(service: &Service) -> bool {
    crate::feed::access::feed_access_status(service.app.clone())
        .await
        .is_ok_and(|status| status.developer_api)
}

async fn require_developer(service: &Service, lease: &Lease) -> Result<(), Response> {
    if developer_enabled(service).await {
        return Ok(());
    }
    lease.end.cancel();
    Err(forbidden())
}

async fn transport<T, Check>(
    lease: &Lease,
    check_access: impl Fn() -> Check,
    work: impl std::future::Future<Output = Result<T, DeveloperIoError>>,
) -> Result<T, Response>
where
    Check: std::future::Future<Output = Result<(), Response>>,
{
    let _operation = tokio::select! { biased;
        _=lease.end.cancelled()=>return Err(forbidden()),
        operation=lease.operations.lock()=>operation,
    };
    tokio::select! {biased;
        _=lease.end.cancelled()=>Err(forbidden()),
        result=async {
            check_access().await?;
            if !lease.is_live() { return Err(forbidden()); }
            let result = work.await;
            if matches!(result, Err(DeveloperIoError::Transport(_))) {
                lease.end.cancel();
                return Err(transport_error());
            }
            check_access().await?;
            if !lease.is_live() { return Err(forbidden()); }
            result.map_err(|_| transport_error())
        }=>result,
    }
}

#[derive(Deserialize)]
struct Serial {
    serial: Option<String>,
}

async fn screenshot(
    State(service): State<Service>,
    headers: HeaderMap,
    Query(query): Query<Serial>,
) -> Response {
    let lease = match authorized(
        &service,
        &headers,
        query.serial.as_deref().unwrap_or_default(),
    ) {
        Ok(lease) => lease,
        Err(error) => return error,
    };
    match transport(
        &lease,
        || require_developer(&service, &lease),
        lease.target.screenshot(&service.app),
    )
    .await
    {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/png")], bytes).into_response(),
        Err(error) => error,
    }
}

async fn hierarchy(
    State(service): State<Service>,
    headers: HeaderMap,
    Query(query): Query<Serial>,
) -> Response {
    let lease = match authorized(
        &service,
        &headers,
        query.serial.as_deref().unwrap_or_default(),
    ) {
        Ok(lease) => lease,
        Err(error) => return error,
    };
    match transport(
        &lease,
        || require_developer(&service, &lease),
        lease.target.command_bytes(
            &service.app,
            &["exec-out", "uiautomator", "dump", "/dev/tty"],
            Duration::from_secs(15),
        ),
    )
    .await
    {
        Ok(mut bytes) => {
            let Some(end) = bytes.windows(12).position(|part| part == b"</hierarchy>") else {
                return transport_error();
            };
            bytes.truncate(end + 12);
            ([(header::CONTENT_TYPE, "text/xml; charset=utf-8")], bytes).into_response()
        }
        Err(error) => error,
    }
}

#[derive(Deserialize)]
struct RpcRequest {
    serial: String,
    method: String,
    timeout: Option<i32>,
    #[serde(default)]
    params: Vec<Value>,
}
async fn jsonrpc(
    State(service): State<Service>,
    headers: HeaderMap,
    Json(input): Json<RpcRequest>,
) -> Response {
    let lease = match authorized(&service, &headers, &input.serial) {
        Ok(lease) => lease,
        Err(error) => return error,
    };
    let method = input.method.trim();
    if method.is_empty() {
        return bad("method is required");
    }
    let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":input.params});
    let timeout = Duration::from_secs(input.timeout.unwrap_or(5).max(1) as u64);
    match transport(
        &lease,
        || require_developer(&service, &lease),
        lease.target.developer_rpc(&service.app, request, timeout),
    )
    .await
    {
        Ok(data) => success(data),
        Err(error) => error,
    }
}

#[derive(Deserialize)]
struct AdbRequest {
    serial: String,
    args: Vec<String>,
    timeout_ms: Option<u64>,
}
fn require_adb(service: &Service) -> Result<(), Response> {
    let settings = crate::task_settings::load_launch_options(service.app.clone())
        .map_err(|_| transport_error())?;
    if settings.get("rpc_adb_enabled").and_then(Value::as_bool) != Some(true) {
        return Err(failure(
            StatusCode::FORBIDDEN,
            403,
            "ADB access is disabled",
        ));
    }
    Ok(())
}

async fn adb(
    State(service): State<Service>,
    headers: HeaderMap,
    Json(input): Json<AdbRequest>,
) -> Response {
    let lease = match authorized(&service, &headers, &input.serial) {
        Ok(lease) => lease,
        Err(error) => return error,
    };
    if let Err(denial) = require_adb(&service) {
        return denial;
    }
    let Some(command) = input.args.first() else {
        return bad("args are required");
    };
    if !crate::warmup::session_adb_allowed(command) {
        return failure(
            StatusCode::FORBIDDEN,
            403,
            "ADB command is outside the session scope",
        );
    }
    let args = input.args.iter().map(String::as_str).collect::<Vec<_>>();
    let timeout = Duration::from_millis(input.timeout_ms.unwrap_or(12_000).max(1));
    match transport(
        &lease,
        || async {
            require_developer(&service, &lease).await?;
            require_adb(&service)
        },
        lease.target.command_bytes(&service.app, &args, timeout),
    )
    .await
    {
        Ok(bytes) => success(json!(String::from_utf8_lossy(&bytes))),
        Err(error) => error,
    }
}

#[derive(Deserialize)]
struct ScanRequest {
    start_ip: Option<String>,
    end_ip: Option<String>,
    port: Option<u16>,
}
fn range(start: Ipv4Addr, end: Ipv4Addr) -> Result<impl Iterator<Item = Ipv4Addr>, String> {
    let [a, b, c, first] = start.octets();
    let ending = end.octets();
    if ending[..3] != [a, b, c] || ending[3] < first {
        return Err("Use an ordered IPv4 range within one subnet".into());
    }
    Ok((first..=ending[3]).map(move |d| Ipv4Addr::new(a, b, c, d)))
}

fn saved_scan_address(settings: &serde_json::Map<String, Value>, last: &str) -> Option<Ipv4Addr> {
    let octet = |key: &str| {
        settings.get(key).and_then(|value| {
            value
                .as_u64()
                .and_then(|value| u8::try_from(value).ok())
                .or_else(|| value.as_str()?.parse().ok())
        })
    };
    Some(Ipv4Addr::new(
        octet("ip_1")?,
        octet("ip_2")?,
        octet("ip_3")?,
        octet(last)?,
    ))
}

async fn tcp_scan(State(service): State<Service>, Json(input): Json<ScanRequest>) -> Response {
    let Ok(settings) = crate::task_settings::load_launch_options(service.app) else {
        return transport_error();
    };
    let start = match input.start_ip {
        Some(start) => start.trim().parse().ok(),
        None => saved_scan_address(&settings, "ip_4"),
    };
    let end = match input.end_ip {
        Some(end) => end.trim().parse().ok(),
        None => saved_scan_address(&settings, "ip_5").or(start),
    };
    let (Some(start), Some(end)) = (start, end) else {
        return bad("An explicit or saved IPv4 range is required");
    };
    let Ok(addresses) = range(start, end) else {
        return bad("Use an ordered IPv4 range within one subnet");
    };
    let local = |ip: Ipv4Addr| ip.is_private() || ip.is_link_local() || ip.is_loopback();
    if !local(start) || !local(end) {
        return bad("Use a local IPv4 range");
    }
    let port = input
        .port
        .or_else(|| {
            settings
                .get("scan_port")?
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
        })
        .unwrap_or(5555);
    if port == 0 {
        return bad("Port must be positive");
    }
    match scan_addresses(addresses.collect(), port, |ip, port| async move {
        tokio::time::timeout(
            Duration::from_millis(500),
            tokio::net::TcpStream::connect((ip, port)),
        )
        .await
        .is_ok_and(|result| result.is_ok())
    })
    .await
    {
        Ok(data) => success(data),
        Err(_) => transport_error(),
    }
}

async fn scan_addresses<F, Fut>(
    addresses: Vec<Ipv4Addr>,
    port: u16,
    probe: F,
) -> Result<Value, String>
where
    F: Fn(Ipv4Addr, u16) -> Fut,
    Fut: std::future::Future<Output = bool> + Send + 'static,
{
    let mut results = Vec::with_capacity(addresses.len());
    for batch in addresses.chunks(16) {
        let mut work = tokio::task::JoinSet::new();
        for ip in batch.iter().copied() {
            let connection = probe(ip, port);
            work.spawn(async move { (ip, connection.await) });
        }
        while let Some(joined) = work.join_next().await {
            results.push(joined.map_err(|error| error.to_string())?);
        }
    }
    results.sort_by_key(|(ip, _)| *ip);
    let connected = results.iter().filter(|(_, open)| *open).count();
    let details=results.iter().map(|(ip,open)|json!({"ip":ip,"success":open,"message":if *open {"Port open"} else {"Port unavailable"}})).collect::<Vec<_>>();
    Ok(
        json!({"total":details.len(),"success":connected,"failed":details.len()-connected,"details":details}),
    )
}

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/api/v1/device/tcp-scan", post(tcp_scan))
        .route("/api/v1/rpc/devices", get(devices))
        .route("/api/v1/rpc/session", get(list).post(open))
        .route("/api/v1/rpc/session/approval/{id}", get(poll_open))
        .route("/api/v1/rpc/session/{id}", delete(release))
        .route("/api/v1/rpc/session/{id}/heartbeat", post(heartbeat))
        .route("/api/v1/rpc/jsonrpc", post(jsonrpc))
        .route("/api/v1/rpc/hierarchy", get(hierarchy))
        .route("/api/v1/rpc/screenshot", get(screenshot))
        .route("/api/v1/rpc/adb", post(adb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_bounds_never_expand_a_reversed_or_cross_subnet_request() {
        let address = |value: &str| value.parse::<Ipv4Addr>().unwrap();
        let start = address("192.0.2.10");
        let end = address("192.0.2.11");
        assert_eq!(
            range(start, end).unwrap().collect::<Vec<_>>(),
            vec![start, end]
        );
        assert!(range(end, start).is_err());
        assert!(range(start, address("192.0.3.11")).is_err());
        assert_eq!(ttl(None).as_secs(), 120);
        assert_eq!(ttl(Some(0)).as_secs(), 1);
        assert_eq!(ttl(Some(601)).as_secs(), 600);
    }

    #[tokio::test]
    async fn scan_uses_only_the_explicit_address_and_port_and_reports_each_result() {
        let a = Ipv4Addr::new(192, 168, 0, 10);
        let b = Ipv4Addr::new(192, 168, 0, 11);
        let attempted = Mutex::new(Vec::new());
        let result = scan_addresses(vec![a, b], 5557, |ip, port| {
            attempted.lock().unwrap().push((ip, port));
            async move { ip == a }
        })
        .await
        .unwrap();
        assert_eq!(*attempted.lock().unwrap(), vec![(a, 5557), (b, 5557)]);
        assert_eq!(result["total"], 2);
        assert_eq!(result["success"], 1);
        assert_eq!(result["failed"], 1);
        assert_eq!(result["details"][0]["ip"], "192.168.0.10");
    }

    #[tokio::test]
    async fn expired_revoked_and_foreign_session_cannot_return_a_result() {
        use axum::http::HeaderValue;
        let target: Target = serde_json::from_value(
            json!({"serial":"phone-A","transport":"wifi-A","transport_id":19,"user":null}),
        )
        .unwrap();
        let leases = Leases::default();
        let lease = Lease {
            target,
            label: "fixture".into(),
            expires: Arc::new(Mutex::new(Instant::now() + ttl(None))),
            end: CancellationToken::new(),
            operations: Arc::default(),
        };
        leases.live().unwrap().insert("own".into(), lease.clone());
        let mut headers = HeaderMap::new();
        assert!(leases.authorized(&headers, "phone-A").is_err());
        headers.append("x-session-id", HeaderValue::from_static("own"));
        assert!(leases.authorized(&headers, "phone-B").is_err());
        assert!(leases.authorized(&headers, "wifi-A").is_ok());
        headers.append("x-session-id", HeaderValue::from_static("foreign"));
        assert!(leases.authorized(&headers, "wifi-A").is_err());
        headers.insert("x-session-id", HeaderValue::from_static("own"));
        let late = transport(&lease, || async { Ok(()) }, async {
            lease.end.cancel();
            Ok("untrusted late response")
        })
        .await;
        assert!(late.is_err());
        assert!(leases.authorized(&headers, "phone-A").is_err());

        let expired = Lease {
            end: CancellationToken::new(),
            expires: Arc::new(Mutex::new(Instant::now())),
            ..lease
        };
        leases.active.lock().unwrap().insert("own".into(), expired);
        assert!(leases.authorized(&headers, "phone-A").is_err());
    }

    #[tokio::test]
    async fn transport_drift_revokes_the_lease_and_loss_of_access_discards_late_output() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let target: Target = serde_json::from_value(
            json!({"serial":"phone-A","transport":"wifi-A","transport_id":19,"user":null}),
        )
        .unwrap();
        let leases = Leases::default();
        let lease = Lease {
            target,
            label: "fixture".into(),
            expires: Arc::new(Mutex::new(Instant::now() + ttl(None))),
            end: CancellationToken::new(),
            operations: Arc::default(),
        };
        let access = AtomicBool::new(true);
        let denied = transport(
            &lease,
            || async {
                if access.load(Ordering::SeqCst) {
                    Ok(())
                } else {
                    Err(forbidden())
                }
            },
            async {
                access.store(false, Ordering::SeqCst);
                Ok("fixture response")
            },
        )
        .await
        .unwrap_err();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        leases.live().unwrap().insert("test".into(), lease.clone());
        let stale = transport(&lease, || async { Ok(()) }, async {
            Err::<(), _>(DeveloperIoError::Transport(
                "fixture changed transport".into(),
            ))
        })
        .await
        .unwrap_err();
        assert_eq!(stale.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(leases.live().unwrap().is_empty());
    }
}
