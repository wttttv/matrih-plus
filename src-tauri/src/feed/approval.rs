use super::api::{self, Request};
use crate::warmup::assignment::Target;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::watch;

const LIFETIME: Duration = Duration::from_secs(900);
const RETENTION: Duration = Duration::from_secs(3600);
const DECLINED:&str="The user declined this in the app, so nothing was done. Do not submit it again unless they ask you to.";
const EXPIRED:&str="Nobody answered this request in time, so it expired and nothing was done. If the user still wants it, submit it again; for tasks, start from a new plan.";
struct Plan {
    request: Request,
    targets: Vec<Target>,
    expires: Instant,
}
impl Plan {
    fn messages(&self) -> Option<Vec<crate::threads_messages::MessageAssignment>> {
        (self.request.script_name=="message").then(||crate::threads_messages::external_assignments(&self.request.script_config,&self.targets).ok()).flatten()
    }
}
enum Decision {
    Waiting(Plan),
    TaskAction { id:i64, action:String, expires:Instant },
    Registration { request:super::script_registration::Registration, expires:Instant },
    ExternalLease { request:crate::materials::external_rpc::OpenApproval, expires:Instant },
    Running,
    Finished(Instant, Result<Value, String>),
}
#[derive(Default)]
struct Records {
    plans: HashMap<String, Plan>,
    approvals: HashMap<String, Decision>,
}
impl Records {
    fn prune(&mut self, now: Instant) {
        self.plans.retain(|_, p| p.expires > now);
        self.approvals.retain(|_, decision| {
            let deadline = match decision {
                Decision::Waiting(plan) => Some(plan.expires),
                Decision::TaskAction { expires, .. }
                | Decision::Registration { expires, .. }
                | Decision::ExternalLease { expires, .. } => Some(*expires),
                Decision::Running | Decision::Finished(_, _) => None,
            };
            if let Some(deadline) = deadline.filter(|deadline| *deadline <= now) {
                *decision = Decision::Finished(deadline, Err(EXPIRED.into()));
            }
            !matches!(decision,Decision::Finished(time,_) if now.duration_since(*time)>=RETENTION)
        });
    }
}
pub struct Approvals {
    records: Mutex<Records>,
    changed: watch::Sender<()>,
}
impl Default for Approvals {
    fn default() -> Self {
        Self {
            records: Mutex::default(),
            changed: watch::channel(()).0,
        }
    }
}
impl Approvals {
    fn records(&self) -> Result<std::sync::MutexGuard<'_, Records>, String> {
        let mut records = self.records.lock().map_err(|e| e.to_string())?;
        records.prune(Instant::now());
        Ok(records)
    }
}

