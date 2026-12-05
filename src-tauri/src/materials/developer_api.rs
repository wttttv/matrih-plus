use super::{api::Service, library};
use crate::{activity, adb::OnlineDevices, feed, warmup::assignment};
use axum::{
    extract::{Query, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rusqlite::{named_params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tauri::Manager;

pub(super) fn success(data: Value) -> Response {
    Json(json!({"code":0,"message":"success","data":data})).into_response()
}

pub(super) fn failure(status: StatusCode, code: i32, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({"code":code,"message":message.into(),"data":null})),
    )
        .into_response()
}

pub(super) async fn access(service: &Service) -> Result<(), Response> {
    match feed::access::feed_access_status(service.app.clone()).await {
        Ok(status) if status.developer_api => Ok(()),
        Ok(_) => Err(failure(
            StatusCode::FORBIDDEN,
            40301,
            "Local Developer API is disabled",
        )),
        Err(_) => Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            50001,
            "Failed to read local access",
        )),
    }
}

async fn license(State(service): State<Service>) -> Response {
    match feed::access::feed_access_status(service.app).await {
        Ok(status) => success(
            json!({"plan_name":"Local","api_enabled":status.developer_api,"device_limit":null,
            "message":if status.developer_api {"Local Developer API enabled"} else {"Local Developer API disabled"}}),
        ),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            50001,
            "Failed to read local access",
        ),
    }
}

#[derive(Deserialize)]
struct SchemaQuery {
    platform: Option<String>,
    #[serde(default)]
    include_unavailable: bool,
}

fn schema_data(query: SchemaQuery) -> Result<Value, Response> {
    let platforms = feed::api::supported_platforms();
    let requested = query
        .platform
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase);
    if requested
        .as_deref()
        .is_some_and(|platform| !platforms.contains(&platform))
    {
        return Err(failure(
            StatusCode::BAD_REQUEST,
            40001,
            "Unsupported platform",
        ));
    }
    let catalog = feed::mcp::script_schema(&json!({})).map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            50001,
            "Failed to read the script catalog",
        )
    })?;
    let mut scripts = Vec::new();
    for entry in catalog["scripts"].as_array().into_iter().flatten() {
        let Some(name) = entry["name"].as_str() else {
            continue;
        };
        let options = entry["platforms"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|platform| platforms.contains(platform))
            .collect::<Vec<_>>();
        let available = requested
            .as_deref()
            .is_none_or(|platform| options.contains(&platform));
        if !available && !query.include_unavailable {
            continue;
        }
        let Some(platform) = requested
            .as_deref()
            .filter(|platform| options.contains(platform))
            .or_else(|| options.first().copied())
        else {
            continue;
        };
        let mut detail = feed::mcp::script_schema(&json!({"script_name":name,"platform":platform}))
            .map_err(|_| {
                failure(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    50001,
                    "Failed to read a script schema",
                )
            })?;
        detail["available"] = json!(available);
        scripts.push(detail);
    }
    Ok(json!({"build":{"platforms":platforms},"scripts":scripts}))
}

async fn schema(Query(query): Query<SchemaQuery>) -> Response {
    schema_data(query).map_or_else(|response| response, success)
}

#[derive(Deserialize)]
struct AccountQuery {
    platform: Option<String>,
    device: Option<String>,
    tag: Option<String>,
    logined: Option<i32>,
    status: Option<i32>,
    page: Option<i32>,
    page_size: Option<i32>,
}

