pub mod assignment;
pub(crate) mod close;
pub mod completion;
pub mod compose;
mod gesture;
mod hook_session;
pub(crate) use hook_session::session_adb_allowed;
pub mod hooks;
pub mod plans;
pub mod queue;
pub(crate) mod text;
pub(crate) mod threads;
use crate::adb;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::{sleep, timeout, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Warmups(Mutex<HashMap<String, (i64, CancellationToken)>>);

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    #[default]
    Instagram,
    Threads,
}

impl Platform {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Instagram => "instagram",
            Self::Threads => "threads",
        }
    }
    pub(crate) fn package(self) -> &'static str {
        match self {
            Self::Instagram => "com.instagram.android",
            Self::Threads => "com.instagram.barcelona",
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
pub struct Settings {
    #[serde(default)]
    platform: Platform,
    #[serde(default)]
    repost_probable: u64,
    #[serde(default = "default_package")]
    package: String,
    #[serde(default)]
    expand_clone_packages: bool,
    #[serde(default)]
    username: Option<String>,
    #[serde(default, rename = "_source", skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default)]
    enable_multi_account: bool,
    #[serde(default)]
    official_packages: Option<Vec<String>>,
    #[serde(default)]
    clone_package_prefix: String,
    #[serde(default)]
    min_interval: u64,
    #[serde(default)]
    initial_delay_min: u64,
    #[serde(default)]
    initial_delay_max: u64,
    #[serde(default)]
    max_interval: u64,
    #[serde(default)]
    switch_account_method: String,
    #[serde(default)]
    rotate_proxy: bool,
    #[serde(default)]
    before_task_custom_script_id: Option<i64>,
    #[serde(default)]
    before_task_wait_secs: u64,
    #[serde(default)]
    before_task_continue_on_error: bool,
    #[serde(default)]
    dialog_wait_time: u64,
    #[serde(default)]
    language: String,
    #[serde(default, deserialize_with = "close_preference")]
    close_app: Option<bool>,
    #[serde(skip)]
    trial_only: bool,
    view_min: u64,
    view_max: u64,
    minutes_min: f64,
    minutes_max: f64,
    like: u64,
    follow: u64,
    save: u64,
    comment: u64,
    #[serde(default)]
    generate_by_chatgpt: bool,
    #[serde(default)]
    chatgpt_settings: completion::Config,
    messages: String,
    sequential: bool,
    emoji: bool,
    reply: bool,
    browse: String,
    topic: String,
    start_at: Option<u64>,
}

fn default_package() -> String {
    "com.instagram.android".into()
}

fn close_preference<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<bool>, D::Error> {
    let value = Value::deserialize(input)?;
    Ok(Some(value != Value::Bool(false)))
}

impl Settings {
    fn validate(&self) -> Result<(), String> {
        if self.package.is_empty()
            || !self.package.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
            || self.min_interval > self.max_interval
            || self.max_interval > 1440
            || self.dialog_wait_time > 300
            || !(10..=180).contains(&self.view_min)
            || !(10..=180).contains(&self.view_max)
            || (self.platform == Platform::Instagram && self.view_max < self.view_min)
            || !(5.0..=60.0).contains(&self.minutes_min)
            || !(self.minutes_min..=60.0).contains(&self.minutes_max)
            || self.repost_probable > 100
            || self.like > 100
            || self.follow > 100
            || self.save > 100
            || self.comment > 100
            || (self.platform == Platform::Instagram
                && !matches!(self.browse.as_str(), "for_you" | "following" | "search"))
            || (self.platform != Platform::Threads
                && (self.messages.lines().any(|line| line.len() > 4000) || self.topic.len() > 4000))
        {
            return Err("Check the intervals and probabilities".into());
        }
        Ok(())
    }
}
pub(crate) fn choose(low: u64, high: u64) -> u64 {
    low + (uuid::Uuid::new_v4().as_u128() % u128::from(high - low + 1)) as u64
}
fn sample_duration(min: u64, max: u64) -> u64 {
    sample_with(min, max, rand::random)
}

fn sample_with(min: u64, max: u64, mut draw: impl FnMut() -> u64) -> u64 {
    if min >= max {
        return min;
    }
    let range = max - min;
    let zone = (range << range.leading_zeros()).wrapping_sub(1);
    loop {
        let product = u128::from(draw()) * u128::from(range);
        if product as u64 <= zone {
            return min + (product >> 64) as u64;
        }
    }
}

async fn rpc(port: u16, args: Value) -> Result<Value, String> {
    let limit = if args["step"] == "startup_dialogs" {
        150
    } else if args["action"] == "warmup_switch" {
        90
    } else if args["action"] == "warmup_interact" {
        20
    } else if matches!(
        args["step"].as_str(),
        Some(
            "search_result"
                | "search_image"
                | "for_you"
                | "startup_dialogs"
                | "home_language"
                | "search_button"
                | "comment_text"
                | "comment_text_exact"
                | "search_text"
                | "reply"
                | "search_label"
        )
    ) {
        20
    } else {
        6
    };
    rpc_with_timeout(port, args, limit).await
}
pub(crate) async fn rpc_with_timeout(port: u16, args: Value, limit: u64) -> Result<Value, String> {
    rpc_response(port,args,Some(limit)).await
}
const AGENT_CONNECTION_LOST: &str = "Lost contact with the Android agent. Check the phone connection.";

pub(crate) async fn rpc_response(port:u16,args:Value,limit:Option<u64>)->Result<Value,String>{
    let jsonrpc = args.get("jsonrpc").is_some();
    let warmup = !jsonrpc && args["action"].as_str().is_some_and(|op| op.starts_with("warmup_"));
    let method = args["method"].as_str().unwrap_or("").to_owned();
    let publication=match args["action"].as_str(){
        Some("threads_publish_guarded")=>Some(if args["draft"]==true{"draft saved"}else{"post submitted"}),
        Some("instagram_publish_guarded")=>match args["step"].as_str(){
            Some("share"|"reel_share")=>Some("upload_started"),
            Some("story_share")=>Some("tapped"),
            Some("reel_schedule"|"reel_schedule_controls")=>Some("schedule_submitted"),
            _=>None,
        },_=>None,
    };
    let request = format!("{args}\n");
    for attempt in 0..2 {
        let read = async {
            let mut conn = TcpStream::connect(("127.0.0.1", port)).await?;
            conn.write_all(request.as_bytes()).await?;
            let (rx, mut tx) = conn.split();
            let mut reader = BufReader::new(rx);
            let mut frame=Vec::new();
            loop {
                let remaining=16384usize.saturating_sub(frame.len());
                let bytes = (&mut reader).take(remaining as u64).read_until(b'\n', &mut frame).await?;
                if warmup && bytes < remaining && !frame.ends_with(b"\n") {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                let line=String::from_utf8(std::mem::take(&mut frame))
                    .map_err(|e|std::io::Error::new(std::io::ErrorKind::InvalidData,e))?;
                if line.trim()==r#"{"event":"publication_confirmation"}"# {
                    if !matches!(args["step"].as_str(),Some("share"|"reel_share"|"reel_schedule"|"reel_schedule_controls")){return Err(std::io::Error::other("Confirmation outside the editor"));}
                    crate::feed::delivery::confirmation().await.map_err(std::io::Error::other)?;
                    tx.write_all(b"permit\n").await?;
                    continue;
                }
                if line.trim()==r#"{"event":"draft_permit"}"# {
                    if publication!=Some("draft saved"){return Err(std::io::Error::other("Permission beyond draft preservation"));}
                    crate::feed::delivery::permit_draft().await.map_err(std::io::Error::other)?;
                    tx.write_all(b"permit\n").await?;
                    continue;
                }
                if line.trim()==r#"{"event":"publication_permit"}"# {
                    if publication.is_none() || publication==Some("draft saved"){return Err(std::io::Error::other("Permission outside the sending step"));}
                    crate::feed::delivery::permit().await.map_err(std::io::Error::other)?;
                    tx.write_all(b"permit\n").await?;
                    continue;
                }
                if args["reel"]==true || args["step"].as_str().is_some_and(|step| step.starts_with("reel_")) {
                    let event=serde_json::from_str::<Value>(&line).unwrap_or_default();
                    match event["event"].as_str() {
                        Some("reel_schedule_log")=>{
                            let shown:Vec<String>=serde_json::from_value(event["shown"].clone()).unwrap_or_default();
                            let requested=event["requested"].as_str().unwrap_or_default();
                            log::info!("[post] 📅 Schedule sheet now shows {shown:?} (requested {requested})");
                            tx.write_all(b"ok\n").await?;
                            continue;
                        }
                        Some("reel_set_clock_text") if matches!(args["step"].as_str(),Some("reel_schedule"|"reel_schedule_controls"))=>{
                            use base64::Engine;
                            let digits=event["digits"].as_str().unwrap_or("");
                            let serial=args["serial"].as_str().unwrap_or("");
                            let result=if !serial.is_empty() && (1..=2).contains(&digits.len()) && digits.bytes().all(|c|c.is_ascii_digit()){
                                let encoded=base64::engine::general_purpose::STANDARD.encode(digits);
                                adb::run_as_user(Some(serial),&["shell","am","broadcast","-a","ADB_SET_TEXT","--es","text",&encoded],None).await
                            }else{Err("Incorrect time input command".into())};
                            let reply=match result{
                                Ok(_)=>json!({"ok":true}),
                                Err(error)=>json!({"ok":false,"error":if error.is_empty(){"adb exec failed"}else{&error}}),
                            };
                            tx.write_all(format!("{reply}\n").as_bytes()).await?;
                            continue;
                        }
                        Some("reel_host_date") => {
                            let date=tokio::process::Command::new("/bin/date").arg("+%Y-%m-%d").output().await?;
                            tx.write_all(&date.stdout).await?;
                            continue;
                        }
                        Some("reel_editor_swipe") => {
                            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)?;
                            let swipe=gesture::with_ratio(event["width"].as_i64().unwrap_or(1080) as i32,
                                event["height"].as_i64().unwrap_or(1920) as i32, now.as_millis() as u64,
                                rand::random::<u32>() >> 8, event["ratio"].as_f64().unwrap_or(0.6) as f32, event["down"]==true);
                            let response=json!({"points":swipe.points,"steps":swipe.steps,"pause_ms":swipe.pause_ms});
                            tx.write_all(format!("{response}\n").as_bytes()).await?;
                            continue;
                        }
                        _ => {}
                    }
                }
                if line.trim() == r#"{"event":"typing_version"}"# && args["live_work_user"] == true {
                    let mut fast=false;
                    for attempt in 0..2 {
                        let request = json!({"jsonrpc":"2.0","id":"typing-version","method":"fastInputApiVersion","params":[]});
                        let exchange=async {
                            tx.write_all(format!("{request}\n").as_bytes()).await?;
                            (&mut reader).take(16384).read_until(b'\n',&mut frame).await?;
                            let reply=serde_json::from_slice::<Value>(&frame).unwrap_or(Value::Null);
                            frame.clear();
                            Ok::<_,std::io::Error>(reply)
                        };
                        let Ok(Ok(reply))=timeout(Duration::from_secs(3),exchange).await else {break};
                        if let Some(error)=reply.get("error") {
                            if attempt==0 && error["code"] == -32700 { continue; }
                        } else {
                            fast=reply["result"].as_str().is_some_and(|v|v.starts_with("fast_input_v2"));
                        }
                        break;
                    }
                    tx.write_all(if fast {b"1\n"}else{b"0\n"}).await?;
                    continue;
                }
                // A version reply can arrive after its three-second deadline.
                if args["live_work_user"] == true && serde_json::from_str::<Value>(&line).is_ok_and(|v|v["id"]=="typing-version") {continue;}
                if line.trim() != r#"{"event":"work_profile_user"}"# || !args["live_work_user"].as_bool().unwrap_or(false) {
                    return Ok::<_,std::io::Error>(line);
                }
                let user = crate::task_settings::current_host_user(None).await.map_err(std::io::Error::other)?;
                tx.write_all(format!("{}\n",user.as_deref().unwrap_or("0")).as_bytes()).await?;
            }
        };
        let response=match limit {
            Some(seconds)=>timeout(Duration::from_secs(seconds),read).await.map_err(|_| if warmup { AGENT_CONNECTION_LOST } else { "The agent didn't respond" })?,
            None=>read.await,
        }.map_err(|error| {
            use std::io::ErrorKind::*;
            if warmup && matches!(error.kind(), ConnectionRefused | ConnectionAborted | ConnectionReset | NotConnected | BrokenPipe | UnexpectedEof | TimedOut) {
                log::debug!("Warmup Android agent connection: {error}");
                AGENT_CONNECTION_LOST.to_owned()
            } else {
                error.to_string()
            }
        })?;
        if jsonrpc && response.trim().is_empty() {
            return Ok(Value::Null);
        }
        let data: Value =
            serde_json::from_str(&response).map_err(|_| "Incorrect response of the agent")?;
        if jsonrpc {
            if let Some(error) = data.get("error") {
                if attempt == 0 && error["code"] == -32700 {
                    continue;
                }
                return Err(format!("Error to jsonrpc: http://localhost:{port}/jsonrpc/0 method: {method} error: {error}"));
            }
            return Ok(data["result"].clone());
        }
        if let Some(error) = data["error"].as_str() {
            return Err(error.to_owned());
        }
        if let Some(expected)=publication{
            if data["result"].as_str()==Some(expected){crate::feed::delivery::acknowledge().await?;}
            else if !(args["step"]=="reel_schedule" && data["result"].as_str().is_some_and(|s|s.starts_with("ocr:"))){
                return Err("Response to dispatch not confirmed".into());
            }
        }
        return data
            .get("result")
            .cloned()
            .ok_or_else(|| "The agent didn't return the result".into());
    }
    unreachable!()
}
fn update(app: &AppHandle, serial: &str, message: &str) {
    let _ = app.emit(
        "warmup_progress",
        json!({"serial":serial,"message":message}),
    );
}
async fn step(port: u16, name: &str, value: &str) -> Result<Value, String> {
    rpc(
        port,
        json!({"action":"warmup_step","step":name,"value":value}),
    )
    .await
}
async fn await_step(port: u16, name: &str, value: &str, attempts: usize) -> Result<bool, String> {
    for n in 0..attempts {
        if n > 0 || name == "saved" {
            sleep(Duration::from_millis(
                if matches!(name, "saved" | "save_menu") {
                    500
                } else {
                    350
                },
            ))
            .await;
        }
        if step(port, name, value).await? == true {
            return Ok(true);
        }
    }
    Ok(false)
}
async fn save_post(port: u16) -> Result<&'static str, String> {
    let direct = step(port, "save", "").await?;
    if direct == "saved" {
        return Ok("It's already saved");
    }
    if direct == "verify" {
        return Ok(if await_step(port, "saved", "", 6).await? {
            "Saved"
        } else {
            "Conservation status unchanged"
        });
    }
    if step(port, "save_more", "").await? == true {
        let mut selected = Value::Null;
        for _ in 0..6 {
            sleep(Duration::from_millis(500)).await;
            selected = step(port, "save_menu", "").await?;
            if selected == "already" || selected == "saved" {
                break;
            }
        }
        if selected == "saved" {
            sleep(Duration::from_secs(3)).await;
        }
        if step(port, "menu_closed", "").await? != true {
            step(port, "menu_close", "").await?;
            if !await_step(port, "menu_closed", "", 4).await? {
                return Err("Conservation menu remains open".into());
            }
        }
        Ok(if selected == "already" {
            "It's already saved"
        } else if selected == "saved" {
            "Saved"
        } else {
            "Conservation point not available"
        })
    } else {
        Ok("The save button is not available")
    }
}
async fn comment_post(port: u16, text: &str, reply: bool, local: bool) -> Result<bool, String> {
    if step(port, "comments_open", "").await? != true {
        if local {
            let _ = step(port, "clear_cache", "").await;
        }
        return Ok(true);
    }
    if reply {
        sleep(Duration::from_secs(5)).await;
    }
    let editor = if local {
        "comment_text"
    } else {
        "comment_text_exact"
    };
    let replying = reply
        && (step(port, "reply", "").await? == true)
        && (step(port, editor, text).await? == true);
    if !replying && !(step(port, editor, text).await? == true) {
        if local {
            step(port, "back", "").await?;
            let _ = step(port, "clear_cache", "").await;
        }
        return Ok(true);
    }
    sleep(Duration::from_secs(2)).await;
    if step(port, "comment_post", text).await? == true {
        crate::activity::warmup("comment",Some(json!({"comment":text}))).await;
    } else {
        step(port, "back", "").await?;
        step(port, "back", "").await?;
    }
    sleep(Duration::from_secs(3)).await;
    if !replying {
        step(port, "back", "").await?;
        step(port, "back", "").await?;
    }
    if local {
        let _ = step(port, "clear_cache", "").await;
    }
    Ok(true)
}
fn expand_choices(input: &str) -> String {
    let mut output = input.to_owned();
    while let Some(start) = output.find('{') {
        let Some(relative_end) = output[start + 1..].find('}') else {
            break;
        };
        let end = start + 1 + relative_end;
        let options: Vec<_> = output[start + 1..end].split('|').collect();
        let chosen = options[choose(0, options.len() as u64 - 1) as usize].to_owned();
        output.replace_range(start..=end, &chosen);
    }
    output
}
async fn search_feed(serial: &str, port: u16, topic: &str) -> Result<bool, String> {
    if !await_step(port, "search_tab", "", 5).await?
        || !await_step(port, "search_text", topic, 5).await?
    {
        return Ok(false);
    }
    if step(port, "search_submit", topic).await? != true {
        return Ok(false);
    }
    sleep(Duration::from_secs(5)).await;
    if step(port, "search_button", "5000").await? != true
        && step(port, "search_label", "3000").await? != true
    {
        swipe(serial, port, false).await?;
    }
    sleep(Duration::from_secs(3)).await;
    if step(port, "search_button", "10000").await? == true {
        sleep(Duration::from_secs(5)).await;
        return Ok(step(port, "search_result", "").await? == true);
    }
    if step(port, "search_image", "image_preview").await? == true {
        return Ok(true);
    }
    Ok(step(port, "search_image", "image_button").await? == true)
}
async fn navigate(serial: &str, port: u16, settings: &Settings) -> Result<&'static str, String> {
    let topics: Vec<_> = settings
        .topic
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let topic = if topics.is_empty() {
        String::new()
    } else {
        expand_choices(topics[choose(0, topics.len() as u64 - 1) as usize])
    };
    if settings.browse == "search" && !topic.is_empty() {
        if search_feed(serial, port, &topic).await? {
            return Ok("Opened the first element of the search");
        }
        return Err("I couldn't open the search result".into());
    }
    if step(port, "for_you", "").await? != true {
        return Err("Failed to open the Reels tab".into());
    }
    if settings.browse == "following" {
        if step(port, "reels_title", "").await? == true {
            sleep(Duration::from_secs(2)).await;
            if step(port, "following", "").await? == true {
                return Ok("Click Follow Feed Item");
            }
        }
        return Ok("Follow Switch Unavailable, View Reels");
    }
    Ok("Reels tab open")
}
async fn startup_dialogs(serial: &str, port: u16, trial: bool) -> Result<(), String> {
    let mut request = json!({"action":"warmup_step","step":"startup_dialogs","value":if trial {"trial"} else {""}});
    loop {
        let result = rpc(port, request.clone()).await?;
        let Some(next) = result["mandatoryScroll"].as_u64() else {
            return Ok(());
        };
        let outer = result["outerAttempt"].as_u64().unwrap_or(0);
        let previous = request["outerAttempt"].as_u64().unwrap_or(0);
        if trial
            || next == 0
            || next > 8
            || outer >= 12
            || outer < previous
            || (outer == previous && next <= request["resumeMandatory"].as_u64().unwrap_or(0))
        {
            return Err("Incorrect step of scrolling the consent page".into());
        }
        swipe_ratio(serial, port, false, 0.4, false).await?;
        sleep(Duration::from_secs(1)).await;
        request["resumeMandatory"] = json!(next);
        request["outerAttempt"] = result["outerAttempt"].clone();
    }
}
async fn switch_account(serial: &str, port: u16, user: &str, method: &str) -> Result<bool, String> {
    let phase = |name: &str| {
        rpc(
            port,
            json!({"action":"warmup_switch","phase":name,"username":user}),
        )
    };
    if phase("verify").await? == true {
        return Ok(phase("home").await? == true);
    }
    let routes = if method == "settings" {
        ["settings", "profile"]
    } else {
        ["profile", "settings"]
    };
    for route in routes {
        if phase(route).await? != true {
            continue;
        }
        sleep(Duration::from_secs(2)).await;
        let mut selected = phase("select").await? == true;
        if !selected && route == "settings" {
            for _ in 0..8 {
                swipe_ratio(serial, port, false, 0.5, false).await?;
                sleep(Duration::from_secs(1)).await;
                if phase("select").await? == true {
                    selected = true;
                    break;
                }
            }
        } else if !selected {
            if phase("count").await?.as_u64().unwrap_or(0) >= 5 {
                swipe_ratio(serial, port, false, 0.5, false).await?;
                sleep(Duration::from_secs(2)).await;
                selected = phase("select").await? == true;
            }
            if !selected {
                swipe_ratio(serial, port, false, 0.6, false).await?;
                selected = phase("select").await? == true;
            }
        }
        if selected {
            sleep(Duration::from_secs(3)).await;
            if phase("sheet_open").await.unwrap_or(Value::Bool(false)) == true {
                step(port, "back", "").await?;
                sleep(Duration::from_secs(1)).await;
                if phase("sheet_open").await.unwrap_or(Value::Bool(false)) == true {
                    let _ = phase("dismiss").await;
                    sleep(Duration::from_secs(1)).await;
                }
            }
            if phase("open_after_switch").await? != true {
                startup_dialogs(serial, port, false).await?;
                if phase("open_after_switch").await? != true {
                    return Ok(false);
                }
            }
            swipe_ratio(serial, port, false, 0.6, true).await?;
            sleep(Duration::from_secs(3)).await;
            if phase("check_name").await? != true {
                startup_dialogs(serial, port, false).await?;
                if phase("check_name").await? != true {
                    return Ok(false);
                }
            }
            return Ok(phase("home").await? == true);
        }
        step(port, "back", "").await?;
    }
    Ok(false)
}
pub(crate) async fn prepare_instagram(serial: &str, port: u16, package: &str, dialog_wait_time: u64,
    language: &str, username: Option<&str>, switch_method: &str, trial_only: bool) -> Result<(), String> {
    prepare_instagram_for_user(serial,port,package,dialog_wait_time,language,username,switch_method,trial_only,None).await
}
pub(crate) async fn prepare_instagram_for_user(serial: &str, port: u16, package: &str, dialog_wait_time: u64,
    language: &str, username: Option<&str>, switch_method: &str, trial_only: bool,work_user:Option<&str>) -> Result<(), String> {
    if !trial_only {
        rpc(
            port,
            json!({"action":"warmup_config", "package":package}),
        )
        .await?;
    }
    let activity = rpc(port, json!({"action":"warmup_activity"})).await?;
    if !activity
        .as_str()
        .unwrap_or("")
        .starts_with(&format!("{}/", package))
    {
        if trial_only {
            return Err(
                "Test stopped: Instagram is not open in the foreground".into(),
            );
        }
        let launch = adb::run_as_user(Some(serial),&[
                "shell",
                "am",
                "start",
                "-n",
                &format!(
                    "{}/com.instagram.mainactivity.LauncherActivity",
                    package
                ),
            ],work_user)
        .await?;
        if launch.contains("Error") || launch.contains("Exception") {
            return Err("Instagram hasn't opened".into());
        }
    }
    {
        sleep(Duration::from_secs(dialog_wait_time)).await;
        startup_dialogs(serial, port, trial_only).await?;
        sleep(Duration::from_secs(5)).await;
        let mut home = rpc(port, json!({"action":"warmup_activity"})).await?;
        for attempt in 0..=1 {
            let activity = home.as_str().unwrap_or("");
            if [
                "/.activity.MainTabActivity",
                "/com.instagram.mainactivity.MainActivity",
                "/com.instagram.mainactivity.InstagramMainActivity",
            ]
            .iter()
            .any(|suffix| activity.strip_prefix(package) == Some(*suffix))
            {
                break;
            }
            if activity.contains("ChallengeActivity") {
                return Err("instagram challenge required".into());
            }
            if activity.contains("ModalActivity")
                || activity.contains("BloksSignedOutFragmentActivity")
            {
                return Err("The account is out of Instagram".into());
            }
            if trial_only || attempt == 1 {
                return Err("An open main Instagram Activity is required to view".into());
            }
            step(port, "back", "").await?;
            home = rpc(port, json!({"action":"warmup_activity"})).await?;
        }
        for series in 0..3 {
            match step(port, "home_language", language).await {
                Ok(Value::Bool(true)) => break,
                Err(error) if error == AGENT_CONNECTION_LOST => return Err(error),
                _ => {}
            }
            if trial_only || series == 2 {
                return Err("Unable to determine the language of the main screen of Instagram".into());
            }
            if series == 0 {
                let _ = adb::run(Some(serial), &["shell", "cmd", "statusbar", "collapse"]).await;
                adb::run(Some(serial), &["shell", "input", "keyevent", "4"]).await?;
                sleep(Duration::from_secs(2)).await;
            } else {
                adb::run_as_user(Some(serial),&["shell", "am", "force-stop", package],work_user)
                .await?;
                sleep(Duration::from_secs(2)).await;
                adb::run_as_user(Some(serial),&[
                        "shell",
                        "am",
                        "start",
                        "-n",
                        &format!(
                            "{}/com.instagram.mainactivity.LauncherActivity",
                            package
                        ),
                    ],work_user)
                .await?;
                sleep(Duration::from_secs(8)).await;
            }
            startup_dialogs(serial, port, false).await?;
        }
    }
    if let Some(username) = username
        .filter(|s| !s.trim().is_empty())
    {
        if !switch_account(serial, port, username, switch_method).await? {
            return Err(format!("I couldn't confirm the account. {username}"));
        }
    }
    Ok(())
}
async fn run_session(
    mut report: impl FnMut(&str),
    serial: &str,
    port: u16,
    settings: &Settings,
) -> Result<(), String> {
    if settings.platform == Platform::Threads {
        return threads::run(serial, port, settings, report).await;
    }
    prepare_instagram(serial, port, &settings.package, settings.dialog_wait_time,
        &settings.language, settings.username.as_deref(), &settings.switch_account_method, settings.trial_only).await?;
    let source = navigate(serial, port, settings).await?;
    let deadline = Instant::now()
        + Duration::from_secs(sample_duration(
            (settings.minutes_min * 60.0).round() as u64,
            (settings.minutes_max * 60.0).round() as u64,
        ));
    report(source);
    watch_feed(serial, port, settings, deadline, report).await
}
async fn swipe(serial: &str, port: u16, trial_only: bool) -> Result<(), String> {
    swipe_ratio(serial, port, trial_only, 0.6, false).await
}
pub(crate) async fn swipe_profile_settings(serial: &str, port: u16) -> Result<(), String> {
    let size = rpc(port, json!({"action":"warmup_size"})).await.unwrap_or(Value::Null);
    let dimension = |index: usize, fallback| size[index].as_i64().and_then(|value| i32::try_from(value).ok())
        .filter(|value| *value > 0).unwrap_or(fallback);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?;
    let gesture = gesture::profile_settings_swipe(dimension(0,1080),dimension(1,1920),now.as_millis() as u64);
    match rpc(port,json!({"action":"warmup_swipe","points":gesture.points,"steps":gesture.steps})).await {
        Ok(_) => Ok(()),
        Err(_) => {
            let start=gesture.points[0];
            let end=gesture.points.last().unwrap();
            let input=format!("input swipe {} {} {} {} {}",start[0],start[1],end[0],end[1],(gesture.steps*20).clamp(200,1000));
            adb::run(Some(serial),&["shell",&input]).await.map(|_|())
        }
    }
}
async fn swipe_ratio(
    serial: &str,
    port: u16,
    trial_only: bool,
    base: f32,
    down: bool,
) -> Result<(), String> {
    let ratio_draw = rand::random::<u32>() >> 8;
    let size = match rpc(port, json!({"action":"warmup_size"})).await {
        Ok(size) => size,
        Err(error) if error == AGENT_CONNECTION_LOST => return Err(error),
        Err(_) => Value::Null,
    };
    let dimension = |i: usize| size[i].as_i64().and_then(|n| i32::try_from(n).ok());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let gesture::Gesture {
        points,
        steps,
        pause_ms,
    } = gesture::with_ratio(
        dimension(0).unwrap_or(1080),
        dimension(1).unwrap_or(1920),
        now.as_millis() as u64,
        ratio_draw,
        base,
        down,
    );
    if trial_only && step(port, "is_reel_trial", "").await? != true {
        return Err("Test stopped: Reels screen not confirmed".into());
    }
    if let Err(error) = rpc(
        port,
        json!({"action":"warmup_swipe","points":points,"steps":steps,"reelsOnly":trial_only}),
    )
    .await
    {
        if error == AGENT_CONNECTION_LOST || (trial_only && error.starts_with("Test stopped")) {
            return Err(error);
        }
        if trial_only && step(port, "is_reel_trial", "").await? != true {
            return Err("Test stopped before the fallback swipe".into());
        }
        let start = points[0];
        let end = points.last().unwrap();
        let duration = (steps * 20).clamp(200, 1000);
        let input = format!(
            "input swipe {} {} {} {} {}",
            start[0], start[1], end[0], end[1], duration
        );
        let command = if trial_only {
            format!("a=$(dumpsys activity activities | grep -m1 -E 'mResumedActivity|topResumedActivity|ResumedActivity:'); case \"$a\" in *com.instagram.android/*MainActivity*|*com.instagram.android/*ClipsViewerActivity*|*com.instagram.android/*MainTabActivity*) {input} ;; *) exit 1 ;; esac")
        } else {
            input
        };
        adb::run(Some(serial), &["shell", &command]).await?;
    }
    sleep(Duration::from_millis(pause_ms)).await;
    Ok(())
}
async fn handle_item(
    port: u16,
    settings: &Settings,
    messages: &[&str],
    cursor: &mut usize,
    local: bool,
    mut report: impl FnMut(&str),
) -> Result<(), String> {
    if settings.like == 0 && settings.follow == 0 && settings.save == 0 && settings.comment == 0 {
        return Ok(());
    }
    for (field, label, probability) in [
        ("like", "Likes", settings.like),
        ("follow", "Follow", settings.follow),
    ] {
        if probability == 0 || choose(0, 99) >= probability {
            continue;
        }
        let result=rpc(port,json!({"action":"warmup_interact","like":field=="like","follow":field=="follow","fresh":!local})).await?;
        if result[field] == true { crate::activity::warmup(field, None).await; }
        report(&format!(
            "{label}: {}",
            if result[field] == true {
                "team accepted"
            } else {
                "button off"
            }
        ));
    }
    {
        if settings.save > 0 && choose(0, 99) < settings.save {
            match save_post(port).await {
                Ok(message) => report(message),
                Err(e)
                    if [
                        AGENT_CONNECTION_LOST,
                        "agent_unavailable",
                        "connection closed before message completed",
                        "operation timed out",
                        "channel closed",
                        "connection reset",
                        "broken pipe",
                        "The agent didn't respond",
                    ]
                    .iter()
                    .any(|marker| e.to_lowercase().contains(&marker.to_lowercase())) =>
                {
                    return Err(e)
                }
                Err(e) => report(&e),
            }
        }
        if settings.comment > 0 && choose(0, 99) < settings.comment {
            let generated;
            let lines = if settings.generate_by_chatgpt {
                let caption = if local {
                    step(port, "caption", "").await.unwrap_or(Value::Null)
                } else {
                    step(port, "caption", "fresh").await?
                };
                generated = completion::generate(
                    &settings.chatgpt_settings,
                    caption.as_str().unwrap_or(""),
                )
                .await?;
                text::lines(&generated)
            } else {
                messages.to_vec()
            };
            if lines.is_empty() {
                return Ok(());
            }
            let index = if settings.sequential {
                *cursor % lines.len()
            } else {
                choose(0, lines.len() as u64 - 1) as usize
            };
            let mut text = lines[index].to_owned();
            if text.trim().is_empty() {
                return Ok(());
            }
            if settings.emoji {
                text = text::with_emoji(&text);
            }
            let sent = comment_post(port, &text, settings.reply, local).await?;

            report(if sent {
                "Processing of the comment completed"
            } else {
                "Comment omitted"
            });
        }
    }
    Ok(())
}
async fn hierarchy(port: u16, operation: &str, marker: &str, fresh: bool) -> Result<bool, String> {
    rpc(
        port,
        json!({"action":"warmup_hierarchy","operation":operation,"marker":marker,"fresh":fresh}),
    )
    .await?
    .as_bool()
    .ok_or_else(|| "Incorrect answer when reading the hierarchy".to_string())
}

