use super::api::Service;
use crate::tasks::{self, external};
use crate::device_ops::switch_account::super_marketing as campaign;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

fn envelope(result: Result<Value, String>) -> Response {
    match result {
        Ok(data) => Json(json!({"code":0,"message":"success","data":data})).into_response(),
        Err(message) => {
            let (status, code) = match message.as_str() {
                "Task not found" => (StatusCode::NOT_FOUND, 40401),
                "Only failed tasks can be retried" => (StatusCode::BAD_REQUEST, 40003),
                crate::warmup::queue::TASK_NOT_RUNNING => (StatusCode::BAD_REQUEST, 40004),
                "task_ids cannot be empty" => (StatusCode::BAD_REQUEST, 40005),
                _ => (StatusCode::INTERNAL_SERVER_ERROR, 50001),
            };
            (
                status,
                Json(json!({"code":code,"message":message,"data":null})),
            )
                .into_response()
        }
    }
}

async fn list(State(s): State<Service>, Query(q): Query<external::Filters>) -> Response {
    envelope(external::list(s.app, q, None).await)
}
async fn stats(State(s): State<Service>) -> Response {
    envelope(external::stats(s.app).await)
}
async fn one(State(s): State<Service>, Path(id): Path<i64>) -> Response {
    envelope(external::one(s.app, id).await)
}
async fn remove(State(s): State<Service>, Path(id): Path<i64>) -> Response {
    envelope(external::act(s.app, id, "delete").await)
}
async fn retry(State(s): State<Service>, Path(id): Path<i64>) -> Response {
    envelope(external::act(s.app, id, "retry").await)
}
async fn stop(State(s): State<Service>, Path(id): Path<i64>) -> Response {
    envelope(external::act(s.app, id, "stop").await)
}
async fn retry_all(State(s): State<Service>) -> Response {
    envelope(
        tasks::retry_all_tasks(s.app)
            .await
            .map(|n| json!({"retried_count":n})),
    )
}

fn campaign_response<T: serde::Serialize>(result: Result<T, String>) -> Response {
    match result {
        Ok(data) => Json(json!({"code":0,"message":"success","data":data})).into_response(),
        Err(message) => {
            let status = if message == "Target set not found" {StatusCode::NOT_FOUND} else {StatusCode::BAD_REQUEST};
            (status,Json(json!({"code":if status==StatusCode::NOT_FOUND {40401} else {40001},"message":message,"data":null}))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct DatasetList { data_type: Option<campaign::DataType> }

#[derive(Deserialize)]
struct DatasetPage { page: Option<u32>, page_size: Option<u32> }

async fn campaign_enabled(s: &Service) -> bool {
    crate::feed::access::feed_access_status(s.app.clone()).await.is_ok_and(|status| status.agent)
}

async fn campaign_list(State(s): State<Service>, Query(query): Query<DatasetList>) -> Response {
    if !campaign_enabled(&s).await {return StatusCode::FORBIDDEN.into_response();}
    campaign_response(campaign::list_super_marketing_datasets(s.app,query.data_type).await)
}

async fn campaign_get(State(s): State<Service>, Path(id): Path<i64>, Query(query): Query<DatasetPage>) -> Response {
    if !campaign_enabled(&s).await {return StatusCode::FORBIDDEN.into_response();}
    campaign_response(campaign::get_super_marketing_dataset(s.app,id,query.page,query.page_size).await)
}

async fn campaign_import(State(s): State<Service>, Json(request): Json<campaign::Import>) -> Response {
    if !campaign_enabled(&s).await {return StatusCode::FORBIDDEN.into_response();}
    match campaign::import_super_marketing_dataset(s.app,request).await {
        Ok(report) if report.dataset.is_none() => (StatusCode::BAD_REQUEST, Json(json!({
            "code":40001,"message":"There are no correct import targets","data":report
        }))).into_response(),
        result => campaign_response(result),
    }
}

async fn campaign_delete(State(s): State<Service>, Path(id): Path<i64>) -> Response {
    if !campaign_enabled(&s).await {return StatusCode::FORBIDDEN.into_response();}
    campaign_response(campaign::change_super_marketing_dataset(s.app,id,campaign::DatasetChange::Delete).await.map(|_|json!({"id":id})))
}

async fn campaign_run(State(s): State<Service>, Json(request): Json<campaign::ExternalRun>) -> Response {
    if !campaign_enabled(&s).await {return StatusCode::FORBIDDEN.into_response();}
    campaign_response(campaign::create_external(s.app,request).await.map(|result|
        json!({"task_ids":result.ids,"created_count":result.ids.len(),"errors":result.errors})))
}
#[derive(Deserialize)]
struct Batch {
    task_ids: Vec<i32>,
}
async fn batch(State(s): State<Service>, Json(b): Json<Batch>) -> Response {
    if b.task_ids.is_empty() {
        return envelope(Err("task_ids cannot be empty".into()));
    }
    let mut ids = Vec::new();
    for id in b.task_ids {
        match external::act(s.app.clone(), i64::from(id), "delete").await {
            Ok(_) => ids.push(id),
            Err(e) if e == "Task not found" => (),
            Err(_) => continue,
        }
    }
    envelope(Ok(json!({"deleted_ids":ids,"deleted_count":ids.len()})))
}
async fn activity_list(
    State(s): State<Service>,
    Query(q): Query<crate::activity::ExternalFilter>,
) -> Response {
    envelope(crate::activity::external(s.app, q, false).await)
}
#[derive(Deserialize)]
struct CountFilters {
    platform: Option<String>,
    serial: Option<String>,
    action_type: Option<String>,
}
async fn activity_count(State(s): State<Service>, Query(q): Query<CountFilters>) -> Response {
    let filters = crate::activity::ExternalFilter {
        platform: q.platform,
        serial: q.serial,
        action_type: q.action_type,
        ..Default::default()
    };
    envelope(crate::activity::external(s.app, filters, true).await)
}
async fn activity_delete(State(s): State<Service>, Path(id): Path<i32>) -> Response {
    envelope(
        crate::activity::delete_activity_log(s.app, i64::from(id))
            .await
            .map(|_| json!({"deleted":true,"id":id})),
    )
}
async fn activity_clear(State(s): State<Service>) -> Response {
    envelope(
        crate::activity::delete_all_activity_log(s.app)
            .await
            .map(|_| json!({"deleted":true,"message":"All activity logs deleted"})),
    )
}

pub(super) fn routes() -> Router<Service> {
    Router::new()
        .route("/api/v1/activity_log", get(activity_list))
        .route("/api/v1/activity_log/count", get(activity_count))
        .route("/api/v1/activity_log/all", delete(activity_clear))
        .route("/api/v1/activity_log/{id}", delete(activity_delete))
        .route("/api/v1/task", get(list).post(super::api::feed_task))
        .route("/api/v1/task/unfollow-all/preview",post(super::api::preview_unfollow_all))
        .route("/api/v1/task/stats", get(stats))
        .route("/api/v1/task/retry-all", post(retry_all))
        .route("/api/v1/task/batch", delete(batch))
        .route("/api/v1/task/{id}", get(one).delete(remove))
        .route("/api/v1/task/{id}/retry", post(retry))
        .route("/api/v1/task/{id}/stop", post(stop))
        .route("/api/v1/super-marketing/dataset", post(campaign_import))
        .route("/api/v1/super-marketing/datasets", get(campaign_list))
        .route("/api/v1/super-marketing/dataset/{id}", get(campaign_get).delete(campaign_delete))
        .route("/api/v1/super-marketing/run", post(campaign_run))
}
