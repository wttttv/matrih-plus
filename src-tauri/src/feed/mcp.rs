use super::{api, approval};
use crate::adb::OnlineDevices;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tauri::{AppHandle, Manager};

const SCHEMAS: &str = include_str!("mcp_tools.json");
const POST: &str = include_str!("mcp_post.json");
const THREADS_MESSAGE:&str=include_str!("mcp_threads_message.json");
const BOOST_COMMENT: &str = include_str!("mcp_boost_comment.json");
use crate::device_ops::switch_account::{post_actions, profile_actions, unfollow_all};

const FOLLOW_BACK: &str = crate::device_ops::switch_account::follow_back::SCHEMA;

pub(crate) fn script_schema(args:&Value)->Result<Value,String> {
    let supported=api::supported_platforms();
    let name=args["script_name"].as_str().unwrap_or("").trim();
    if name.is_empty(){
        let mut scripts=Vec::new();
        for text in [POST,include_str!("mcp_warmup.json")]{
            let schema:Value=serde_json::from_str(text).map_err(|e|e.to_string())?;
            scripts.push(json!({"name":schema["name"],"platforms":schema["platforms"],"summary":schema["summary"],"fan_out":"one task per device or account"}));
        }
        let schema:Value=serde_json::from_str(include_str!("mcp_threads_profile.json")).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"profile","platforms":supported,"summary":schema["summary"],"fan_out":"one task per device or account"}));
        let custom:Value=serde_json::from_str(include_str!("mcp_custom_script.json")).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"custom_script","platforms":supported,"summary":custom["summary"],"fan_out":"one task per device or account"}));
        let comments:Value=serde_json::from_str(BOOST_COMMENT).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"boost_comment","platforms":supported,"summary":comments["summary"],"fan_out":"one task per device or account"}));
        let matches:Value=serde_json::from_str(include_str!("mcp_match_accounts.json")).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"match_account","platforms":supported,"summary":matches["summary"],"fan_out":"one task per device or account"}));
        let login:Value=serde_json::from_str(include_str!("mcp_login.json")).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"login","platforms":supported,"summary":login["summary"],"fan_out":"one task per saved account"}));
        let follow:Value=serde_json::from_str(FOLLOW_BACK).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"follow_back","platforms":supported,"summary":follow["summary"],"fan_out":"one task per saved account"}));
        for name in ["follow","unfollow"] {
            let schema=profile_actions::schema(name);
            scripts.push(json!({"name":name,"platforms":supported,"summary":schema["summary"],
                "fan_out":"one task per target, per device or account"}));
        }
        scripts.push(json!({"name":unfollow_all::NAME,"platforms":supported,
            "summary":"Read the proved Following list and queue an approved plan.","fan_out":"one task per approved profile"}));
        for name in post_actions::SCRIPTS {
            let platforms=supported.iter().copied().filter(|platform|name!="repost"||*platform=="threads").collect::<Vec<_>>();
            if let Some(platform)=platforms.first() {
                let schema=post_actions::schema(name,api::resolve_platform(Some(platform))?)?;
                scripts.push(json!({"name":name,"platforms":platforms,"summary":schema["summary"],
                    "fan_out":"one task per URL, per device or account"}));
            }
        }
        let scrape:Value=serde_json::from_str(include_str!("mcp_scrape_users.json")).map_err(|e|e.to_string())?;
        scripts.push(json!({"name":"scrape_users","platforms":supported,"summary":scrape["summary"],"fan_out":"one task per device or account"}));
        if supported.contains(&"threads") {
            let message:Value=serde_json::from_str(THREADS_MESSAGE).map_err(|e|e.to_string())?;
            scripts.push(json!({"name":"message","platforms":["threads"],"summary":message["summary"],"fan_out":"one task per recipient"}));
        }
        return Ok(json!({"platforms":supported,"scripts":scripts}));
    }
    if args["platform"].as_str().unwrap_or("").trim().is_empty() && supported.len()>1 {return Err("This build drives instagram and threads, so say which one this is for by passing platform.".into());}
    let platform=api::resolve_platform(args["platform"].as_str())?;
    if name==unfollow_all::NAME {return Ok(unfollow_all::schema(platform));}
    if post_actions::matches(name) { return post_actions::schema(name,platform); }
    if profile_actions::matches(name) { return Ok(profile_actions::schema(name)); }
    let text=match name{
        "profile"=>include_str!("mcp_threads_profile.json"),
        "boost_comment"=>BOOST_COMMENT,
        "message" if platform==crate::warmup::Platform::Threads=>THREADS_MESSAGE,
        "custom_script"=>include_str!("mcp_custom_script.json"),
        "match_account"|"match_accounts"=>include_str!("mcp_match_accounts.json"),
        "account_warmup"=>include_str!("mcp_warmup.json"),
        "login"=>include_str!("mcp_login.json"),
        "follow_back"=>FOLLOW_BACK,
        "scrape_users"=>include_str!("mcp_scrape_users.json"),
        "post" if platform==crate::warmup::Platform::Threads=>include_str!("mcp_threads_post.json"),
        "post"=>POST,
        _=>return Err("This scenario is not available".into()),
    };
    serde_json::from_str(text).map_err(|e|e.to_string())
}

