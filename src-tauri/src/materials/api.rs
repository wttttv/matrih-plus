use super::*;
use axum::{
    extract::{Query, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tauri::Emitter;

#[derive(Deserialize, Default)]
struct Allocation {
    content_type: Option<i64>,
    image_count: Option<i64>,
    materials_tags: Option<String>,
    username: Option<String>,
    group_id: Option<i64>,
    mark_used: Option<bool>,
}
#[derive(Clone,Default)]
pub(crate) struct LatestAllocations(pub(crate) Arc<Mutex<HashMap<String,crate::feed::media::Release>>>);
impl LatestAllocations {
    pub(crate) fn settle(&self,lib:&mut Library,serial:&str,release:bool)->Msg<()>{
        let mut entries=self.0.lock().map_err(err)?;
        if let Some(entry)=entries.remove(serial) {if release {entry.apply(lib)?;}}
        Ok(())
    }
}
#[derive(Clone)]
pub(super) struct Service {
    pub(super) app: AppHandle,
    allocations: LatestAllocations,
}
#[derive(Deserialize)]
struct MaterialAllocationClearRequest {
    serial: String,
    #[serde(default)]
    release: bool,
}
pub(crate) fn release_files(lib: &mut Library, csv: &str) -> Msg<()> {
    for name in csv.split(',') {
        // Each CSV entry resolves to one metadata record, including shared paths.
        if let Err(e)=lib.db.execute("UPDATE material SET used=0 WHERE id=(SELECT id FROM material WHERE name=? ORDER BY id LIMIT 1)",[name]) {
            eprintln!("I have not been able to return the material to {name}: {e}");
        }
    }
    Ok(())
}
fn allocate(lib: &mut Library, request: &Allocation) -> Msg<String> {
    allocate_for(lib,request,None)
}
fn allocate_for(lib:&mut Library,request:&Allocation,owner:Option<(i64,&str)>)->Msg<String>{
    let kind = request.content_type.unwrap_or(0);
    let count = if kind == 1 {
        request.image_count.unwrap_or(1)
    } else {
        1
    };
    if count <= 0 {
        return Err("material is empty".into());
    }
    let group = request.group_id.unwrap_or(0);
    let username = request.username.as_deref().unwrap_or("");
    let tags: Vec<_> = request
        .materials_tags
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let tx = lib
        .db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS publication_material(material INTEGER PRIMARY KEY,task INTEGER NOT NULL)").map_err(err)?;
    crate::feed::delivery::verify_allocation(&tx,owner)?;
    let mut resolved = Vec::new();
    for tag in tags {
        if let Ok(id) = tag.parse::<i32>() {
            resolved.push(i64::from(id));
            continue;
        }
        let id = tx
            .query_row(
                "SELECT id FROM tags WHERE name=? ORDER BY id LIMIT 1",
                [tag],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("material is empty")?;
        resolved.push(id);
    }
    resolved.sort_unstable();
    resolved.dedup();
    let tags_json = serde_json::to_string(&resolved).map_err(err)?;
    let mut selected = Vec::new();
    let mut slot = count;
    while selected.len() < count as usize {
        let found = tx
            .query_row(
                "SELECT id,name FROM material m WHERE used=0 AND NOT EXISTS(SELECT 1 FROM publication_material WHERE material=m.id) AND group_id IN (?1,0) AND content_type=?2
            AND (?3='' OR username=?3 OR username='' OR username IS NULL) AND (?4=0 OR no=?4 OR no=0)
            AND (?5='[]' OR EXISTS (SELECT 1 FROM material_tags mt
              WHERE mt.material_id=m.id AND mt.tag_id IN (SELECT value FROM json_each(?5))))
            ORDER BY (group_id=?1) DESC,username DESC,no DESC LIMIT 1",
                params![group, kind, username, slot, tags_json],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(err)?;
        if let Some((id, name)) = found {
            if let Some((task,_))=owner{
                tx.execute("INSERT INTO publication_material(material,task) VALUES(?,?)",params![id,task]).map_err(err)?;
            }
            if request.mark_used.unwrap_or(true) {
                tx.execute("UPDATE material SET used=1 WHERE id=?", [id])
                    .map_err(err)?;
            }
            selected.push(name);
        } else if slot == 0 {
            break;
        }
        slot = (slot - 1).max(0);
    }
    if selected.is_empty() {
        return Err("material is empty".into());
    }
    tx.commit().map_err(err)?;
    selected.reverse();
    Ok(selected.join(","))
}
pub(crate) fn claim_post(lib: &mut Library, kind: u8, count: usize, group: i64, username: &str, tags: &str, mark: bool) -> Msg<(Vec<PathBuf>, Option<String>, String)> {
    claim_post_for(lib,kind,count,group,username,tags,mark,None)
}
pub(crate) fn claim_post_for(lib: &mut Library,kind:u8,count:usize,group:i64,username:&str,tags:&str,mark:bool,owner:Option<(i64,&str)>)->Msg<(Vec<PathBuf>,Option<String>,String)>{
    let selected = allocate_for(lib, &Allocation {
        content_type: Some(i64::from(kind)), image_count: Some(i64::try_from(count).map_err(err)?),
        group_id: Some(group), username: Some(username.replace('@', "")), materials_tags: Some(tags.to_owned()), mark_used: Some(mark),
    },owner).map_err(|e| if e == "material is empty" { format!("[no_material] {e}") } else { e })?;
    let first = selected.split(',').next().unwrap_or("");
    let title = lib.db.query_row("SELECT title FROM material WHERE name=? ORDER BY id LIMIT 1", [first], |r| r.get::<_,Option<String>>(0)).optional().map_err(err)?.flatten();
    Ok((selected.split(',').map(|name| material_path(&lib.files, name)).collect(), title, selected))
}
fn response<T: Serialize>(result: Msg<T>) -> Json<Value> {
    Json(match result {
        Ok(data) => json!({"code":0,"data":data}),
        Err(e) => json!({"code":1,"data":e}),
    })
}
async fn get_and_use(
    State(service): State<Service>,
    Query(values): Query<HashMap<String, String>>,
) -> Json<Value> {
    let number = |key: &str| {
        values
            .get(key)
            .and_then(|v| v.parse::<i32>().ok())
            .map(i64::from)
    };
    let mark = values.get("mark_used").is_none_or(|v| v.trim() != "false");
    let query = Allocation {
        content_type: number("content_type"),
        image_count: number("image_count"),
        group_id: number("group_id"),
        username: values.get("username").map(|value| value.replace('@', "")),
        materials_tags: values.get("materials_tags").cloned(),
        mark_used: Some(mark),
    };
    let from_local_folder = values
        .get("material_source")
        .is_some_and(|v| v.trim() == "localFolder");
    let serial = values
        .get("serial")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    let result = library(service.app.clone(), move |lib| {
        let mut active = service.allocations.0.lock().map_err(err)?;
        let csv = allocate(lib, &query)?;
        if !serial.is_empty() {
            if from_local_folder {
                // Folder allocations never return SQLite library records on clear.
                active.remove(&serial);
            } else {
                active.insert(serial, crate::feed::media::Release::Library(csv.clone()));
            }
        }
        Ok(csv)
    })
    .await;
    if result.is_ok() && mark {
        let _ = service.app.emit("material-updated", ());
    }
    response(result)
}
async fn release(
    State(service): State<Service>,
    Query(values): Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let Some(csv) = values.get("material").cloned() else {
        return (
            StatusCode::BAD_REQUEST,
            response::<String>(Err("Missing material query parameter".into())),
        );
    };
    let result = library(service.app.clone(), move |lib| release_files(lib, &csv)).await;
    if result.is_ok() {
        let _ = service.app.emit("material-updated", ());
    }
    (
        if result.is_ok() {
            StatusCode::OK
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        },
        response(result.map(|()| "ok")),
    )
}
async fn clear(
    State(service): State<Service>,
    Json(request): Json<MaterialAllocationClearRequest>,
) -> Json<Value> {
    let result = library(service.app.clone(), move |lib| {
        service.allocations.settle(lib,&request.serial,request.release)?;
        Ok("ok")
    })
    .await;
    if result.is_ok() && request.release {
        let _ = service.app.emit("material-updated", ());
    }
    response(result)
}
async fn add_activity(
    State(service):State<Service>,
    Json(event):Json<crate::activity::IncomingAction>,
)->Response{
    match library(service.app,move|lib|Ok(crate::activity::insert_event(&lib.db,event))).await {
        Ok(Ok(id))=>response(Ok(id.to_string())).into_response(),
        Ok(Err(error))=>(StatusCode::BAD_REQUEST,response::<String>(Err(error))).into_response(),
        Err(error)=>(StatusCode::INTERNAL_SERVER_ERROR,error).into_response(),
    }
}
async fn by_name(
    State(service): State<Service>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let Some(name) = query.get("name").cloned() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":1,"data":"Missing name query parameter"})),
        );
    };
    let row=library(service.app,move |lib|{
        lib.db.query_row("SELECT id,name,content_type,title,username,no,group_id,used,md5 FROM material WHERE name=?",[name],|r|{
            Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"content_type":r.get::<_,i64>(2)?,
                "title":r.get::<_,Option<String>>(3)?,"username":r.get::<_,Option<String>>(4)?,"no":r.get::<_,i64>(5)?,
                "group_id":r.get::<_,i64>(6)?,"used":r.get::<_,i64>(7)?,"md5":r.get::<_,String>(8)?}))
        }).optional().map_err(err)?.ok_or_else(||"Not found".to_owned())
    }).await;
    match row {
        Ok(data) => (StatusCode::OK, Json(data)),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"code":1,"data":e})),
        ),
    }
}
async fn feed_mcp(State(service): State<Service>, Json(request): Json<Value>) -> Response {
    match crate::feed::access::feed_access_status(service.app.clone()).await {
        Ok(status) if status.mcp => (),
        _ => return StatusCode::FORBIDDEN.into_response(),
    }
    match crate::feed::mcp::dispatch(service.app, request).await {
        Some(result) => Json(result).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}
pub(super) async fn feed_task(State(service): State<Service>, Json(request): Json<crate::feed::api::Request>) -> Response {
    match crate::feed::api::create(service.app, request, None).await {
        Ok(ids) => Json(json!({"code":0,"message":"success","data":{"task_ids":ids,"created_count":ids.len()}})).into_response(),
        Err(message) => {
            let code=crate::feed::api::http_code(&message);
            let status=if code>=50000{StatusCode::INTERNAL_SERVER_ERROR}else{StatusCode::BAD_REQUEST};
            (status,Json(json!({"code":code,"message":message,"data":null}))).into_response()
        }
    }
}
pub(super) async fn preview_unfollow_all(
    State(service):State<Service>, Json(request):Json<crate::feed::api::Request>,
) -> Response {
    match crate::feed::api::preview_unfollow_all_rest(service.app,request).await {
        Ok(preview)=>Json(json!({"code":0,"message":"success","data":preview})).into_response(),
        Err(message)=>(StatusCode::BAD_REQUEST,Json(json!({"code":40001,"message":message,"data":null}))).into_response(),
    }
}
async fn loopback_client(req: Request, next: Next) -> Result<Response, StatusCode> {
    if !local_headers(req.headers()) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(req).await)
}