fn accounts_page(
    db: &Connection,
    query: &AccountQuery,
    online: &HashSet<String>,
    names: &HashMap<String, String>,
    aliases: &HashMap<String, String>,
) -> Result<Value, String> {
    let page = query.page.unwrap_or(1).max(1);
    let size = query.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (i64::from(page) - 1) * i64::from(size);
    let predicate = "FROM account a WHERE (:platform IS NULL OR a.platform=:platform)
        AND (:device IS NULL OR a.device=:device) AND (:logined IS NULL OR a.logined=:logined)
        AND (:status IS NULL OR a.status=:status) AND (:tag IS NULL OR EXISTS(
            SELECT 1 FROM account_tags t WHERE t.account_id=a.id AND t.tag=:tag))";
    let total:i64=db.query_row(&format!("SELECT count(*) {predicate}"),named_params!{
        ":platform":query.platform,":device":query.device,":logined":query.logined,":status":query.status,":tag":query.tag,
    },|r|r.get(0)).map_err(|error|error.to_string())?;
    let mut statement=db.prepare(&format!("SELECT a.id,a.username,a.email,a.platform,a.packagename,a.device,a.logined,a.status,
        (SELECT json_group_array(tag) FROM (SELECT tag FROM account_tags WHERE account_id=a.id ORDER BY tag))
        {predicate} ORDER BY a.id LIMIT :size OFFSET :offset")).map_err(|error|error.to_string())?;
    let rows=statement.query_map(named_params!{":platform":query.platform,":device":query.device,":logined":query.logined,
        ":status":query.status,":tag":query.tag,":size":size,":offset":offset},|r|{
        let device:Option<String>=r.get(5)?;
        let login:i64=r.get(6)?;
        let status:i64=r.get(7)?;
        let tags:String=r.get(8)?;
        let physical=device.as_deref().map(|serial|aliases.get(serial).map_or(serial,String::as_str));
        Ok(json!({"id":r.get::<_,i64>(0)?,"username":r.get::<_,Option<String>>(1)?,"email":r.get::<_,String>(2)?,
            "platform":r.get::<_,String>(3)?,"packagename":r.get::<_,Option<String>>(4)?,"device":device,
            "device_online":physical.is_some_and(|serial|online.contains(serial)),"device_name":physical.and_then(|serial|names.get(serial)),
            "logined":login,"logined_text":if login==1 {"Logged in"} else {"Not logged in"},
            "status":status,"status_text":if status==0 {"Active"} else {"Paused"},
            "tags":serde_json::from_str::<Value>(&tags).unwrap_or_else(|_|json!([]))}))
    }).map_err(|error|error.to_string())?.collect::<Result<Vec<Value>,_>>().map_err(|error|error.to_string())?;
    Ok(json!({"accounts":rows,"total":total,"page":page,"page_size":size}))
}

async fn accounts(State(service): State<Service>, Query(query): Query<AccountQuery>) -> Response {
    let aliases = assignment::device_aliases(&service.app).await;
    let devices = service.app.state::<OnlineDevices>();
    let online = devices
        .0
        .lock()
        .await
        .iter()
        .map(|serial| aliases.get(serial).unwrap_or(serial).clone())
        .collect();
    let names = devices.1.lock().await.clone();
    match library(service.app, move |lib| {
        let snapshot = lib.db.transaction().map_err(|error| error.to_string())?;
        accounts_page(&snapshot, &query, &online, &names, &aliases)
    })
    .await
    {
        Ok(page) => success(page),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            50001,
            "Failed to read accounts",
        ),
    }
}

async fn write_activity(
    State(service): State<Service>,
    Json(event): Json<activity::IncomingAction>,
) -> Response {
    if let Err(error) = event.validate_public() {
        return failure(StatusCode::BAD_REQUEST, 40001, error);
    }
    match library(service.app, move |lib| {
        activity::insert_event(&lib.db, event)
    })
    .await
    {
        Ok(id) => success(json!({"id":id})),
        Err(error) if error == "FOREIGN KEY constraint failed" => {
            failure(StatusCode::BAD_REQUEST, 40001, "Unknown device")
        }
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            50001,
            "Failed to record activity",
        ),
    }
}

async fn protected(State(service): State<Service>, request: Request, next: Next) -> Response {
    if let Err(denial) = access(&service).await {
        if denial.status() == StatusCode::FORBIDDEN
            && request.uri().path().starts_with("/api/v1/rpc/")
        {
            return failure(
                StatusCode::FORBIDDEN,
                403,
                "Local Developer API is disabled",
            );
        }
        return denial;
    }
    next.run(request).await
}