pub async fn plan(app: AppHandle, mut request: Request) -> Result<Value, String> {
    if let Some(time)=request.start_time.as_deref().filter(|t|!t.is_empty()) {
        request.start_time=Some(if time.contains(' ') {
            chrono::NaiveDateTime::parse_from_str(time,"%Y-%m-%d %H:%M")
                .map_err(|_|"Expected YYYY-MM-DD HH:MM")?.format("%Y-%m-%d %H:%M").to_string()
        }else{
            chrono::NaiveTime::parse_from_str(time,"%H:%M")
                .map_err(|_|"Expected HH:MM")?.format("%H:%M").to_string()
        });
    }
    let (request,targets) = api::preview(app.clone(), request).await?;
    let id = format!("plan_{}", uuid::Uuid::new_v4());
    let devices: HashSet<_> = targets.iter().map(|t| &t.serial).collect();
    let accounts: HashSet<_> = targets.iter().filter_map(|t| t.username.as_ref()).collect();
    let mut result = json!({"plan_id":id,"platform":request.target_platform()?.name(),"script_name":request.script_name,"start_time":request.start_time,
        "device_count":devices.len(),"account_count":accounts.len(),"target_count":0,
        "task_count":targets.len(),"expires_in_secs":LIFETIME.as_secs()});
    if let Some(plan)=request.login_plan.as_ref() {
        result["assignments"]=json!(targets);
        result["android_users"]=json!(plan.android_users());
        result["target_count"]=json!(targets.len());
    }
    if let Some(plan)=request.follow_plan.as_ref() {
        result["assignments"]=json!(targets);
        result["android_users"]=json!(plan.android_users());
        result["target_count"]=json!(targets.len());
    }
    if let Some(plan)=request.unfollow_all_plan.as_ref() {
        result["target_count"]=json!(plan.task_count());
        result["task_count"]=json!(plan.task_count());
        result["assignments"]=plan.details();
    }
    if let Some(plan)=request.post_action_plan.as_ref() {
        result["target_count"]=json!(plan.link_count());
        result["task_count"]=json!(plan.task_count());
        result["assignments"]=plan.details();
    }
    if let Some(plan)=request.profile_action_plan.as_ref() {
        let assignments=plan.details();
        result["target_count"]=json!(request.script_config["target_users"].as_array().map_or(0,Vec::len));
        result["task_count"]=json!(plan.task_count());
        result["assignments"]=assignments;
    }
    if request.script_name=="message" {
        let assignments=crate::threads_messages::external_assignments(&request.script_config,&targets)?;
        result["target_count"]=json!(assignments.len());
        result["task_count"]=json!(assignments.len());
        result["assignments"]=json!(assignments);
    }
    if let Some(config)=request.script_config.as_object() {
        let schema=request.schema()?;
        let mut ignored=config.keys().filter(|key| !api::service_field(key) && schema["config_schema"]["properties"].get(key.as_str()).is_none()).collect::<Vec<_>>();
        ignored.sort();
        if !ignored.is_empty(){result["ignored_fields"]=json!(ignored);}
    }
    result["next_step"] =
        json!("Call create_tasks with this plan_id and confirm the request in Matrih+.");
    if !super::access::feed_access_status(app.clone()).await?.agent {
        result["warning"] = if request.script_name=="message" {json!("Auto-start of external tasks is turned off.")}
            else {json!("Auto-start of publication tasks is turned off.")};
    }
    app.state::<Approvals>().records()?.plans.insert(
        id,
        Plan {
            request,
            targets,
            expires: Instant::now() + LIFETIME,
        },
    );
    Ok(result)
}
fn waiting(id: &str) -> Value {
    json!({"approval_id":id,"status":"awaiting_approval","message":"Waiting for the user to approve or decline this in the app. Nothing has been done yet. Tell the user it is waiting for them there, then call get_approval with this approval_id to find out how it ended."})
}
fn running(id: &str) -> Value {
    json!({"approval_id":id,"status":"running","message":"The user approved this and it is still running. Call get_approval with this approval_id for the result."})
}
pub fn create(app: AppHandle, id: String) -> Result<Value, String> {
    let state = app.state::<Approvals>();
    let approval_id = format!("approval_{}", uuid::Uuid::new_v4());
    let mut records = state.records()?;
    let mut plan = records
        .plans
        .remove(&id)
        .ok_or("No plan, expired or already used")?;
    plan.expires = Instant::now() + LIFETIME;
    records
        .approvals
        .insert(approval_id.clone(), Decision::Waiting(plan));
    drop(records);
    app.emit("feed-approval-changed", ())
        .map_err(|e| e.to_string())?;
    Ok(waiting(&approval_id))
}
pub fn request_task_action(app:AppHandle,id:i64,action:&str)->Result<Value,String>{
    let approval_id=format!("approval_{}",uuid::Uuid::new_v4());
    app.state::<Approvals>().records()?.approvals.insert(approval_id.clone(),Decision::TaskAction{id,action:action.to_owned(),expires:Instant::now()+LIFETIME});
    app.emit("feed-approval-changed",()).map_err(|e|e.to_string())?;
    Ok(waiting(&approval_id))
}
pub(super) fn request_registration(app: AppHandle, request: Value) -> Result<Value,String> {
    let request=serde_json::from_value::<super::script_registration::Registration>(request)
        .map_err(|error|error.to_string())?.checked()?;
    let id=format!("approval_{}",uuid::Uuid::new_v4());
    app.state::<Approvals>().records()?.approvals.insert(id.clone(),Decision::Registration{request,expires:Instant::now()+LIFETIME});
    let _=app.emit("feed-approval-changed",());
    Ok(waiting(&id))
}
pub(crate) fn request_external_lease(app: AppHandle, request: crate::materials::external_rpc::OpenApproval) -> Result<Value,String> {
    let id=format!("approval_{}",uuid::Uuid::new_v4());
    app.state::<Approvals>().records()?.approvals.insert(id.clone(),Decision::ExternalLease{request,expires:Instant::now()+LIFETIME});
    let _=app.emit("feed-approval-changed",());
    Ok(waiting(&id))
}
pub async fn status(app: &AppHandle, id: &str) -> Result<Value, String> {
    let state = app.state::<Approvals>();
    let mut changes = state.changed.subscribe();
    let end = Instant::now() + Duration::from_secs(50);
    loop {
        let (current, until) = match state.records()?.approvals.get(id) {
            Some(Decision::Waiting(plan)) => (waiting(id), end.min(plan.expires)),
            Some(Decision::TaskAction{expires,..}) => (waiting(id),end.min(*expires)),
            Some(Decision::Registration{expires,..}|Decision::ExternalLease{expires,..}) => (waiting(id),end.min(*expires)),
            Some(Decision::Running) => (running(id), end),
            Some(Decision::Finished(_, result)) => return result.clone(),
            None => return Err("No confirmation request".into()),
        };
        if Instant::now() >= end {
            return Ok(current);
        }
        let _ = tokio::time::timeout_at(until.into(), changes.changed()).await;
    }
}
#[derive(Serialize)]
pub struct Summary {
    task_action: Option<String>,
    script_name: Option<String>,
    task_id: Option<i64>,
    platform: crate::warmup::Platform,
    id: String,
    targets: Vec<Target>,
    config: Value,
    message_assignments: Option<Vec<crate::threads_messages::MessageAssignment>>,
    profile_action_assignments: Option<Value>,
    post_action_assignments: Option<Value>,
    message_android_users: Option<HashMap<String,Option<String>>>,
    login_android_users: Option<HashMap<String,u32>>,
    start_time: Option<String>,
}
#[tauri::command]
pub fn pending_feed_approvals(app: AppHandle) -> Result<Vec<Summary>, String> {
    let state = app.state::<Approvals>();
    let records = state.records()?;
    let mut items: Vec<_> = records
        .approvals
        .iter()
        .filter_map(|(id, entry)| {
            if let Decision::TaskAction{id:task_id,action,expires}=entry {
                return Some((*expires,Summary{task_action:Some(action.clone()),task_id:Some(*task_id),platform:crate::warmup::Platform::Instagram,script_name:None,id:id.clone(),targets:Vec::new(),config:Value::Null,message_assignments:None,profile_action_assignments:None,post_action_assignments:None,message_android_users:None,login_android_users:None,start_time:None}));
            }
            if let Decision::Registration{request,expires}=entry {
                return Some((*expires,Summary{task_action:None,task_id:None,platform:crate::warmup::Platform::Instagram,
                    script_name:Some("register_custom_script".into()),id:id.clone(),targets:Vec::new(),config:json!(request),
                    message_assignments:None,profile_action_assignments:None,post_action_assignments:None,
                    message_android_users:None,login_android_users:None,start_time:None}));
            }
            if let Decision::ExternalLease{request,expires}=entry {
                return Some((*expires,Summary{task_action:None,task_id:None,platform:crate::warmup::Platform::Instagram,
                    script_name:Some("external_rpc_session".into()),id:id.clone(),targets:Vec::new(),config:json!(request),
                    message_assignments:None,profile_action_assignments:None,post_action_assignments:None,
                    message_android_users:None,login_android_users:None,start_time:None}));
            }
            let Decision::Waiting(plan) = entry else {
                return None;
            };
            Some((
                plan.expires,
                Summary {
                    task_action:None,task_id:None,
                    platform: plan.request.target_platform().ok()?,
                    script_name:Some(plan.request.script_name.clone()),
                    id: id.clone(),
                    targets: plan.targets.clone(),
                    config: plan.request.script_config.clone(),
                    message_assignments: plan.messages(),
                    profile_action_assignments: plan.request.profile_action_plan.as_ref().map(|actions|actions.details())
                        .or_else(||plan.request.unfollow_all_plan.as_ref().map(|actions|actions.details())),
                    post_action_assignments: plan.request.post_action_plan.as_ref().map(|actions|actions.details()),
                    login_android_users: plan.request.login_plan.as_ref().map(|login|login.android_users())
                        .or_else(||plan.request.follow_plan.as_ref().map(|follow|follow.android_users())),
                    message_android_users: (plan.request.script_name=="message").then(||plan.targets.iter().filter_map(|target|
                        Some((target.serial.clone(),plan.request.message_user(&target.serial).ok()?))).collect()),
                    start_time: plan.request.start_time.clone(),
                },
            ))
        })
        .collect();
    items.sort_by_key(|(deadline, _)| *deadline);
    Ok(items.into_iter().map(|(_, summary)| summary).collect())
}
#[tauri::command]
pub async fn decide_feed_approval(app: AppHandle, id: String, accept: bool) -> Result<(), String> {
    let state = app.state::<Approvals>();
    let plan = {
        let mut records = state.records()?;
        let decision = records.approvals.get_mut(&id).ok_or("No request")?;
        if !matches!(decision, Decision::Waiting(_)|Decision::TaskAction{..}|Decision::Registration{..}|Decision::ExternalLease{..}) {
            return Err("The request has been processed".into());
        }
        std::mem::replace(decision, Decision::Running)
    };
    state.changed.send_replace(());
    let mcp_allowed = if accept && !matches!(&plan,Decision::ExternalLease{..}) {
        super::access::feed_access_status(app.clone()).await.is_ok_and(|status|status.mcp)
    } else { true };
    let result = match plan {
        _ if !accept=>Err(DECLINED.into()),
        _ if !mcp_allowed=>Err("MCP is disabled".into()),
        Decision::TaskAction{id,action,..}=>crate::tasks::external::mcp_act(app.clone(),id,&action).await,
        Decision::Registration{request,..}=>request.save(app.clone()).await,
        Decision::ExternalLease{request,..}=>request.grant(app.clone()).await,
        Decision::Waiting(plan)=>{
        let planned = plan.request.post_action_plan.as_ref().map(|actions|actions.task_count())
            .or_else(||plan.request.unfollow_all_plan.as_ref().map(|actions|actions.task_count()))
            .or_else(||plan.request.profile_action_plan.as_ref().map(|actions|actions.task_count()))
            .or_else(||plan.messages().map(|assignments|assignments.len())).unwrap_or(plan.targets.len());
        let script_name=plan.request.script_name.clone();
        api::create(app.clone(), plan.request, Some(plan.targets))
            .await
            .map(|ids| {
                let mut output =
                    json!({"script_name":script_name,"task_ids":ids,"created_count":ids.len()});
                if ids.len() < planned {
                    output["planned_count"] = json!(planned);
                    output["warning"] = json!("Only part of the planned tasks have been created");
                }
                output
            })
        }
        _=>unreachable!()
    };
    state
        .records()?
        .approvals
        .insert(id, Decision::Finished(Instant::now(), result));
    state.changed.send_replace(());
    app.emit("feed-approval-changed", ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expiry_and_retention_boundaries() {
        let start = Instant::now();
        let end = start + LIFETIME;
        let mut records = Records::default();
        let request: Request = serde_json::from_value(
            json!({"script_name":"post","script_config":{"placement":"post"}}),
        )
        .unwrap();
        records.approvals.insert(
            "test".into(),
            Decision::Waiting(Plan {
                request,
                targets: Vec::new(),
                expires: end,
            }),
        );
        records.prune(end - Duration::from_millis(1));
        assert!(matches!(
            records.approvals.get("test"),
            Some(Decision::Waiting(_))
        ));
        records.prune(end);
        assert!(
            matches!(records.approvals.get("test"),Some(Decision::Finished(_,Err(message))) if message==EXPIRED)
        );
        records.prune(end + RETENTION - Duration::from_millis(1));
        assert!(records.approvals.contains_key("test"));
        records.prune(end + RETENTION);
        assert!(!records.approvals.contains_key("test"));

        records.approvals.insert("unpolled".into(), Decision::TaskAction {
            id: 1, action: "stop".into(), expires: end,
        });
        records.prune(end + RETENTION);
        assert!(!records.approvals.contains_key("unpolled"));
    }
}
