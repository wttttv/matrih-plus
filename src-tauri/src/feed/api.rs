use super::{media::Profile, Hook, Task};
use crate::{
    materials::library,
    warmup::{
        assignment::{targets, Context, Target},
        plans, queue,
    },
};
use rusqlite::{params, Connection};
use crate::device_ops::switch_account::{follow_back, login, post_actions, profile_actions, unfollow_all};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

#[derive(Clone, Deserialize)]
pub(crate) struct Request {
    pub(super) script_name: String,
    pub(super) script_config: Value,
    #[serde(default)]
    serials: Vec<String>,
    #[serde(default)]
    usernames: Vec<String>,
    platform: Option<String>,
    pub(super) start_time: Option<String>,
    close_app: Option<bool>,
    enable_multi_account: Option<bool>,
    force: Option<bool>,
    #[serde(skip)]
    physical_aliases: std::collections::HashMap<String,String>,
    #[serde(skip)]
    message_scope: Option<MessageScope>,
    #[serde(skip)]
    pub(super) login_plan: Option<login::ExternalPlan>,
    #[serde(skip)]
    pub(super) follow_plan: Option<follow_back::FollowPlan>,
    #[serde(skip)]
    pub(super) profile_action_plan: Option<profile_actions::Plan>,
    #[serde(skip)]
    pub(super) post_action_plan: Option<post_actions::Plan>,
    #[serde(skip)]
    pub(super) unfollow_all_plan: Option<unfollow_all::Plan>,
    #[serde(flatten)]
    extra: std::collections::HashMap<String,serde::de::IgnoredAny>,
}

#[derive(Clone)]
struct MessageScope {
    online:Vec<String>,
    users:std::collections::HashMap<String,String>,
}

pub(crate) fn supported_platforms() -> &'static [&'static str] {
    match option_env!("VITE_TARGET_APP") {
        Some("instagram") => &["instagram"],
        Some("threads") => &["threads"],
        _ => &["instagram", "threads"],
    }
}

pub(super) fn resolve_platform(name: Option<&str>) -> Result<crate::warmup::Platform, String> {
    let supported = supported_platforms();
    let normalized=name.map(|s|s.trim().to_ascii_lowercase());
    let value = normalized.as_deref().unwrap_or(supported[0]);
    if !supported.contains(&value) {
        return Err(format!(
            "This build cannot drive '{value}'. Available: {}.",
            supported.join(", ")
        ));
    }
    Ok(if value == "threads" {
        crate::warmup::Platform::Threads
    } else {
        crate::warmup::Platform::Instagram
    })
}

impl Request {
    fn matches_accounts(&self) -> bool { matches!(self.script_name.as_str(), "match_account" | "match_accounts") }
    fn freezes_android_user(&self) -> bool { matches!(self.script_name.as_str(),"message"|"scrape_users") || self.matches_accounts() || self.script_name==unfollow_all::NAME }

    pub(super) fn schema(&self)->Result<Value,String>{
        if self.script_name==unfollow_all::NAME { return Ok(unfollow_all::schema(self.target_platform()?)); }
        if post_actions::matches(&self.script_name) { return post_actions::schema(&self.script_name,self.target_platform()?); }
        if profile_actions::matches(&self.script_name) { self.target_platform()?; return Ok(profile_actions::schema(&self.script_name)); }
        let text=if self.script_name=="profile" {self.target_platform()?;include_str!("mcp_threads_profile.json")}
        else if self.script_name=="account_warmup"{include_str!("mcp_warmup.json")}
        else if self.script_name=="boost_comment"{self.target_platform()?;include_str!("mcp_boost_comment.json")}
        else if self.matches_accounts(){self.target_platform()?;include_str!("mcp_match_accounts.json")}
        else if self.script_name=="login"{self.target_platform()?;include_str!("mcp_login.json")}
        else if self.script_name==follow_back::NAME{self.target_platform()?;follow_back::SCHEMA}
        else if self.script_name=="scrape_users"{self.target_platform()?;include_str!("mcp_scrape_users.json")}
        else if self.script_name=="message"{self.target_platform()?;include_str!("mcp_threads_message.json")}
        else if self.script_name=="custom_script"{self.target_platform()?;include_str!("mcp_custom_script.json")}
        else if self.target_platform()?==crate::warmup::Platform::Threads{include_str!("mcp_threads_post.json")}
        else {include_str!("mcp_post.json")};
        serde_json::from_str(text).map_err(|e|e.to_string())
    }
    fn supported_script(&self) -> bool {
        matches!(self.script_name.as_str(), "post" | "account_warmup")
            || ((self.matches_accounts() || self.script_name==unfollow_all::NAME || post_actions::matches(&self.script_name) || profile_actions::matches(&self.script_name) || matches!(self.script_name.as_str(), "profile" | "custom_script" | "boost_comment" | "message" | "scrape_users" | "login" | "follow_back")) && self.target_platform().is_ok())
    }
    pub(super) fn message_user(&self, serial:&str) -> Result<Option<String>,String> {
        if let Some(scope)=&self.message_scope {
            crate::warmup::assignment::scoped_android_user(serial,&scope.online,&self.physical_aliases,&scope.users)
        } else { Ok(None) }
    }
    pub(super) fn target_platform(&self) -> Result<crate::warmup::Platform, String> {
        let platform=resolve_platform(self.platform.as_deref())?;
        if self.script_name=="message" && platform!=crate::warmup::Platform::Threads {
            return Err("Personal posts on the list are available on Threads".into());
        }
        if self.script_name=="repost" && platform!=crate::warmup::Platform::Threads { return Err("Repost by link is available in Threads".into()); }
        Ok(platform)
    }
}

pub(crate) fn storage_error(error:impl std::fmt::Display)->String {format!("Database error: {error}")}

fn physical_external_target(serial:&str, aliases:&std::collections::HashMap<String,String>) -> Option<String> {
    let serial=serial.trim();
    let physical=aliases.get(serial).map_or(serial,String::as_str);
    (!physical.is_empty() && !physical.contains(':') && !physical.contains("._adb-")).then(||physical.to_owned())
}