async fn process_reel(
    port: u16,
    settings: &Settings,
    messages: &[&str],
    cursor: &mut usize,
    number: usize,
    mut report: impl FnMut(&str),
) -> Result<(), String> {
    let available = hierarchy(port, "available", "", false).await?;
    let mut local = false;
    if available {
        let delay = sample_duration(settings.view_min, settings.view_max);
        crate::activity::warmup("browse_video",Some(json!({"duration":delay}))).await;
        report(&format!("Viewing {number} · {delay} sec."));
        sleep(Duration::from_secs(delay.saturating_sub(3))).await;
        local = hierarchy(port, "snapshot", "", false).await?;
    }
    if !local {
        let delay = sample_duration(settings.view_min, settings.view_max);
        crate::activity::warmup("browse_video",Some(json!({"duration":delay}))).await;
        report(&format!("Backup viewing {number} · {delay} sec."));
        sleep(Duration::from_secs(delay)).await;
    }
    let skipped = hierarchy(port, "match", "sponsored", !local).await?
        || hierarchy(port, "match", "liked", !local).await?;
    if !skipped {
        handle_item(port, settings, messages, cursor, local, &mut report).await?;
    }
    if local {
        hierarchy(port, "clear", "", false).await?;
    }
    if !skipped {
        let checked = step(
            port,
            "check_screen",
            if settings.trial_only { "trial" } else { "" },
        )
        .await;
        if settings.trial_only {
            if checked != Ok(Value::Bool(true)) {
                return Err("Test stopped: Reels activity not confirmed".into());
            }
        } else {
            checked?;
        }
    }
    Ok(())
}
fn count_before_deadline(seen: &mut usize, now: Instant, deadline: Instant) -> bool {
    if now >= deadline {
        return false;
    }
    *seen += 1;
    true
}
async fn watch_feed(
    serial: &str,
    port: u16,
    settings: &Settings,
    deadline: Instant,
    mut report: impl FnMut(&str),
) -> Result<(), String> {
    let messages = text::lines(&settings.messages);
    let mut seen = 0;
    loop {
        swipe(serial, port, settings.trial_only).await?;
        crate::activity::warmup("swipe",None).await;
        report("Swipe done");
        let mut cursor = seen;
        let item = process_reel(
            port,
            settings,
            &messages,
            &mut cursor,
            seen + 1,
            &mut report,
        )
        .await;
        if let Err(error) = item {
            if error == AGENT_CONNECTION_LOST || (settings.trial_only && error.starts_with("Test stopped"))
            {
                return Err(error);
            }
            report(&format!("Clip error {}: {error}", seen + 1));
        }
        if !count_before_deadline(&mut seen, Instant::now(), deadline) {
            report(&format!("Counter: {seen}"));
            return Ok(());
        }
        sleep(Duration::from_secs(3)).await;
    }
}
async fn execute(
    app: &AppHandle,
    task_id: i64,
    serial: &str,
    settings: &Settings,
    stop: &CancellationToken,
) -> Result<(), String> {
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let db =
        rusqlite::Connection::open(root.join("materials.sqlite3")).map_err(|e| e.to_string())?;
    db.busy_timeout(Duration::from_secs(15))
        .map_err(|e| e.to_string())?;
    let log_db = Mutex::new(db);
    let key=crate::activity::session_key()?;
    let report = |message: &str| {
        match crate::activity::task_message(&log_db.lock().unwrap(),task_id,&key,message) {
            Ok(0)=>(),
            Ok(_)=>update(app,serial,message),
            Err(error)=>log::warn!("Error of logging task {task_id}: {error}"),
        }
    };
    if let Some(start) = settings.start_at {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        if start > now {
            report("Waiting for the appointed time");
            tokio::select! {_=stop.cancelled()=>return Ok(()),_=sleep(Duration::from_secs(start-now))=>{}}
        }
    }
    if settings.rotate_proxy {
        tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            result = crate::feed::rotation::before(app, serial, settings.username.as_deref()) => result?,
        }
    }
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Ok(());
        }
        adb::install_companion(app, serial, agent).await?;
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    adb::start_phone_agent(serial).await?;
    if stop.is_cancelled() {
        return Ok(());
    }
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "Incorrect agent port")?;
    let close_app = settings.close_app.unwrap_or(true);
    let mut exit_target = None;
    let session = async {
        // An already-running instrumentation may still execute its old DEX after an APK update.
        if rpc(port, json!({"action":"warmup_activity"})).await == Err("Unknown action".into()) {
            let _ = rpc(port, json!({"action":"stop"})).await;
            for _ in 0..24 {
                if rpc(port, json!({"action":"ping"})).await.is_err() {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
            adb::start_phone_agent(serial).await?;
        }
        hooks::before(port, app, serial, settings).await?;
        if close_app {
            let target = close::WarmupExit::capture(serial, None).await;
            if stop.is_cancelled() {
                return Ok(());
            }
            exit_target = Some(target);
        }
        if settings.platform == Platform::Threads {
            threads::run(serial, port, settings, report).await
        } else {
            run_session(report, serial, port, settings).await
        }
    };
    let result = tokio::select! {biased; _=stop.cancelled()=>Ok(()),r=session=>r};
    if let Some(target) = exit_target {
        let cancelled = stop.is_cancelled();
        let home = match target {
            // The agent handles one request at a time. Let an in-flight UI action finish
            // before changing its screen, without waiting indefinitely on a lost connection.
            Ok(target) if cancelled => match rpc(port, json!({"action":"ping"})).await {
                Ok(reply) if reply == "ready" => target.finish(&settings.package, false).await,
                Ok(_) => Err("The agent didn't confirm".into()),
                Err(error) => Err(error),
            },
            Ok(target) => target.finish(&settings.package, true).await,
            Err(error) => Err(error),
        };
        if let Err(error) = home {
            let detail = if cancelled {
                "I couldn’t get back to the main screen after I stopped"
            } else {
                "Failed to close the application"
            };
            report(&format!("{detail}: {error}"));
        }
    }
    let cleanup = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result.and(cleanup.map(|_| ()))
}
#[tauri::command]
pub async fn warmup_start(
    app: AppHandle,
    serial: String,
    mut settings: Settings,
) -> Result<(), String> {
    settings.validate()?;
    if settings.close_app.is_none() {
        settings.close_app = Some(
            crate::task_settings::task_close_app(app.clone()).unwrap_or_else(|error| {
                eprintln!("Reading error of closing setting: {error}");
                true
            }),
        );
    }
    if serial.trim().is_empty() {
        return Err("Select the device".into());
    }
    queue::enqueue(app, serial, settings).await
}
#[tauri::command]
pub fn warmup_active(state: State<'_, Warmups>) -> Result<Vec<String>, String> {
    Ok(state
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .keys()
        .cloned()
        .collect())
}
#[tauri::command]
pub fn warmup_stop(state: State<'_, Warmups>, serial: String) -> Result<(), String> {
    if let Some((_, token)) = state.0.lock().map_err(|e| e.to_string())?.get(&serial) {
        token.cancel();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn fixture(script: Vec<(&'static str, Value)>) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            for (expected, out) in script {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream)
                    .read_line(&mut line)
                    .await
                    .unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(
                    request
                        .get("step")
                        .or(request.get("operation"))
                        .unwrap_or(&request["action"]),
                    expected
                );
                let reply = if out.get("error").is_some() {
                    out
                } else {
                    json!({"result":out})
                };
                stream
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        (port, task)
    }
    #[tokio::test]
    async fn warmup_swipe_stops_when_agent_connection_is_gone() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut request = String::new();
            reader.read_line(&mut request).await.unwrap();
            assert_eq!(serde_json::from_str::<Value>(&request).unwrap()["action"], "warmup_size");
            reader.get_mut().write_all(b"{\"result\":").await.unwrap();
        });
        assert_eq!(swipe_ratio("fixture", port, false, 0.6, false).await.unwrap_err(), AGENT_CONNECTION_LOST);
        server.await.unwrap();
        assert_eq!(rpc(port, json!({"action":"warmup_activity"})).await.unwrap_err(), AGENT_CONNECTION_LOST);
    }

    #[tokio::test]
    async fn agent_confirms_save_after_fresh_read() {
        let (port, task) = fixture(vec![
            ("save", json!("verify")),
            ("saved", json!(false)),
            ("saved", json!(true)),
        ])
        .await;
        assert_eq!(save_post(port).await.unwrap(), "Saved");
        task.await.unwrap();
    }
    #[tokio::test]
    async fn agent_posts_only_after_editor_and_closes_it() {
        let (port, task) = fixture(vec![
            ("comments_open", json!(true)),
            ("reply", json!(true)),
            ("comment_text", json!(true)),
            ("comment_post", json!(false)),
            ("back", json!(true)),
            ("back", json!(true)),
            ("clear_cache", json!(true)),
        ])
        .await;
        assert!(comment_post(port, "fixture", true, true).await.unwrap());
        task.await.unwrap();
    }
    #[tokio::test]
    async fn ordinary_submission_closes_panel_after_waiting() {
        let (port, task) = fixture(vec![
            ("comments_open", json!(true)),
            ("comment_text", json!(true)),
            ("comment_post", json!(true)),
            ("back", json!(true)),
            ("back", json!(true)),
            ("clear_cache", json!(true)),
        ])
        .await;
        assert!(comment_post(port, "fixture", false, true).await.unwrap());
        task.await.unwrap();
    }

    #[tokio::test]
    async fn skipped_post_advances_without_save_or_comment() {
        let (port, task) = fixture(vec![
            ("warmup_size", json!([1080, 2248])),
            ("warmup_swipe", json!(false)),
            ("available", json!(true)),
            ("snapshot", json!(true)),
            ("match", json!(true)),
            ("clear", json!(true)),
        ])
        .await;
        let settings = Settings {
            platform: Platform::Instagram,
            repost_probable: 0,
            package: default_package(),
            expand_clone_packages: false,
            source: None,
            username: None,
            enable_multi_account: false,
            official_packages: None,
            clone_package_prefix: String::new(),
            initial_delay_min: 0,
            initial_delay_max: 0,
            min_interval: 0,
            max_interval: 0,
            switch_account_method: String::new(),
            rotate_proxy: false,
            before_task_custom_script_id: None,
            before_task_wait_secs: 0,
            before_task_continue_on_error: false,
            dialog_wait_time: 0,
            language: String::new(),
            close_app: Some(true),
            trial_only: false,
            view_min: 0,
            view_max: 0,
            minutes_min: 5.0,
            minutes_max: 5.0,
            like: 100,
            follow: 100,
            save: 100,
            comment: 100,
            generate_by_chatgpt: false,
            chatgpt_settings: Default::default(),
            messages: "fixture".into(),
            sequential: true,
            emoji: false,
            reply: false,
            browse: "for_you".into(),
            topic: String::new(),
            start_at: None,
        };
        let mut log = Vec::new();
        watch_feed("fixture", port, &settings, Instant::now(), |s| {
            log.push(s.to_string())
        })
        .await
        .unwrap();
        task.await.unwrap();
        assert_eq!(log.last().unwrap(), "Counter: 0");
    }
    #[tokio::test]
    async fn search_opens_only_after_submitting_and_verifying() {
        let (port, task) = fixture(
            [
                "search_tab",
                "search_text",
                "search_submit",
                "search_button",
                "search_button",
                "search_result",
            ]
            .into_iter()
            .map(|s| (s, json!(true)))
            .collect(),
        )
        .await;
        assert!(search_feed("fixture", port, "fixture").await.unwrap());
        task.await.unwrap();
    }
    #[test]
    fn final_iteration_is_excluded_at_or_after_deadline() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(300);
        for (elapsed, expected) in [(299, true), (300, false), (301, false)] {
            for initial in [0, 5] {
                let mut seen = initial;
                assert_eq!(
                    count_before_deadline(
                        &mut seen,
                        start + Duration::from_secs(elapsed),
                        deadline
                    ),
                    expected
                );
                assert_eq!(seen, initial + usize::from(expected));
            }
        }
    }
    fn view_only_fixture() -> Settings {
        serde_json::from_value(json!({
            "view_min":0,"view_max":0,"minutes_min":5,"minutes_max":5,"like":0,"save":0,
            "comment":0,"follow":0,"messages":"","sequential":false,"emoji":false,"reply":false,
            "browse":"for_you","topic":""
        }))
        .unwrap()
    }
    #[tokio::test]
    async fn threads_counts_last_post_and_continues_after_an_action_error() {
        let mut cfg = view_only_fixture();
        cfg.platform = Platform::Threads;
        cfg.package = Platform::Threads.package().into();
        cfg.minutes_min = 1.0 / 60.0;
        cfg.minutes_max = cfg.minutes_min;
        cfg.follow = 100;
        cfg.like = 100;
        cfg.save = 100;
        cfg.repost_probable = 100;
        cfg.comment = 100;
        cfg.messages = "reply".into();
        cfg.reply = true;
        let (port, server) = fixture(vec![
            ("warmup_config", json!(true)),
            ("warmup_activity", json!("com.instagram.barcelona/.Main")),
            ("prepare", json!(true)),
            ("for_you", json!(true)),
            ("open_post", json!(true)),
            ("caption", json!("text")),
            ("sponsored", json!(false)),
            ("follow", json!({"error":"missing"})),
            ("action_bar", json!(true)),
            ("like", json!("liked")),
            ("save", json!("saved")),
            ("action_bar", json!(true)),
            ("repost", json!("unchanged")),
            ("action_bar", json!(true)),
            ("reply_first", json!("replied")),
            ("dismiss", json!(false)),
            ("return_feed", json!(true)),
        ])
        .await;
        let mut logs = vec![];
        run_session(|msg| logs.push(msg.to_owned()), "mock", port, &cfg)
            .await
            .unwrap();
        server.await.unwrap();
        assert!(logs.iter().any(|s| s.contains("missing")));
        assert_eq!(logs.last().unwrap(), "Publication counter: 1");
    }

    #[tokio::test]
    async fn dump_error_does_not_start_another_view() {
        let (port, task) = fixture(vec![
            ("available", json!(true)),
            ("snapshot", json!({"error":"dump failed"})),
        ])
        .await;
        let mut log = Vec::new();
        let item = process_reel(port, &view_only_fixture(), &[], &mut 0, 1, |s| {
            log.push(s.to_string())
        })
        .await;
        assert_eq!(item, Err("dump failed".into()));
        assert_eq!(log.len(), 1);
        task.await.unwrap();
    }
    #[tokio::test]
    async fn trial_leaving_reels_aborts_before_counter_or_second_swipe() {
        let mut cfg = view_only_fixture();
        cfg.trial_only = true;
        let (port, task) = fixture(vec![
            ("warmup_size", json!([1080, 2248])),
            ("is_reel_trial", json!(true)),
            ("warmup_swipe", json!(true)),
            ("available", json!(true)),
            ("snapshot", json!(true)),
            ("match", json!(false)),
            ("match", json!(false)),
            ("clear", json!(true)),
            ("check_screen", json!({"error":"other activity"})),
        ])
        .await;
        let mut log = Vec::new();
        let outcome = watch_feed("fixture", port, &cfg, Instant::now(), |s| {
            log.push(s.to_string())
        })
        .await;
        assert!(outcome.unwrap_err().starts_with("Test stopped"));
        assert!(!log.iter().any(|s| s.contains("Counter")));
        task.await.unwrap();
    }
    #[tokio::test]
    async fn reserve_rereads_without_social_input() {
        let settings = view_only_fixture();
        for available in [true, false] {
            let mut script = vec![("available", json!(available))];
            if available {
                script.push(("snapshot", json!(false)));
            }
            script.extend([
                ("match", json!(false)),
                ("match", json!(false)),
                ("check_screen", json!(true)),
            ]);
            let (port, server) = fixture(script).await;
            let mut cursor = 0;
            let mut messages = Vec::new();
            process_reel(port, &settings, &[], &mut cursor, 1, |line| {
                messages.push(line.to_string())
            })
            .await
            .unwrap();
            assert!(messages.last().unwrap().contains("Backup viewing"));
            server.await.unwrap();
        }
    }
    // Explicitly opt-in. The normal test suite cannot discover or select a phone.
    #[tokio::test]
    #[ignore]
    async fn authorized_mi8_view_only() {
        let Ok(serial) = std::env::var("MATRIH_AUTHORIZED_MI8_SERIAL") else {
            return;
        };
        let model = adb::run(Some(&serial), &["shell", "getprop", "ro.product.model"])
            .await
            .unwrap();
        assert_eq!(model, "MI 8");
        let port: u16 = std::env::var("MATRIH_AUTHORIZED_AGENT_PORT")
            .unwrap()
            .parse()
            .unwrap();
        let mut settings: Settings = serde_json::from_value(json!({
            "view_min":30,"view_max":60,"minutes_min":5,"minutes_max":5,"like":0,"save":0,
            "comment":0,"follow":0,"messages":"","sequential":false,"emoji":false,"reply":false,
            "browse":"for_you","topic":""
        }))
        .unwrap();
        settings.trial_only = true;
        settings.close_app = Some(false);
        settings.validate().unwrap();
        let start = Instant::now();
        run_session(
            |msg| println!("{:.3} {msg}", start.elapsed().as_secs_f64()),
            &serial,
            port,
            &settings,
        )
        .await
        .unwrap();
    }
    #[test]
    fn duration_matches_worker_draws_and_redraws() {
        assert_eq!(sample_with(300, 300, || panic!("fixed duration")), 300);
        for (word, expected) in [(0, 30), (1u64 << 63, 45), (17831852604585899896, 59)] {
            assert_eq!(sample_with(30, 60, || word), expected);
        }
        let mut words = [u64::MAX, 0].into_iter();
        assert_eq!(sample_with(30, 60, || words.next().unwrap()), 30);
        assert!(words.next().is_none());
    }
    #[test]
    fn ranges_and_probabilities() {
        let mut cfg = Settings {
            platform: Platform::Instagram,
            repost_probable: 0,
            package: default_package(),
            expand_clone_packages: false,
            source: None,
            username: None,
            enable_multi_account: false,
            official_packages: None,
            clone_package_prefix: String::new(),
            initial_delay_min: 0,
            initial_delay_max: 0,
            min_interval: 0,
            max_interval: 0,
            switch_account_method: String::new(),
            rotate_proxy: false,
            before_task_custom_script_id: None,
            before_task_wait_secs: 0,
            before_task_continue_on_error: false,
            dialog_wait_time: 0,
            language: String::new(),
            close_app: Some(true),
            trial_only: false,
            view_min: 30,
            view_max: 60,
            minutes_min: 20.0,
            minutes_max: 20.0,
            like: 0,
            follow: 100,
            save: 0,
            comment: 0,
            generate_by_chatgpt: false,
            chatgpt_settings: Default::default(),
            messages: String::new(),
            sequential: false,
            emoji: false,
            reply: false,
            browse: "for_you".into(),
            topic: String::new(),
            start_at: None,
        };
        assert!(cfg.validate().is_ok());
        for _ in 0..128 {
            assert!((0..100).contains(&choose(0, 99)));
            assert_eq!(choose(20, 20), 20);
        }
        cfg.view_max = 29;
        assert!(cfg.validate().is_err());
    }
}