pub(super) fn routes(service: &Service) -> Router<Service> {
    Router::new()
        .route("/api/v1/schema", get(schema))
        .route("/api/v1/accounts", get(accounts))
        .route("/api/v1/activity_log", post(write_activity))
        .merge(super::external_rpc::routes())
        .merge(super::task_api::routes())
        .route_layer(middleware::from_fn_with_state(service.clone(), protected))
        .route("/api/v1/license/check", get(license))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn schema_http_checks_the_original_query_contract() {
        use tokio::io::{AsyncReadExt,AsyncWriteExt};
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address=listener.local_addr().unwrap();
        let server=tokio::spawn(async move {
            axum::serve(listener,Router::new().route("/api/v1/schema",get(schema))).await.unwrap();
        });
        for (parameters,status) in [
            ("?include_unavailable=1",400),
            ("?include_unavailable=false&include_unavailable=true",400),
            ("?platform=unknown",400),
            ("?include_unavailable=false&script_name=unknown",200),
        ] {
            let mut socket=tokio::net::TcpStream::connect(address).await.unwrap();
            socket.write_all(format!("GET /api/v1/schema{parameters} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut wire=String::new();
            socket.read_to_string(&mut wire).await.unwrap();
            assert!(wire.starts_with(&format!("HTTP/1.1 {status} ")),"{wire}");
            if status==200 {
                let (_,body)=wire.split_once("\r\n\r\n").unwrap();
                let data:Value=serde_json::from_str(body).unwrap();
                assert_eq!(data["code"],0);
                assert!(data["data"]["scripts"].as_array().is_some_and(|scripts|!scripts.is_empty()));
            }
        }
        server.abort();
    }

    #[test]
    fn public_activity_does_not_accept_inline_objects_or_an_implicit_platform() {
        let invalid=serde_json::from_value::<activity::IncomingAction>(json!({"serial":"A","action_type":"fixture","action_data":{"x":1}}));
        assert!(invalid.is_err());
        let input:activity::IncomingAction=serde_json::from_value(json!({"serial":"A","action_type":"fixture","action_data":"{\"x\":1}"})).unwrap();
        assert!(input.validate_public().is_err());
        let mut db=Connection::open_in_memory().unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO activity_devices VALUES('A')",[]).unwrap();
        let platform=feed::api::supported_platforms()[0];
        let input:activity::IncomingAction=serde_json::from_value(json!({"serial":"A","action_type":"fixture","platform":platform,"action_data":"{\"x\":1}"})).unwrap();
        input.validate_public().unwrap();
        let id=activity::insert_event(&db,input).unwrap();
        let stored:(String,String)=db.query_row("SELECT action_data,status FROM activity_log WHERE id=?",[id],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
        assert_eq!(stored,("{\"x\":1}".into(),"success".into()));
    }

    #[test]
    fn catalog_reports_unavailable_threads_only_actions_for_instagram() {
        if feed::api::supported_platforms().len() != 2 {
            return;
        }
        for (requested, allow) in [
            (" Instagram ", false),
            ("instagram", true),
            ("threads", false),
        ] {
            let data = schema_data(SchemaQuery {
                platform: Some(requested.into()),
                include_unavailable: allow,
            })
            .unwrap();
            assert_eq!(data["build"]["platforms"], json!(["instagram", "threads"]));
            let scripts = data["scripts"].as_array().unwrap();
            let message = scripts.iter().find(|script| script["name"] == "message");
            assert!(scripts
                .iter()
                .any(|script| script["name"] == "follow_back" && script["available"] == true));
            if requested == "threads" {
                assert_eq!(message.unwrap()["available"], true);
            } else if allow {
                assert_eq!(message.unwrap()["available"], false);
            } else {
                assert!(message.is_none());
            }
        }
        assert!(schema_data(SchemaQuery {
            platform: Some("other".into()),
            include_unavailable: false
        })
        .is_err());
    }

    #[test]
    fn accounts_filter_counts_rows_before_pagination_and_excludes_credentials() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        db.execute_batch("INSERT INTO account(id,email,pwd,username,platform,packagename,device,logined,status) VALUES
          (1,'one@example.invalid','PRIVATE_FIXTURE','one','instagram','fixture.package','legacy',1,0),
          (2,'two@example.invalid','PRIVATE_FIXTURE','two','instagram','fixture.package','legacy',1,0),
          (3,'three@example.invalid','PRIVATE_FIXTURE','three','threads','fixture.package','other',0,1);
          INSERT INTO account_tags VALUES (1,'fixture'),(2,'fixture');").unwrap();
        let query=serde_json::from_value(json!({"page":2,"page_size":1,"tag":"fixture","device":"legacy","platform":"instagram","logined":1,"status":0})).unwrap();
        let aliases = HashMap::from([("legacy".into(), "phone-A".into())]);
        let names = HashMap::from([("phone-A".into(), "Fixture".into())]);
        let response = accounts_page(
            &db,
            &query,
            &HashSet::from(["phone-A".into()]),
            &names,
            &aliases,
        )
        .unwrap();
        assert_eq!(response["total"], 2);
        assert_eq!(response["page"], 2);
        assert_eq!(response["accounts"][0]["username"], "two");
        assert_eq!(response["accounts"][0]["device_online"], true);
        assert_eq!(response["accounts"][0]["tags"], json!(["fixture"]));
        assert_eq!(response["accounts"][0].as_object().unwrap().len(), 13);
        assert!(!response.to_string().contains("PRIVATE_FIXTURE"));
    }
}