fn lookup(db: &Connection, request: &Request) -> Result<Vec<Target>, String> {
    let platform = request.target_platform()?;
    let mut context = Context {
        platform,
        serials: request.serials.clone(),
        packages: vec![platform.package().into()],
        prefix: String::new(),
        multi: !request.matches_accounts() && request.enable_multi_account.unwrap_or(false),
        start_at: None,
        min_interval: 0,
        max_interval: 0,
    };
    let boost=request.script_name=="boost_comment";
    let scoped=boost || request.freezes_android_user();
    let explicit = boost.then(||request.script_config["username"].as_str()
        .and_then(crate::warmup::assignment::normalized_handle)).flatten();
    if request.usernames.is_empty() {
        if scoped && context.multi {
            if request.script_name=="scrape_users" {
                let canonical=context.serials.iter().filter_map(|serial|physical_external_target(serial,&request.physical_aliases))
                    .collect::<std::collections::BTreeSet<_>>();
                let active_aliases=request.physical_aliases.iter().filter(|(transport,physical)|{
                    canonical.contains(*physical) && request.message_scope.as_ref().is_none_or(|scope|scope.online.contains(*transport))
                }).map(|(transport,_)|transport.clone()).collect::<std::collections::BTreeSet<_>>();
                context.serials=canonical.into_iter().chain(active_aliases).collect();
                context.packages.clear();
                let found=crate::warmup::assignment::assigned_targets(db,&context,&Default::default()).map_err(storage_error)?;
                let mut distinct=Vec::new();
                let mut actors=std::collections::HashSet::new();
                for mut target in found {
                    let Some(physical)=physical_external_target(&target.serial,&request.physical_aliases) else {continue};
                    let Some(name)=target.username.as_deref().and_then(crate::warmup::assignment::normalized_handle) else {continue};
                    target.serial=physical;
                    if actors.insert((target.serial.clone(),target.package.clone(),name)) {distinct.push(target);}
                }
                return Ok(distinct);
            }
            let mut assigned=crate::warmup::assignment::assigned_targets(db,&context,&request.physical_aliases).map_err(storage_error)?;
            if let Some(explicit)=explicit {
                assigned.retain(|t| t.username.as_deref().and_then(crate::warmup::assignment::normalized_handle).as_ref()==Some(&explicit));
            }
            return Ok(assigned);
        }
        let mut selected = targets(db, &context).map_err(storage_error)?;
        if let Some(username)=explicit {
            for target in &mut selected { target.username=Some(username.clone()); }
        }
        return Ok(selected);
    }
    let mut stmt = db.prepare("SELECT device,packagename,username FROM account WHERE platform=?2 AND status=0 AND username=?1 AND coalesce(device,'')<>'' ORDER BY id DESC").map_err(storage_error)?;
    let mut output = Vec::new();
    for name in &request.usernames {
        let rows = stmt
            .query_map(params![name, platform.name()], |row| {
                Ok(Target {
                    serial: row.get(0)?,
                    package: row.get(1)?,
                    username: row.get(2)?,
                })
            })
            .map_err(storage_error)?;
        for row in rows {
            let mut row = row.map_err(storage_error)?;
            if request.matches_accounts() { row.username=None; }
            if scoped {
                let Some(physical)=physical_external_target(&row.serial,&request.physical_aliases) else { continue; };
                row.serial=physical;
            }
            if row.package.as_deref().unwrap_or("").is_empty() {
                row.package = Some(platform.package().into());
            }
            if !output.contains(&row) {
                output.push(row);
            }
        }
    }
    Ok(output)
}

pub(super) fn service_field(key:&str)->bool{
    matches!(key,"enable_multi_account"|"start_time"|"close_app"|"job_count"|"min_duration"|"max_duration"|
        "min_interval"|"max_interval"|"rotate_proxy"|"before_task_custom_script_id"|"before_task_wait_secs"|
        "before_task_continue_on_error"|"selectedPlatform"|"switch_account_method"|"official_packages"|
        "clone_package_prefix"|"username")
}

fn validate_fields(request:&Request)->Result<(),String>{
    if request.script_name==unfollow_all::NAME {
        return unfollow_all::validate_external(request.target_platform()?,&request.script_config).map(|_|());
    }
    if !request.script_config.is_null() && !request.script_config.is_object() {
        return Err("script_config: script_config must be a JSON object".into());
    }
    if request.script_name=="login" {
        if !request.extra.is_empty() {
            return Err("Entry request contains unsupported fields".into());
        }
        return login::check_external(&request.script_config,&request.usernames,request.enable_multi_account==Some(true)).map(|_| ());
    }
    if request.script_name==follow_back::NAME {
        if !request.extra.is_empty() { return Err("The request contains unsupported fields".into()); }
        return follow_back::Settings::read(&request.script_config).map(|_|());
    }
    if post_actions::matches(&request.script_name) {
        if !request.extra.is_empty() { return Err("The request contains unsupported fields".into()); }
        return post_actions::validate_external(&request.script_name,request.target_platform()?,&request.script_config);
    }
    if profile_actions::matches(&request.script_name) {
        if !request.extra.is_empty() { return Err("The request contains unsupported fields".into()); }
        return profile_actions::validate_external(&request.script_config);
    }
    let schema=request.schema()?;
    if request.script_name=="scrape_users" {
        return crate::scrape_users::Settings::read(&request.script_config).map(|_| ());
    }
    if request.script_name=="message" {
        return crate::threads_messages::Input::external(&request.script_config);
    }
    if request.script_name=="boost_comment" {
        let config = &request.script_config;
        if config["enable_reply_comment"]==true && config["reply_contents"].as_str().is_none() {
            return Err("reply_contents: required when enable_reply_comment is true".into());
        }
        if config.get("username").is_some_and(|u| !u.is_null() && u.as_str().and_then(crate::warmup::assignment::normalized_handle).is_none()) {
            return Err("username: expected an account handle".into());
        }
        if let Some(name)=config["username"].as_str().and_then(crate::warmup::assignment::normalized_handle) {
            if request.usernames.iter().any(|u|crate::warmup::assignment::normalized_handle(u).as_ref()!=Some(&name)) {
                return Err("username conflicts with usernames".into());
            }
        }
        let settings:crate::boost_comments::Settings=serde_json::from_value(config.clone()).map_err(|e|e.to_string())?;
        return settings.validate();
    }
    if request.script_name=="custom_script" {
        let id=&request.script_config["custom_script_id"];
        if id.is_null() || id.as_f64()==Some(0.0) {
            return Err("custom_script_id: required".into());
        }
    }
    let mut errors=Vec::new();
    for definition in schema["fields"].as_array().into_iter().flatten(){
        let Some(key)=definition["key"].as_str() else{continue};
        let Some(value)=request.script_config.get(key) else{continue};
        let field=&schema["config_schema"]["properties"][key];
        let Some(kind)=field["type"].as_str() else{continue};
        if value.is_null(){continue;}
        let text=value.as_str().map(str::trim);
        let valid=match kind{
            "integer"|"number"=>value.is_number() || text.is_some_and(|s|s.parse::<f64>().is_ok()),
            "boolean"=>value.is_boolean() || value.is_number() || matches!(text,Some("true"|"false"|"1"|"0")),
            "string"=>value.is_string() || value.is_boolean() || value.is_number(),
            "object"=>value.is_object() || value.is_string(),
            "array"=>value.is_array() || value.is_string(),
            _=>true,
        };
        if !valid{let expected=if kind=="array"{"string[]"}else{kind};errors.push(format!("{key}: expected {expected}"));continue;}
        if let (Some(token),Some(choices))=(text.filter(|s|!s.is_empty()),field["enum"].as_array()){
            if !choices.iter().any(|v|v.as_str()==Some(token)){errors.push(format!("{key}: must be one of: {}",choices.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));}
        }
    }
    if errors.is_empty(){Ok(())}else{Err(errors.join("; "))}
}