fn local_headers(headers:&axum::http::HeaderMap)->bool {
    let mut hosts=headers.get_all(header::HOST).iter();
    let Some(address)=hosts.next().and_then(|value|value.to_str().ok())
        .and_then(|text|text.parse::<axum::http::uri::Authority>().ok()) else {return false};
    hosts.next().is_none() && address.port_u16().is_some_and(|port|port>0)
        && (address.host()=="127.0.0.1"||address.host().eq_ignore_ascii_case("localhost"))
        && !headers.contains_key(header::ORIGIN)
        && headers.get_all("sec-fetch-site").iter().all(|value|value=="none"||value=="same-origin")
}
pub async fn serve(app: AppHandle, listen_fixed_port: bool) -> Msg<()> {
    library(app.clone(), |lib| crate::warmup::queue::initialize(&lib.db)).await?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(err)?;
    let port = listener.local_addr().map_err(err)?.port();
    let root = app.path().app_data_dir().map_err(err)?;
    fs::create_dir_all(&root).map_err(err)?;
    let temp = root.join(format!(".port-{}", uuid::Uuid::new_v4()));
    fs::write(&temp, port.to_string()).map_err(err)?;
    fs::rename(temp, root.join("port.txt")).map_err(err)?;
    let allocations=app.state::<LatestAllocations>().inner().clone();
    let state = Service {app, allocations};
    if listen_fixed_port {
        let public = Router::new().route("/mcp",post(feed_mcp)).merge(super::developer_api::routes(&state))
            .layer(middleware::from_fn(loopback_client)).with_state(state.clone());
        match tokio::net::TcpListener::bind(("127.0.0.1",50809)).await {
            Ok(public_listener) => { tokio::spawn(async move {
                if let Err(error)=axum::serve(public_listener,public).await {eprintln!("Publication service: {error}");}
            }); }
            Err(error) => eprintln!("Port 50809 is occupied or inaccessible: {error}Local port available {port}."),
        }
    }
    let router = Router::new()
        .route("/mcp", post(feed_mcp))
        .merge(super::developer_api::routes(&state))
        .route("/api/activity_log",post(add_activity))
        .route("/api/material/get_and_use", get(get_and_use))
        .route("/api/material/by-name", get(by_name))
        .route("/api/material/release", get(release))
        .route("/api/material/allocation/clear", post(clear))
        .layer(middleware::from_fn(loopback_client))
        .with_state(state);
    axum::serve(listener, router).await.map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn developer_loopback_headers_reject_rebinding_and_browser_origins(){
        use axum::http::{HeaderMap, HeaderValue};
        let mut headers=HeaderMap::new();
        headers.insert(header::HOST,HeaderValue::from_static("localhost:50809"));
        assert!(local_headers(&headers));
        headers.insert(header::ORIGIN,HeaderValue::from_static("http://localhost:50809"));
        assert!(!local_headers(&headers));
        headers.remove(header::ORIGIN);
        headers.append(header::HOST,HeaderValue::from_static("127.0.0.1:50809"));
        assert!(!local_headers(&headers));
        for invalid in ["localhost","localhost:wrong","localhost.example:50809","127.0.0.1:0"] {
            headers.insert(header::HOST,HeaderValue::from_static(invalid));
            assert!(!local_headers(&headers));
        }
        headers.insert(header::HOST,HeaderValue::from_static("127.0.0.1:50809"));
        assert!(local_headers(&headers));
        headers.insert("sec-fetch-site",HeaderValue::from_static("cross-site"));
        assert!(!local_headers(&headers));
    }
    #[test]
    fn threads_settles_latest_assignment_even_when_original_claim_was_unmarked(){
        use crate::feed::media::{Profile,Release};
        let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut lib=Library::open(&root).unwrap();
        lib.db.execute_batch("INSERT INTO material(name,content_type,md5) VALUES('A.jpg',1,'a'),('B.jpg',1,'b')").unwrap();
        let latest=LatestAllocations::default();
        let profile=Profile{content_type:1,mark_material_used:false,..Default::default()};
        let claim=profile.claim(&mut lib,0,"",0,crate::warmup::Platform::Threads).unwrap();
        latest.0.lock().unwrap().insert("S1".into(),claim.release.unwrap());
        let (_,_,a)=claim_post(&mut lib,1,1,0,"","",true).unwrap();
        latest.settle(&mut lib,"S1",true).unwrap();
        let used=|lib:&Library,path:&str|lib.db.query_row("SELECT used FROM material WHERE name=?",[path],|r|r.get::<_,i64>(0)).unwrap();
        assert_eq!(used(&lib,&a),0);
        let (_,_,a)=claim_post(&mut lib,1,1,0,"","",true).unwrap();
        latest.0.lock().unwrap().insert("S1".into(),Release::Library(a.clone()));
        let (_,_,b)=claim_post(&mut lib,1,1,0,"","",true).unwrap();
        latest.0.lock().unwrap().insert("S1".into(),Release::Library(b.clone()));
        latest.settle(&mut lib,"S1",true).unwrap();
        assert_eq!((used(&lib,&a),used(&lib,&b)),(1,0));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn direct_release_handles_shared_names_and_individual_failures() {
        let root = std::env::temp_dir().join(format!("matrih-release-{}", uuid::Uuid::new_v4()));
        let mut lib = Library::open(&root).unwrap();
        for name in ["shared", "shared", "failing", "last"] {
            lib.db
                .execute(
                    "INSERT INTO material(name,content_type,md5,used) VALUES(?,1,'x',1)",
                    [name],
                )
                .unwrap();
        }
        lib.db
            .execute_batch(
                "CREATE TRIGGER fail_one BEFORE UPDATE ON material WHEN OLD.name='failing'
            BEGIN SELECT RAISE(ABORT,'fixture error'); END;",
            )
            .unwrap();
        release_files(&mut lib, "shared,failing,last").unwrap();
        let flags = lib
            .db
            .prepare("SELECT used FROM material ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get::<_, i64>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(flags, [0, 1, 1, 0]);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn allocation_matches_slots_scope_reuse_and_partial_results() {
        let root = std::env::temp_dir().join(format!("matrih-allocation-{}", uuid::Uuid::new_v4()));
        let mut lib = Library::open(&root).unwrap();
        for (name, slot, group) in [
            ("second", 2, 0),
            ("first", 1, 0),
            ("third", 3, 0),
            ("fourth", 4, 1),
        ] {
            lib.db
                .execute(
                    "INSERT INTO material(name,md5,content_type,no,group_id) VALUES(?1,?1,1,?2,?3)",
                    params![name, slot, group],
                )
                .unwrap();
        }
        let mut q = Allocation {
            content_type: Some(1),
            image_count: Some(3),
            group_id: Some(1),
            mark_used: Some(false),
            ..Allocation::default()
        };
        assert_eq!(allocate(&mut lib, &q).unwrap(), "first,second,third");
        q.materials_tags = Some("non-existent".into());
        assert_eq!(allocate(&mut lib, &q).unwrap_err(), "material is empty");
        q.materials_tags = None;
        q.mark_used = Some(true);
        assert_eq!(allocate(&mut lib, &q).unwrap(), "first,second,third");
        q.group_id = Some(0);
        assert_eq!(allocate(&mut lib, &q).unwrap_err(), "material is empty");
        q.group_id = Some(1);
        q.mark_used = Some(false);
        assert_eq!(allocate(&mut lib, &q).unwrap(), "fourth,fourth,fourth");
        q.mark_used = Some(true);
        assert_eq!(allocate(&mut lib, &q).unwrap(), "fourth");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    #[ignore = "requires an original-version allocation trace"]
    fn replay_original_allocation_trace() {
        let source = std::env::var("MATRIH_MATERIAL_TRACE").expect("path to original trace");
        let trace: Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
        let root = std::env::temp_dir().join(format!("matrih-replay-{}", uuid::Uuid::new_v4()));
        let mut lib = Library::open(&root).unwrap();
        for case in trace["cases"].as_array().unwrap() {
            lib.db
                .execute_batch("DELETE FROM material; DELETE FROM tags;")
                .unwrap();
            let label = case["case"].as_str().unwrap();
            for row in case["fixture"].as_array().unwrap() {
                let v: Vec<i64> = row
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_i64().unwrap())
                    .collect();
                lib.db.execute("INSERT INTO material(id,name,md5,group_id,no,used,content_type) VALUES(?1,CAST(?1 AS TEXT),'x',?2,?3,?4,?5)",rusqlite::params_from_iter(v)).unwrap();
            }
            lib.db
                .execute(
                    "INSERT INTO tags(id,name) VALUES(1,'ig317_contract_tag')",
                    [],
                )
                .unwrap();
            for id in [16, 17] {
                lib.db
                    .execute(
                        "INSERT INTO material_tags SELECT id,1 FROM material WHERE id=?",
                        [id],
                    )
                    .unwrap();
            }
            let mut input = case["params"].clone();
            input["mark_used"] = json!(input["mark_used"] == "true");
            let result = allocate(&mut lib, &serde_json::from_value(input).unwrap());
            match result {
                Ok(names) => {
                    let ids: Vec<i64> = names.split(',').map(|s| s.parse().unwrap()).collect();
                    assert_eq!(json!(ids), case["result"], "{label}");
                }
                Err(error) => assert_eq!(json!(error), case["result"], "{label}"),
            }
            let newly_used: Vec<i64> = case["fixture"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r[3] == 0)
                .map(|r| r[0].as_i64().unwrap())
                .filter(|id| {
                    lib.db
                        .query_row("SELECT used FROM material WHERE id=?", [id], |r| {
                            r.get::<_, i64>(0)
                        })
                        .unwrap()
                        != 0
                })
                .collect();
            assert_eq!(json!(newly_used), case["changed"], "{label}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