struct Group {
    id:i64,
    name:String,
    members:HashSet<String>,
}

fn groups(db:&rusqlite::Connection,aliases:&HashMap<String,String>)->Result<Vec<Group>,String> {
    let mut statement=db.prepare("SELECT g.id,g.name,
        (SELECT json_group_array(serial) FROM (
           SELECT value serial FROM warmup_plans p JOIN json_each(p.data,'$.devices') WHERE p.id=-1-g.id
           UNION SELECT serial FROM warmup_primary_groups WHERE group_id=g.id))
        FROM device_groups g ORDER BY g.id").map_err(|error|error.to_string())?;
    let rows=statement.query_map([],|row| {
        let raw:String=row.get(2)?;
        let serials:Vec<String>=serde_json::from_str(&raw).map_err(|error|rusqlite::Error::FromSqlConversionFailure(2,rusqlite::types::Type::Text,Box::new(error)))?;
        let members=serials.into_iter().map(|serial|aliases.get(&serial).cloned().unwrap_or(serial)).collect();
        Ok(Group{id:row.get(0)?,name:row.get(1)?,members})
    }).map_err(|error|error.to_string())?;
    rows.collect::<Result<_,_>>().map_err(|error|error.to_string())
}

fn accounts(db:&rusqlite::Connection, serial:Option<String>)->Result<Value,String> {
    let mut stmt=db.prepare("SELECT username,device,platform,logined FROM account
        WHERE (?1 IS NULL OR device=?1) ORDER BY id").map_err(|error|error.to_string())?;
    let rows=stmt.query_map([serial],|row|Ok(json!({"username":row.get::<_,Option<String>>(0)?,
        "serial":row.get::<_,Option<String>>(1)?,"platform":row.get::<_,String>(2)?,"logined":row.get::<_,i64>(3)?==1})))
        .map_err(|error|error.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|error|error.to_string())?;
    Ok(json!({"count":rows.len(),"accounts":rows}))
}

async fn call(app: AppHandle, name: &str, args: Value) -> Result<Value, String> {
    match name {
        "create_custom_script" => approval::request_registration(app,args),
        "list_accounts" => {
            let serial=match &args["serial"] {
                Value::Null=>None,
                Value::String(value)=>Some(value.trim().to_owned()).filter(|value|!value.is_empty()),
                _=>return Err("serial must be a string".into()),
            };
            crate::materials::library(app,move |lib|accounts(&lib.db,serial)).await.map_err(|_|"Failed to read accounts".into())
        }
        "list_groups" => {
            let aliases=crate::warmup::assignment::device_aliases(&app).await;
            crate::materials::library(app, move |lib| {
                crate::warmup::queue::initialize(&lib.db)?;
                let rows=groups(&lib.db,&aliases)?.into_iter().map(|group|json!({"id":group.id,"name":group.name,"device_count":group.members.len()})).collect::<Vec<_>>();
                Ok(json!({"groups":rows}))
            }).await.map_err(|_|"Failed to read groups".into())
        }
        "device_screenshot" => {
            use base64::Engine;
            let serial=args["serial"].as_str().ok_or("serial is required")?;
            let target=crate::device_ops::developer_target(&app,serial).await.map_err(|error|format!("Failed to capture the screen: {error}"))?;
            let image=target.screenshot(&app).await.map_err(|error|format!("Failed to capture the screen: {error}"))?;
            Ok(json!({"media_type":"image/png","data_base64":base64::engine::general_purpose::STANDARD.encode(image)}))
        }
        "list_devices" => {
            let aliases=crate::warmup::assignment::device_aliases(&app).await;
            let serials = app.state::<OnlineDevices>().0.lock().await.clone();
            let names = app.state::<OnlineDevices>().1.lock().await.clone();
            crate::materials::library(app,move |lib| {
                crate::warmup::queue::initialize(&lib.db)?;
                let groups=groups(&lib.db,&aliases)?;
                let mut devices=Vec::new();
                let mut seen=HashSet::new();
                for transport in serials {
                    let serial=aliases.get(&transport).unwrap_or(&transport);
                    if !seen.insert(serial.clone()) {continue;}
                    let busy:bool=lib.db.query_row("SELECT EXISTS(SELECT 1 FROM profile_leases WHERE serial IN(?1,?2)
                        UNION ALL SELECT 1 FROM warmup_tasks t LEFT JOIN profile_task_devices p ON t.id=p.task
                        WHERE t.state IN ('running','cancelling') AND (t.serial IN(?1,?2) OR p.physical=?1))",
                        [serial,&transport],|row|row.get(0)).map_err(|e|e.to_string())?;
                    let membership=groups.iter().filter(|group|group.members.contains(serial)).map(|group|&group.name).collect::<Vec<_>>();
                    devices.push(json!({"serial":serial,"name":names.get(serial).or_else(||names.get(&transport)).unwrap_or(serial),"groups":membership,"online":true,"busy":busy}));
                }
                Ok(json!({"count":devices.len(),"devices":devices}))
            }).await
        }
        "get_script_schema" => script_schema(&args),
        "list_custom_scripts"=>{
            crate::materials::library(app,|lib|{
                let scripts=crate::warmup::hooks::list_scripts(&lib.db)?.into_iter()
                    .map(|script|json!({"id":script.id,"name":script.name,
                        "description":(!script.description.is_empty()).then_some(script.description),
                        "platform":script.platform,"command":script.command,"enabled":script.enabled}))
                    .collect::<Vec<_>>();
                Ok(json!({"count":scripts.len(),"scripts":scripts}))
            }).await.map_err(|error|format!("Failed to read custom scripts: {error}"))
        }
        "get_custom_script_guide"=>Ok(json!({"guide":concat!(
            "Saved scripts run on the Mac with the selected device's local session. ",
            "Read MATRIH_API_BASE and MATRIH_SESSION_ID, send x-session-id, and use MATRIH_SERIAL as the target serial. ",
            "GET /api/v1/rpc/hierarchy and GET /api/v1/rpc/screenshot take serial as a query field. ",
            "POST /api/v1/rpc/jsonrpc takes serial, method and params. ",
            "POST /api/v1/rpc/adb takes serial and args and depends on the user's ADB setting. ",
            "Use list_custom_scripts, then plan_tasks with script_name=custom_script and script_config={\"custom_script_id\": id}; create_tasks requests approval."
        )})),
        "list_tasks"=>{
            let text=|key:&str|args[key].as_str().map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned);
            let q=crate::tasks::external::Filters{serial:text("serial"),script_name:text("script_name"),status:args["status"].as_i64().map(|n|n as i32),..Default::default()};
            let limit=args["limit"].as_u64().or_else(||args["limit"].as_str()?.trim().parse::<u64>().ok()).unwrap_or(50).clamp(1,200) as i64;
            let offset=args["offset"].as_u64().unwrap_or(0).min(1000000) as i64;
            crate::tasks::external::list(app,q,Some((limit,offset))).await.map_err(|e|format!("Failed to read tasks: {e}"))
        }
        "get_activity_log"=>{
            let limit=args["limit"].as_u64().or_else(||args["limit"].as_str()?.trim().parse().ok()).unwrap_or(50).clamp(1,200) as i64;
            let page=crate::activity::get_activity_log_paged(app,None,None,None,1,limit).await.map_err(|e|format!("Failed to read the activity log: {e}"))?;
            Ok(json!({"count":page["data"].as_array().map_or(0,Vec::len),"entries":page["data"]}))
        }
        "get_task_log"=>{
            let id=args["task_id"].as_i64().or_else(||args["task_id"].as_str()?.trim().parse::<i64>().ok()).ok_or("task_id is required and must be a number")?;
            crate::tasks::external::mcp_log(app,id).await.map_err(|e|format!("Failed to read the task log: {e}"))
        }
        "retry_task"|"stop_task"=>{
            let id=args["task_id"].as_i64().or_else(||args["task_id"].as_str()?.trim().parse::<i64>().ok()).ok_or("task_id is required and must be a number")?;
            approval::request_task_action(app,id,if name=="retry_task" {"retry"} else {"stop"})
        }
        "plan_tasks" => {
            let mut args=args;
            if args.get("script_config").is_none(){args["script_config"]=json!({});}
            if args["platform"].as_str().unwrap_or("").trim().is_empty() && api::supported_platforms().len()>1{return Err("This build drives instagram and threads, so say which one this is for by passing platform.".into());}
            if !args["script_config"].is_object() || args.get("force").is_some() {
                return Err("Check the parameters of plan_tasks".into());
            }
            let args: api::Request = serde_json::from_value(args).map_err(|e| e.to_string())?;
            approval::plan(app, args).await
        }
        "get_approval" => {
            approval::status(
                &app,
                args["approval_id"].as_str().ok_or("We need approval_id")?,
            )
            .await
        }
        "create_tasks" => {
            let id = args["plan_id"].as_str().ok_or("We need plan_id")?.to_owned();
            approval::create(app, id)
        }
        _ => Err("Unknown action".into()),
    }
}