fn validate_post_platform(request:&Request)->Result<(),String> {
    if request.script_name!="post" || request.target_platform()?!=crate::warmup::Platform::Instagram{return Ok(());}
    let kind=&request.script_config["content_type"];
    let integer=kind.as_i64().or_else(||kind.as_str()?.trim().parse().ok());
    if integer==Some(2) {return Err("content_type 2 (text-only) is supported only on Threads, not instagram".into());}
    let draft=&request.script_config["save_draft"];
    if draft==true || draft.as_i64().is_some_and(|n|n!=0) || draft.as_str().is_some_and(|s|s=="1" || s.eq_ignore_ascii_case("true")){
        return Err("save_draft is supported only on TikTok (normal videos) and Threads, not instagram".into());
    }
    Ok(())
}

fn prepare(db: &Connection, request: &Request, frozen: Option<Vec<Target>>) -> Result<(i64, Vec<Target>, Option<Profile>), String> {
    if request.script_name.trim().is_empty() {
        return Err("No name given for script".into());
    }
    if !request.supported_script() {
        return Err("The script or platform is not supported".into());
    }
    let platform = request.target_platform()?;
    if !request.script_config.is_null() && !request.script_config.is_object() {
        return Err("script_config must be an object".into());
    }
    if request.serials.is_empty() && request.usernames.is_empty() {
        return Err("Devices or accounts are not specified".into());
    }
    validate_fields(request)?;
    validate_post_platform(request)?;
    let profile = if request.script_name=="post" {
        Some(Profile::decode_for(request.script_config.clone(),platform).unwrap_or_default())
    }else{None};
    let targets = if request.script_name=="login" {
        let plan=request.login_plan.as_ref().ok_or("Confirmed purpose of entry is required")?;
        let targets=plan.targets();
        if frozen.as_ref().is_some_and(|old|old!=&targets) {
            return Err("The purpose of the entrance has changed. Create a new plan.".into());
        }
        targets
    } else if request.script_name==follow_back::NAME {
        let plan=request.follow_plan.as_ref().ok_or("Confirmed assignment of a response follow is required")?;
        let targets=plan.targets();
        if frozen.as_ref().is_some_and(|old|old!=&targets) {
            return Err("The purpose of the response follow has changed. Create a new plan.".into());
        }
        targets
    } else if request.script_name==unfollow_all::NAME {
        let plan=request.unfollow_all_plan.as_ref().ok_or("An approved exact list of subscriptions is required")?;
        let targets=plan.targets();
        if frozen.as_ref().is_some_and(|old|old!=&targets) { return Err("Your purpose has changed. Create a new plan.".into()); }
        targets
    } else if post_actions::matches(&request.script_name) {
        let plan=request.post_action_plan.as_ref().ok_or("Confirmed purpose of action is required")?;
        let targets=plan.targets();
        if frozen.as_ref().is_some_and(|old|old!=&targets) { return Err("Your purpose has changed. Create a new plan.".into()); }
        targets
    } else if profile_actions::matches(&request.script_name) {
        let plan=request.profile_action_plan.as_ref().ok_or("Confirmed purpose of action is required")?;
        let targets=plan.targets();
        if frozen.as_ref().is_some_and(|old|old!=&targets) { return Err("Your purpose has changed. Create a new plan.".into()); }
        targets
    } else { match frozen {Some(targets)=>targets,None=>lookup(db,request)?} };

    let time = request.start_time.as_deref().unwrap_or("");
    let due: Option<i64> = db
        .query_row(
            "SELECT CASE WHEN ?1='' THEN unixepoch()
             WHEN length(?1)=5 THEN unixepoch(date('now','localtime')||' '||?1,'utc')
             ELSE unixepoch(?1,'utc') END",
            [time],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok((due.unwrap_or(0), targets, profile))
}

fn check_future(db: &Connection, req: &Request, due: i64) -> Result<(), String> {
    if req
        .start_time
        .as_deref()
        .is_some_and(|time| !time.is_empty())
    {
        let now: i64 = db
            .query_row("SELECT unixepoch()", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if due <= now {
            return Err("The planned launch time has already passed".into());
        }
    }
    Ok(())
}

async fn capture_message_scope(app:&AppHandle, request:&mut Request) -> Result<(),String> {
    request.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
    let online=app.state::<crate::adb::OnlineDevices>().0.lock().await.clone();
    let users=crate::task_settings::work_users_snapshot(app)?;
    request.message_scope=Some(MessageScope{online,users});
    Ok(())
}

async fn unfollow_launch(app:&AppHandle, request:&Request) -> Result<unfollow_all::Launch,String> {
    unfollow_all::external_launch(app,request.target_platform()?,&request.serials,&request.usernames,
        request.enable_multi_account.unwrap_or(false),request.close_app.unwrap_or(true),&request.script_config).await
}

pub(crate) async fn preview_unfollow_all_rest(app:AppHandle,request:Request) -> Result<unfollow_all::Preview,String> {
    if request.script_name!=unfollow_all::NAME {return Err("unfollow_all is expected".into());}
    if request.script_config.get("preview_token").is_some(){return Err("New preview does not accept token".into());}
    let launch=unfollow_launch(&app,&request).await?;
    unfollow_all::preview_external(&app,launch,request.start_time).await
}

async fn resolve_online(app: &AppHandle, req: &mut Request) -> Result<(), String> {
    if req.script_name==unfollow_all::NAME {
        if req.script_config.get("preview_token").is_some(){return Err("MCP uses plan_tasks without REST token".into());}
        req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
        req.unfollow_all_plan=Some(unfollow_all::plan_external(app,unfollow_launch(app,req).await?).await?);
        return Ok(());
    }
    if post_actions::matches(&req.script_name) {
        req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
        let plan=post_actions::external_plan(app,&req.script_name,req.target_platform()?,&req.serials,&req.usernames,
            req.enable_multi_account.unwrap_or(false),req.close_app.unwrap_or(true),&req.script_config).await?;
        req.script_config=plan.effective_settings(&req.script_config);
        req.post_action_plan=Some(plan);
        return Ok(());
    }
    if profile_actions::matches(&req.script_name) {
        req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
        let plan=profile_actions::external_plan(app,&req.script_name,req.target_platform()?,&req.serials,&req.usernames,
            req.enable_multi_account.unwrap_or(false),req.close_app.unwrap_or(true),&req.script_config).await?;
        req.script_config=plan.effective_settings(&req.script_config);
        req.profile_action_plan=Some(plan);
        return Ok(());
    }
    if req.script_name==follow_back::NAME {
        req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
        let plan=follow_back::external_plan(app,req.target_platform()?,&req.serials,&req.usernames,
            req.enable_multi_account.unwrap_or(false),req.close_app.unwrap_or(true),&req.script_config).await?;
        req.script_config=plan.effective_settings();
        req.follow_plan=Some(plan);
        return Ok(());
    }
    if req.script_name=="login" {
        let explicit=login::check_external(&req.script_config,&req.usernames,req.enable_multi_account==Some(true))?;
        req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;
        req.login_plan=Some(login::external_plan(app,req.target_platform()?,&req.serials,&req.usernames,
            explicit.as_deref(),req.close_app.unwrap_or(true)).await?);
        return Ok(());
    }
    if req.script_name=="boost_comment" || req.freezes_android_user() {
        if req.freezes_android_user(){capture_message_scope(app,req).await?;}
        else{req.physical_aliases=crate::warmup::assignment::device_aliases(app).await;}
        if req.usernames.is_empty() && !req.serials.is_empty() {
            let devices=app.state::<crate::adb::OnlineDevices>();
            let online=devices.0.lock().await;
            let mut seen=std::collections::HashSet::new();
            req.serials=req.serials.iter().filter_map(|s|physical_external_target(s,&req.physical_aliases))
                .filter(|s| online.iter().any(|candidate| candidate==s || req.physical_aliases.get(candidate)==Some(s)) && seen.insert(s.clone()))
                .collect();
        }
        return Ok(());
    }
    if req.usernames.is_empty() && !req.serials.is_empty() {
        let devices = app.state::<crate::adb::OnlineDevices>();
        if req.script_name=="custom_script" {
            let aliases=crate::warmup::assignment::device_aliases(app).await;
            let online=devices.0.lock().await;
            let mut seen=std::collections::HashSet::new();
            req.serials=req.serials.iter().map(|s|aliases.get(s.trim()).cloned().unwrap_or_else(||s.trim().to_owned()))
                .filter(|s| !s.is_empty() && online.iter().any(|id| id==s || aliases.get(id)==Some(s)) && seen.insert(s.clone())).collect();
        } else {
            let online = devices.0.lock().await;
            req.serials.retain(|id| online.contains(id));
        }
    }
    Ok(())
}

pub(crate) fn http_code(error: &str) -> u32 {
    match error {
        "No name given for script" => 40002,
        "The script or platform is not supported" => 40003,
        "Auto-start tasks off" => 40006,
        "No suitable saved accounts" => 40007,
        _ if error.starts_with("Database error:") => 50001,
        _ => 40001,
    }
}

pub(crate) async fn preview(app: AppHandle, mut request: Request) -> Result<(Request,Vec<Target>), String> {
    validate_post_platform(&request)?;
    validate_fields(&request).map_err(|e|format!("script_config is not valid for '{}': {e}",request.script_name))?;
    resolve_online(&app, &mut request).await?;
    library(app, move |lib| {
        let (due, targets, _) = prepare(&lib.db, &request,None)?;
        check_future(&lib.db, &request, due)?;
        if request.start_time.as_deref().is_some_and(|s| !s.is_empty()) {
            request.start_time=Some(lib.db.query_row("SELECT datetime(?,'unixepoch','localtime')",[due],|r|r.get(0)).map_err(|e|e.to_string())?);
        }
        Ok((request,targets))
    }).await
}

pub(crate) async fn create(
    app: AppHandle,
    mut request: Request,
    expected: Option<Vec<Target>>,
) -> Result<Vec<i64>, String> {
    if expected.is_none() {
        if request.serials.is_empty() && request.usernames.is_empty(){return Err("Devices or accounts are not specified".into());}
        if request.script_name.trim().is_empty(){return Err("No name given for script".into());}
        if let [platform]=supported_platforms(){
            if !request.freezes_android_user() || request.platform.is_none(){request.platform=Some(platform.to_string());}
        }
        if !request.supported_script(){return Err("The script or platform is not supported".into());}
        validate_fields(&request).and_then(|()|validate_post_platform(&request)).map_err(|e|format!("Invalid script_config for '{}': {e}",request.script_name))?;
    }
    if request.script_name==unfollow_all::NAME {
        if expected.is_none() {
            let token=request.script_config["preview_token"].as_str()
                .ok_or("First, confirm your follow list via POST /api/v1/task/unfollow-all/preview")?;
            let launch=unfollow_launch(&app,&request).await?;
            request.unfollow_all_plan=Some(unfollow_all::consume(&app,launch,token,"api",request.start_time.as_deref())?);
        }
        request.unfollow_all_plan.as_ref().ok_or("An approved exact list of subscriptions is required")?.recheck(&app).await?;
        request.physical_aliases=crate::warmup::assignment::device_aliases(&app).await;
    } else if request.script_name=="login" {
        let old=request.login_plan.take();
        resolve_online(&app,&mut request).await?;
        if expected.is_some() && old!=request.login_plan {
            return Err("Your account, device, package, or Android profile has changed. Create a new plan.".into());
        }
    } else if request.script_name==follow_back::NAME {
        let old=request.follow_plan.take();
        resolve_online(&app,&mut request).await?;
        if expected.is_some() && old!=request.follow_plan {
            return Err("Your account, device, package, or Android profile has changed. Create a new plan.".into());
        }
    } else if post_actions::matches(&request.script_name) {
        let old=request.post_action_plan.take();
        resolve_online(&app,&mut request).await?;
        if expected.is_some() && old!=request.post_action_plan {
            return Err("Your account, device, package, or Android profile has changed. Create a new plan.".into());
        }
    } else if profile_actions::matches(&request.script_name) {
        let old=request.profile_action_plan.take();
        resolve_online(&app,&mut request).await?;
        if expected.is_some() && old!=request.profile_action_plan {
            return Err("Your account, device, package, or Android profile has changed. Create a new plan.".into());
        }
    } else if let Some(targets)=expected.as_ref().filter(|_|request.freezes_android_user()){
        let frozen=request.clone();
        capture_message_scope(&app,&mut request).await?;
        for target in targets {
            if frozen.message_user(&target.serial)?!=request.message_user(&target.serial)? {
                return Err("Android's work profile has changed. Create a new plan.".into());
            }
        }
    } else if expected.is_none() { resolve_online(&app, &mut request).await?; }
    library(app, move |lib| enqueue(&mut lib.db, request, expected)).await
}

fn enqueue(
    db: &mut Connection,
    request: Request,
    expected: Option<Vec<Target>>,
) -> Result<Vec<i64>, String> {
    queue::initialize(db).map_err(storage_error)?;
    let source = if expected.is_some() { "mcp" } else { "api" };
    let enabled: bool = db
        .query_row("SELECT agent FROM feed_access WHERE id=1", [], |row| {
            row.get(0)
        })
        .map_err(|e| e.to_string())?;
    if !enabled && !request.force.unwrap_or(false) {
        return Err("Auto-start tasks off".into());
    }
    let (due,targets,profile)=prepare(db,&request,expected)?;
    let due = if source=="api" {
        let raw: String=db.query_row("SELECT date('now','localtime')||' '||coalesce(nullif(?,''),strftime('%H:%M','now','localtime'))||':00'",[request.start_time.as_deref().unwrap_or("")],|r|r.get(0)).map_err(|e|e.to_string())?;
        let timestamp:Option<i64>=db.query_row("SELECT unixepoch(?,'utc')",[&raw],|r|r.get(0)).map_err(|e|e.to_string())?;
        timestamp.map(rusqlite::types::Value::Integer).unwrap_or(rusqlite::types::Value::Text(raw))
    } else {
        check_future(db,&request,due)?;
        rusqlite::types::Value::Integer(due)
    };
    if targets.is_empty() {
        return Err("No suitable devices or accounts".into());
    }
    if let Some(plan) = &request.unfollow_all_plan {
        return plan.enqueue_db(db,&request.physical_aliases,&due,source,request.start_time.as_deref());
    }
    if let Some(plan) = &request.post_action_plan {
        return plan.enqueue(db,&request.physical_aliases,&due,source,request.start_time.as_deref());
    }
    if let Some(plan) = &request.profile_action_plan {
        return plan.enqueue(db,&request.physical_aliases,&due,source,request.start_time.as_deref());
    }
    if let Some(plan) = &request.follow_plan {
        return plan.enqueue(db,&request.physical_aliases,&due,source,request.start_time.as_deref());
    }
    if let Some(plan) = &request.login_plan {
        let remark = if source == "mcp" {
            "MCP: login"
        } else if request.usernames.is_empty() {
            "Created via API"
        } else {
            "Created via API (by username)"
        };
        return plan.enqueue(
            db, &request.physical_aliases, &due, source, remark, request.start_time.as_deref(),
        );
    }
    let groups = plans::primary_groups(db).map_err(storage_error)?;
    let mut ids = Vec::new();
    let mut write_error = None;
    let platform = request.target_platform()?;
    let batch=(request.script_name=="message").then(||uuid::Uuid::new_v4().to_string());
    let destinations:Vec<_>=if batch.is_some(){
        let assignments=crate::threads_messages::external_assignments(&request.script_config,&targets)?;
        assignments.into_iter().map(|item|(item.target,Some(item.recipient))).collect()
    }else{targets.into_iter().map(|target|(target,None)).collect()};
    let jobs=destinations.len();
    for (index,(target,recipient)) in destinations.into_iter().enumerate() {
        let job_count=if source=="api" {jobs} else {index};
        let remark = if source == "mcp" {
            format!("MCP: {}",request.script_name)
        } else if request.usernames.is_empty() { "Created via API".into() }
        else { "Created via API (by username)".into() };
        let mut config = if let Some(profile) = &profile {
            json!(Task {
                platform,
                script: "post".into(),
                expand_prefix: None,
                package: target.package.as_deref().unwrap_or(platform.package()).to_owned(),
                username: target.username.clone(),
                group: groups.get(&target.serial).copied().unwrap_or_default(),
                launch_options: json!({"source":source,"start_time":request.start_time.as_deref().unwrap_or(""),"enable_multi_account":request.enable_multi_account.unwrap_or(false)}).as_object().cloned().unwrap_or_default(),
                    job_count,
                close_app: request.close_app.unwrap_or(true),
                switch_account_method: request.script_config["switch_account_method"]
                    .as_str()
                    .unwrap_or("profile")
                    .to_string(),
                hook: serde_json::from_value::<Hook>(request.script_config.clone()).unwrap_or_default(),
                profile: profile.clone(),
            })
        } else {
            let mut config = request.script_config.as_object().cloned().map(Value::Object).unwrap_or_else(||json!({}));
            if request.script_name=="account_warmup"{config["external_warmup"] = json!(true);}
            if request.script_name=="custom_script" {
                config.as_object_mut().unwrap().retain(|key,_|crate::custom_scripts::external_field(key));
            }
            if request.script_name=="boost_comment" {
                config.as_object_mut().unwrap().retain(|key,_|crate::boost_comments::field(key) ||
                    matches!(key.as_str(),"switch_account_method" | "rotate_proxy" |
                        "before_task_custom_script_id" | "before_task_wait_secs" | "before_task_continue_on_error"));
            }
            if let Some(recipient)=recipient.as_ref() {
                config.as_object_mut().unwrap().retain(|key,_|matches!(key.as_str(),"message_content"|
                    "switch_account_method"|"rotate_proxy"|"before_task_custom_script_id"|
                    "before_task_wait_secs"|"before_task_continue_on_error"));
                config["target_users"]=json!([recipient]);
                config["message_content"]=json!(request.script_config["message_content"].as_str().unwrap_or("").trim());
                config["dm_batch"]=json!(batch);
                config["dm_per_sender"]=json!(true);
                config["dm_android_user"]=json!(request.message_user(&target.serial)?);
            }
            if request.script_name=="scrape_users" {
                config=crate::scrape_users::Settings::read(&request.script_config)?.config();
                config["scrape_android_user"]=json!(request.message_user(&target.serial)?);
                config["scrape_device"]=json!(target.serial);
            }
            if request.matches_accounts() {
                config.as_object_mut().unwrap().retain(|key,_|matches!(key.as_str(),
                    "rotate_proxy"|"before_task_custom_script_id"|"before_task_wait_secs"|"before_task_continue_on_error"));
                config["match_android_user"] = json!(request.message_user(&target.serial)?);
                config["match_physical"] = json!(target.serial);
            }
            config["script"] = if request.matches_accounts() {json!("match_accounts")} else {json!(request.script_name)};
            config["platform"] = json!(platform.name());
            config["package"] = json!(target.package.as_deref().unwrap_or(platform.package()));
            config["username"] = json!(target.username);
            config["close_app"] = json!(request.close_app.unwrap_or(true));
            config["enable_multi_account"] = json!(!request.matches_accounts() && request.enable_multi_account.unwrap_or(false));
            config["job_count"] = json!(job_count);
            config["source"] = json!(source);
            config
        };
        if request.script_name=="post"{config["external_profile"]=if request.script_config.is_null(){json!({})}else{request.script_config.clone()};}
        if config["username"].is_null() {
            config.as_object_mut().unwrap().remove("username");
        }
        if let Some(time)=request.start_time.as_ref().filter(|s|!s.is_empty()) {
            config["start_time"]=json!(time);
        } else if let Some(object)=config.as_object_mut() {object.remove("start_time");}
        let settings_snapshot=if recipient.is_some() || request.matches_accounts() || request.script_name=="scrape_users"{config.clone()}else{request.script_config.clone()};
        let result=(|| -> rusqlite::Result<i64> {
            let tx=db.transaction()?;
            tx.execute("INSERT INTO warmup_tasks(serial,config,due,message) VALUES(?,?,?,?)",
                params![target.serial,config.to_string(),due,remark])?;
            let id=tx.last_insert_rowid();
            if let Err(e)=tx.execute("INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",params![id,settings_snapshot.to_string()]) {
                log::warn!("Failed to save task params for {id}: {e}");
            }
            tx.commit()?;
            Ok(id)
        })();
        match result {
            Ok(id)=>ids.push(id),
            Err(error)=>write_error=Some(storage_error(error)),
        }
    }
    if ids.is_empty() {
        if let Some(error) = write_error {
            return Err(error);
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_login_rejects_credentials_in_external_requests() {
        let fixture=json!({
            "script_name":"login","platform":supported_platforms()[0],
            "serials":["REAL"],"script_config":{"username":"alice"}
        });
        let clean:Request=serde_json::from_value(fixture.clone()).unwrap();
        assert!(validate_fields(&clean).is_ok());
        for key in ["password","pwd","email","otp","totp","login_target"] {
            let mut top=fixture.clone();
            top[key]=json!("sensitive-fixture");
            let request=serde_json::from_value(top).unwrap();
            assert!(validate_fields(&request).is_err());
            let mut config=fixture.clone();
            config["script_config"][key]=json!("sensitive-fixture");
            let request=serde_json::from_value(config).unwrap();
            assert!(validate_fields(&request).is_err());
        }
    }

    #[test]
    fn saved_login_rest_and_mcp_use_confirmed_assignments_atomically() {
        for name in supported_platforms() {
            let platform = resolve_platform(Some(name)).unwrap();
            for mcp in [false, true] {
                let mut db = Connection::open_in_memory().unwrap();
                crate::accounts::migrate(&mut db).unwrap();
                queue::initialize(&db).unwrap();
                for (id, username) in [(41, "alice"), (42, "bob")] {
                    db.execute(
                        "INSERT INTO account(id,email,pwd,username,device,packagename,platform)
                         VALUES(?,'','fixture-local',?,'REAL',?,?)",
                        params![id, username, platform.package(), platform.name()],
                    ).unwrap();
                }
                let mut request: Request = serde_json::from_value(json!({
                    "script_name":"login","platform":name,"serials":["REAL"],
                    "script_config":{},"enable_multi_account":true,"close_app":false,"force":true
                })).unwrap();
                let schema = request.schema().unwrap();
                assert_eq!(schema["name"], "login");
                assert_eq!(schema["config_schema"]["properties"].as_object().unwrap().len(), 1);
                assert!(schema["config_schema"]["properties"]["username"].is_object());

                let plan = login::ExternalPlan::synthetic_fixture(platform);
                let approved = mcp.then(|| plan.targets());
                request.login_plan = Some(plan);
                let count = |db: &Connection| {
                    db.query_row("SELECT count(*) FROM warmup_tasks", [], |r| r.get::<_, i64>(0))
                        .unwrap()
                };
                if mcp {
                    let mut changed = approved.clone().unwrap();
                    changed[1].serial = "DIFFERENT".into();
                    assert!(enqueue(&mut db, request.clone(), Some(changed)).is_err());
                    assert_eq!(count(&db), 0);
                }
                db.execute(
                    "INSERT INTO account_match_binding VALUES(42,'REAL',?,12)",
                    [platform.package()],
                ).unwrap();
                let stale = enqueue(&mut db, request.clone(), approved.clone()).unwrap_err();
                assert!(stale.contains("Create a new plan"));
                assert_eq!(http_code(&stale), 40001);
                assert_eq!(count(&db), 0);
                db.execute("UPDATE account_match_binding SET android_user=10 WHERE account=42", [])
                    .unwrap();

                db.execute_batch(
                    "CREATE TRIGGER fixture_write_failure BEFORE INSERT ON api_task_params
                     WHEN json_extract(NEW.script_config,'$.username')='bob'
                     BEGIN SELECT RAISE(ABORT,'fixture write failure'); END;",
                ).unwrap();
                let failure = enqueue(&mut db, request.clone(), approved.clone()).unwrap_err();
                assert_eq!(http_code(&failure), 50001);
                assert_eq!(count(&db), 0);
                db.execute_batch("DROP TRIGGER fixture_write_failure").unwrap();

                let ids = enqueue(&mut db, request, approved).unwrap();
                assert_eq!(ids.len(), 2);
                let source = if mcp { "mcp" } else { "api" };
                for (id, account_id) in ids.into_iter().zip([41, 42]) {
                    let (row, snapshot): (String, String) = db.query_row(
                        "SELECT t.config,p.script_config FROM warmup_tasks t
                         JOIN api_task_params p ON p.task_id=t.id WHERE t.id=?",
                        [id], |r| Ok((r.get(0)?, r.get(1)?)),
                    ).unwrap();
                    assert_eq!(row, snapshot);
                    assert!(!row.contains("fixture-local"));
                    let row: Value = serde_json::from_str(&row).unwrap();
                    assert_eq!(row["source"], source);
                    assert_eq!(row["platform"], platform.name());
                    assert_eq!(row["login_target"]["account_id"], account_id);
                    assert_eq!(row["login_target"]["android_user"], 10);
                    assert_eq!(row["login_options"]["close_app"], false);
                }
            }
        }
    }

    #[test]
    fn row_error_keeps_other_scheduled_posts() {
        let mut db = Connection::open_in_memory().unwrap();
        queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT);
          CREATE TRIGGER simulated_failure BEFORE INSERT ON warmup_tasks WHEN NEW.serial='fail'
          BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;").unwrap();
        let req:Request=serde_json::from_value(json!({"script_name":"post","serials":["ok-A","fail","ok-B"],"script_config":{"placement":"post"}})).unwrap();
        let ids = enqueue(&mut db, req, None).unwrap();
        assert_eq!(ids.len(), 2);
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM warmup_tasks WHERE serial IN ('ok-A','ok-B')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }
    #[test]
    fn boost_comments_external_fans_out_by_target_without_dropping_urls() {
        let mut db = Connection::open_in_memory().unwrap();
        queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT);").unwrap();
        let platform=supported_platforms()[0];
        let mut fixture=json!({
            "script_name":"boost_comment","platform":platform,"serials":["A","B"],"force":true,
            "script_config":{"target_comment_urls":"url-one\nurl-two","enable_like_comment":true,
                "expand_boost_comment_prefix":"not-owned-by-caller","boost_android_user":"88"}
        });
        let input:Request=serde_json::from_value(fixture.clone()).unwrap();
        assert_eq!(input.schema().unwrap()["config_schema"]["required"],json!(["target_comment_urls"]));
        let ids=enqueue(&mut db,input,None).unwrap();
        assert_eq!(ids.len(),2);
        for id in ids {
            let stored:String=db.query_row("SELECT config FROM warmup_tasks WHERE id=?",[id],|row|row.get(0)).unwrap();
            let stored:Value=serde_json::from_str(&stored).unwrap();
            assert_eq!(stored["target_comment_urls"],"url-one\nurl-two");
            assert_eq!(stored["enable_like_comment"],true);
            assert!(stored.get("boost_android_user").is_none());
            assert!(stored.get("expand_boost_comment_prefix").is_none());
        }
        fixture["script_config"]["enable_reply_comment"]=json!(true);
        let input:Request=serde_json::from_value(fixture.clone()).unwrap();
        assert!(validate_fields(&input).unwrap_err().contains("reply_contents"));
        fixture["script_config"]["reply_contents"]=json!("text");
        fixture["script_config"]["target_comment_urls"]=json!(["url-one","url-two"]);
        assert!(validate_fields(&serde_json::from_value(fixture).unwrap()).is_err());
    }

    #[test]
    fn boost_comment_accounts_and_wireless_targets_stay_explicit() {
        let db=Connection::open_in_memory().unwrap();
        let platform=supported_platforms()[0];
        let package=resolve_platform(Some(platform)).unwrap().package();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT);").unwrap();
        for name in ["alice","bob"] {
            db.execute("INSERT INTO account(username,device,platform,status,packagename,email) VALUES(?,'A',?,0,?,'')",
                params![name,platform,package]).unwrap();
        }
        let request:Request=serde_json::from_value(json!({
            "script_name":"boost_comment","platform":platform,"enable_multi_account":true,"serials":["A"],
            "script_config":{"username":"alice","target_comment_urls":"url","enable_like_comment":true}
        })).unwrap();
        let selected=lookup(&db,&request).unwrap();
        assert_eq!(selected.len(),1);
        assert_eq!(selected[0].username.as_deref(),Some("alice"));
        let mut request=request;
        request.usernames=vec!["bob".into()];
        assert!(validate_fields(&request).unwrap_err().contains("conflicts"));
        assert_eq!(physical_external_target("192.0.2.10:5555",&std::collections::HashMap::from([("192.0.2.10:5555".into(),"A".into())])).as_deref(),Some("A"));
        assert!(physical_external_target("192.0.2.10:5555",&std::collections::HashMap::new()).is_none());
    }

    #[test]
    fn threads_messages_rest_and_mcp_store_each_recipient_for_each_sender() {
        if !supported_platforms().contains(&"threads"){return;}
        let mut db=Connection::open_in_memory().unwrap();
        queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT);").unwrap();
        let raw=json!({"script_name":"message","platform":"threads","serials":["A","B"],"force":true,
            "script_config":{"target_users":["@one","two","ONE","three"],"message_content":" Alpha\nBeta ",
                "dm_batch":"untrusted","dm_android_user":"88"}});
        for external in [false,true] {
            let mut request:Request=serde_json::from_value(raw.clone()).unwrap();
            request.message_scope=Some(MessageScope{online:vec!["A".into(),"B".into()],users:std::collections::HashMap::from([("A".into(),"10".into())])});
            let plan=if external {Some(lookup(&db,&request).unwrap())}else{None};
            let ids=enqueue(&mut db,request,plan).unwrap();
            assert_eq!(ids.len(),6);
            for (index,id) in ids.iter().enumerate(){
                let (serial,config,snapshot):(String,String,String)=db.query_row(
                    "SELECT serial,config,script_config FROM warmup_tasks JOIN api_task_params ON task_id=id WHERE id=?",
                    [id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
                let config:Value=serde_json::from_str(&config).unwrap();
                assert_eq!(config,serde_json::from_str::<Value>(&snapshot).unwrap());
                assert_eq!(serial,if index<3{"A"}else{"B"});
                let recipient=["one","two","three"][index%3];
                assert_eq!(config["target_users"],json!([recipient]));
                assert_ne!(config["dm_batch"],"untrusted");
                assert_eq!(config["dm_android_user"],if index<3{json!("10")}else{Value::Null});
                assert_eq!(config["message_content"],"Alpha\nBeta");
                assert_eq!(config["dm_per_sender"],true);
            }
        }
    }

    #[test]
    fn account_match_alias_and_canonical_use_only_server_captured_scope() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        queue::initialize(&db).unwrap();
        for (name, approval) in [("match_account",false),("match_accounts",true)] {
            let platform=supported_platforms()[0];
            let mut request:Request=serde_json::from_value(json!({
                "script_name":name,"serials":["A"],"platform":platform,"enable_multi_account":true,
                "script_config":{"match_physical":"B","match_android_user":"999","proposal":"unchecked"}
            })).unwrap();
            request.message_scope=Some(MessageScope{
                online:vec!["A".into()],users:[("A".into(),"10".into())].into()
            });
            let frozen=if approval {Some(lookup(&db,&request).unwrap())} else {None};
            assert_eq!(request.schema().unwrap()["internal_name"],"match_accounts");
            let id=enqueue(&mut db,request,frozen).unwrap()[0];
            let stored:String=db.query_row("SELECT config FROM warmup_tasks WHERE id=?",[id],|r|r.get(0)).unwrap();
            let stored:Value=serde_json::from_str(&stored).unwrap();
            assert_eq!(stored["script"],"match_accounts");
            assert_eq!(stored["source"],if approval {"mcp"} else {"api"});
            assert_eq!(stored["match_android_user"],"10");
            assert_eq!(stored["match_physical"],"A");
            assert_eq!(stored["enable_multi_account"],false);
            assert!(stored.get("proposal").is_none());
        }
        assert_eq!(db.query_row("SELECT count(*) FROM account_match_review",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }

    #[test]
    fn scrape_users_external_queue_keeps_one_scalar_per_canonical_assignment() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        queue::initialize(&db).unwrap();
        let platform = supported_platforms()[0];
        let package = resolve_platform(Some(platform)).unwrap().package();
        db.execute("INSERT INTO account(username,device,platform,status,packagename,email,pwd) VALUES('fixture','old-tcp:5555',?1,0,?2,'','')",
            params![platform,package]).unwrap();
        for mcp in [false,true] {
            let mut request:Request=serde_json::from_value(json!({
                "script_name":"scrape_users","platform":platform,"serials":["unrelated"],"usernames":["fixture"],"force":true,"close_app":false,
                "script_config":{"mode":"keyword","search_keyword":"one phrase\nsecond line","max_scrape_count":52,
                    "scrape_android_user":"99","scrape_device":"other"}
            })).unwrap();
            request.physical_aliases=[("old-tcp:5555".into(),"REAL".into())].into();
            request.message_scope=Some(MessageScope{online:vec!["old-tcp:5555".into()],users:[("REAL".into(),"10".into())].into()});
            validate_fields(&request).unwrap();
            let targets=lookup(&db,&request).unwrap();
            assert_eq!(targets.len(),1);
            let ids=enqueue(&mut db,request,mcp.then_some(targets)).unwrap();
            assert_eq!(ids.len(),1);
            let (serial,config,snapshot):(String,String,String)=db.query_row(
                "SELECT serial,config,script_config FROM warmup_tasks JOIN api_task_params ON task_id=id WHERE id=?",
                [ids[0]],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            assert_eq!(serial,"REAL");
            assert_eq!(config,snapshot);
            let cfg:Value=serde_json::from_str(&config).unwrap();
            assert_eq!(cfg["username"],"fixture");
            assert_eq!(cfg["scrape_device"],"REAL");
            assert_eq!(cfg["scrape_android_user"],"10");
            assert_eq!(cfg["max_scrape_count"],52);
            assert_eq!(cfg["close_app"],false);
            assert_eq!(cfg["search_keyword"],"one phrase\nsecond line");
            assert_eq!(cfg["source"],if mcp{"mcp"}else{"api"});
        }
        let mut request:Request=serde_json::from_value(json!({
            "script_name":"scrape_users","platform":platform,"serials":["REAL"],"enable_multi_account":true,
            "script_config":{"target_username":"alice"}
        })).unwrap();
        request.physical_aliases=[("old-tcp:5555".into(),"REAL".into())].into();
        request.message_scope=Some(MessageScope{online:vec!["old-tcp:5555".into()],users:Default::default()});
        let targets=lookup(&db,&request).unwrap();
        assert_eq!(targets.len(),1);
        assert_eq!(targets[0].serial,"REAL");
        assert_eq!(targets[0].username.as_deref(),Some("fixture"));
        request.message_scope.as_mut().unwrap().online=vec!["REAL".into()];
        assert!(lookup(&db,&request).unwrap().is_empty());
        db.execute("INSERT INTO account(username,device,platform,status,packagename,email,pwd) VALUES('FIXTURE','REAL',?1,0,?2,'','')",
            params![platform,package]).unwrap();
        request.message_scope.as_mut().unwrap().online.push("old-tcp:5555".into());
        let targets=lookup(&db,&request).unwrap();
        assert_eq!(targets.len(),1);
        assert_eq!(targets[0].username.as_deref(),Some("FIXTURE"));
    }

    #[test]
    fn original_request_examples() {
        let sample = json!({"script_name":"post","script_config":null});
        assert!(serde_json::from_value::<Request>(sample).is_ok());
        assert!(serde_json::from_value::<Request>(json!({"script_name":"post"})).is_err());
        if let Ok(path) = std::env::var("MATRIH_FEED_API_VECTORS") {
            let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            for case in cases {
                let parsed = serde_json::from_value::<Request>(case["body"].clone()).is_ok();
                assert_eq!(Some(parsed), case["parsed"].as_bool(), "{}", case["case"]);
            }
        }
    }

    #[test]
    fn custom_script_external_id_is_required_and_kept_verbatim() {
        let mut db = Connection::open_in_memory().unwrap();
        queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT,email TEXT)").unwrap();
        for id in [Value::Null, json!(0), json!(0.0), json!(17), json!("17"), json!(17.0)] {
            let request = serde_json::from_value(json!({
                "script_name":"custom_script",
                "serials":["fixture"],
                "script_config":{"custom_script_id":id}
            })).unwrap();
            let result = enqueue(&mut db, request, None);
            if id.is_null() || id.as_f64() == Some(0.0) {
                assert!(result.unwrap_err().contains("custom_script_id: required"));
                continue;
            }
            let saved: String = db.query_row(
                "SELECT script_config FROM api_task_params WHERE task_id=?",
                [result.unwrap()[0]],
                |row| row.get(0)
            ).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&saved).unwrap()["custom_script_id"], id);
        }
    }

    #[test]
    fn threads_old_snapshot_types_and_list_keep_worker_semantics() {
        let p=Profile::decode_for(json!({"content_type":"1","image_count":"2","upload_wait_time_min":"17","upload_wait_time_max":"17",
            "upload_wait_time":3,"save_draft":"TRUE","material_list":[false,"/a",2,"","  ","/b"]}),crate::warmup::Platform::Threads).unwrap();
        assert_eq!(p.material_list, ["/a", "", "  ", "/b"]);
        assert!(p.save_draft);
        assert_eq!((p.image_count, p.threads_wait()), (2, 17));
        let p = Profile::decode_for(
            json!({"save_draft":1,"upload_wait_time_min":" 17 ","upload_wait_time":3}),
            crate::warmup::Platform::Threads,
        )
        .unwrap();
        assert_eq!(p.threads_wait(), 3);
        assert!(p.save_draft);
    }

    #[test]
    fn threads_effective_wait_uses_the_input_bounds() {
        for (base, low, high, expected) in [
            (3, 0, 0, 3),
            (0, 0, 0, 1),
            (3, 17, 0, 17),
            (3, 0, 17, 17),
            (3, 17, 2, 17),
            (3, -4, 17, 17),
        ] {
            let profile=Profile::decode_for(json!({"upload_wait_time":base,"upload_wait_time_min":low,"upload_wait_time_max":high}),crate::warmup::Platform::Threads).unwrap();
            assert_eq!(profile.threads_wait(), expected);
        }
        let p = Profile::decode_for(json!({}), crate::warmup::Platform::Threads).unwrap();
        assert_eq!(p.threads_wait(), 10);
        let p = Profile::decode_for(
            json!({"upload_wait_time":3,"upload_wait_time_min":2,"upload_wait_time_max":17}),
            crate::warmup::Platform::Threads,
        )
        .unwrap();
        for _ in 0..100 {
            assert!((2..=17).contains(&p.threads_wait()));
        }
    }

    #[test]
    fn threads_snapshot_routes_text_without_media_or_instagram_account() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT);
            INSERT INTO account VALUES(1,'same','wrong','instagram',0,NULL),(2,'same','fixture','threads',0,NULL)").unwrap();
        let request:Request=serde_json::from_value(json!({"script_name":"post","platform":"threads",
            "usernames":["same"],"script_config":{"content_type":"2","captions":"first\nsecond###line",
                "material_source":"localFolder","material_list":["/does/not/exist"],"save_draft":true,"image_count":-2}})).unwrap();
        let ids = enqueue(&mut db, request, None).unwrap();
        let (serial, raw): (String, String) = db
            .query_row(
                "SELECT serial,config FROM warmup_tasks WHERE id=?",
                [ids[0]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let task: Task = serde_json::from_str(&raw).unwrap();
        assert_eq!(serial, "fixture");
        assert_eq!(task.platform.name(), "threads");
        assert_eq!(task.package, "com.instagram.barcelona");
        assert!(task.profile.save_draft);
        assert_eq!(task.profile.upload_wait_time, 10);
        assert_eq!(task.profile.image_count, 1);
        let mut library = crate::materials::Library {
            db,
            files: "/does/not/exist".into(),
        };
        let batch = task
            .profile
            .claim(&mut library, 0, "same", 1, task.platform)
            .unwrap();
        assert_eq!(batch.caption, "second\nline");
        assert!(batch.files.is_empty() && batch.release.is_none());
    }

    #[test]
    fn named_account_uses_its_device_and_package() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,device TEXT,platform TEXT,status INTEGER,packagename TEXT);
            INSERT INTO account VALUES(1,'owner','test-serial','instagram',0,'com.instagram.clone'),
            (2,'owner','','instagram',0,NULL)").unwrap();
        let req: Request = serde_json::from_value(
            json!({"script_name":"post","usernames":["owner"],"script_config":{
                "placement":"post","material_list":["/fixture/A.jpg"],"content_type":1
            }}),
        )
        .unwrap();
        let (_, targets, profile) = prepare(&db, &req,None).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].package.as_deref(), Some("com.instagram.clone"));
        assert_eq!(profile.unwrap().material_list, ["/fixture/A.jpg"]);
        let ids = enqueue(&mut db, req, Some(targets)).unwrap();
        let stored: String = db
            .query_row(
                "SELECT config FROM warmup_tasks WHERE id=?",
                [ids[0]],
                |row| row.get(0),
            )
            .unwrap();
        let saved: Task = serde_json::from_str(&stored).unwrap();
        assert_eq!(saved.profile.material_list, ["/fixture/A.jpg"]);
        assert_eq!(saved.username.as_deref(), Some("owner"));
    }
}