pub(crate) async fn dispatch(app: AppHandle, request: Value) -> Option<Value> {
    let id = request.get("id")?;
    let result = match request["method"].as_str() {
        Some("initialize") => json!({"protocolVersion": "2025-03-26","capabilities":{"tools":{}},
            "serverInfo":{"name":"Matrih+","version":env!("CARGO_PKG_VERSION")}}),
        Some("ping") => json!({}),
        Some("tools/list") => serde_json::from_str(SCHEMAS).ok()?,
        Some("tools/call") => {
            let params = &request["params"];
            if !params["name"].is_string(){return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Missing tool name"}}))}
            if params.get("arguments").is_some_and(|a|!a.is_object()){return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"arguments must be an object"}}))}
            match call(
                app,
                params["name"].as_str().unwrap_or(""),
                params["arguments"].clone(),
            )
            .await
            {
                Ok(value) => {
                    json!({"isError":false,"content":[{"type":"text","text":value.to_string()}]})
                }
                Err(message) => json!({"isError":true,"content":[{"type":"text","text":message}]}),
            }
        }
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
            )
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_projection_is_separate_from_rest_and_groups_deduplicate_transports() {
        let mut db=rusqlite::Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute_batch("CREATE TABLE device_groups(id INTEGER PRIMARY KEY,name TEXT);
            INSERT INTO device_groups VALUES (2,'one'),(3,'two'),(4,'empty');
            INSERT INTO warmup_plans VALUES(-3,'{\"devices\":[\"A\",\"wifi\"]}'),(-4,'{\"devices\":[\"A\"]}');
            INSERT INTO warmup_primary_groups VALUES('wifi',2);
            INSERT INTO account(username,pwd,email,platform,device,logined) VALUES
              ('owner','PRIVATE_FIXTURE','private@example.invalid','threads','A',1),('other','hidden','','instagram','B',2);").unwrap();
        let groups=groups(&db,&HashMap::from([("wifi".into(),"A".into())])).unwrap();
        assert_eq!(groups.iter().map(|group|group.members.len()).collect::<Vec<_>>(),vec![1,1,0]);
        assert_eq!(accounts(&db,Some("A".into())).unwrap(),json!({"count":1,"accounts":[{
            "username":"owner","serial":"A","platform":"threads","logined":true}]}));
        assert_eq!(accounts(&db,None).unwrap()["accounts"][1]["logined"],false);
        let catalog:Value=serde_json::from_str(SCHEMAS).unwrap();
        assert_eq!(catalog["tools"].as_array().unwrap().len(),16);
    }
}
