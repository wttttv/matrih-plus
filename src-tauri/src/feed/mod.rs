mod reels;
pub(crate) mod access;
pub(crate) mod api;
pub(crate) mod approval;
mod script_registration;
pub mod assignment;
pub(crate) mod caption;
pub mod compose;
pub mod folder;
pub(crate) mod mcp;
pub mod media;
pub(crate) mod rotation;
pub mod schedule;
pub(crate) mod stdio;
mod story_ocr;
mod story_share;
pub(crate) mod delivery;

use crate::{adb, materials::library, warmup};
use media::Profile;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;

fn bool_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(false))
}

fn default_close() -> bool {
    true
}
fn close_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(true))
}

fn hook_seconds<'de,D: serde::Deserializer<'de>>(d:D)->Result<u64,D::Error>{
    let value=Value::deserialize(d)?;
    Ok(value.as_u64().or_else(||value.as_str()?.parse().ok()).unwrap_or(0))
}
fn hook_id<'de,D: serde::Deserializer<'de>>(d:D)->Result<Option<i64>,D::Error>{
    let value=Value::deserialize(d)?;
    Ok(value.as_i64().or_else(||value.as_str()?.parse().ok()))
}
#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Hook {
    #[serde(default, deserialize_with = "bool_flag")]
    pub rotate_proxy: bool,
    #[serde(default, deserialize_with="hook_id")]
    pub before_task_custom_script_id: Option<i64>,
    #[serde(default, deserialize_with="hook_seconds")]
    pub before_task_wait_secs: u64,
    #[serde(default, deserialize_with="bool_flag")]
    pub before_task_continue_on_error: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Task {
    pub script: String,
    #[serde(default)]
    pub platform: warmup::Platform,
    pub package: String,
    #[serde(default)]
    pub expand_prefix: Option<String>,
    pub username: Option<String>,
    pub switch_account_method: String,
    pub group: i64,
    pub job_count: usize,
    #[serde(default, flatten)]
    pub launch_options: serde_json::Map<String, Value>,
    #[serde(default = "default_close", deserialize_with = "close_flag")]
    pub close_app: bool,
    #[serde(flatten)]
    pub hook: Hook,
    pub profile: Profile,
}

impl Task {
    fn save_snapshot(&self,db:&rusqlite::Connection,id:i64)->Result<(),String>{
        let mut snapshot=serde_json::to_value(self).map_err(|e|e.to_string())?;
        let fields=snapshot.as_object_mut().unwrap();
        if let Some(Value::Object(profile))=fields.remove("profile"){fields.extend(profile);}
        if self.group>0 && fields.get("settings").and_then(Value::as_str)==Some("group"){fields.insert("settings_group_id".into(),serde_json::json!(self.group));}
        db.execute("INSERT OR REPLACE INTO api_task_params(task_id,script_config) VALUES(?,?)",
            params![id,snapshot.to_string()]).map_err(|e|e.to_string())?;
        Ok(())
    }
}


async fn log(app: &AppHandle, id: i64, message: String) -> Result<(), String> {
    let key=crate::activity::session_key()?;
    library(app.clone(), move |lib| {
        if crate::activity::task_message(&lib.db,id,&key,&message)?==0 {return Err("Task removed".into())}
        Ok(())
    })
    .await
}

async fn step(port: u16, package: &str, name: &str, mut args: Value) -> Result<Value, String> {
    args["package"] = json!(package);
    args["action"] = json!(if matches!(name,"share"|"story_share"|"reel_share"|"reel_schedule"|"reel_schedule_controls") {"instagram_publish_guarded"}else{"instagram_feed_post"});
    args["step"] = json!(name);
    if matches!(name, "story_sound_start" | "story_compose" | "story_ocr_customize" | "reel_compose") {
        args["live_work_user"] = json!(true);

    }
    if matches!(
        name,
        "reel_compose" | "reel_gallery" | "reel_schedule" | "reel_schedule_controls" | "reel_share" | "story_gallery"
            | "story_sound_gallery"
            | "story_compose"
            | "story_sound_start"
            | "story_ocr_customize"
    ) {
        // Each UI operation has its own timeout. A complete gallery or a long caption can take minutes.
        warmup::rpc_response(port, args, None).await
    } else {
        warmup::rpc_with_timeout(port, args, 300).await
    }
}

async fn prepare_editor(
    port: u16,
    package: &str,
    profile: &Profile,
    count: usize,
    caption: &str,
) -> Result<Value, String> {
    step(port, package, "open", json!({})).await?;
    step(port, package, "gallery", json!({"count":count})).await?;
    step(port, package, "next", json!({})).await?;
    let ratio = step(port, package, "ratio", json!({"ratio":profile.post_ratio})).await?;
    step(
        port,
        package,
        "compose",
        json!({"caption":caption,"cover":profile.enable_setup_cover,"ai_label":profile.ai_label}),
    )
    .await?;
    Ok(ratio)
}
pub async fn execute(
    app: &AppHandle,
    id: i64,
    serial: &str,
    task: Task,
    stop: &CancellationToken,
) -> Result<(), String> {
    let reel = task.platform == warmup::Platform::Instagram && task.profile.is_reel();
    let story = task.platform == warmup::Platform::Instagram && task.profile.is_story();
    let instagram_editor = story || reel;
    let reel_timers=reel.then(||(reels::sound_wait(&task.profile),task.profile.threads_wait()));
    let (work_user, host_user) = if instagram_editor {
        crate::task_settings::work_users(app, serial).await?
    } else {
        (None, None)
    };
    let work_user=work_user.as_deref();
    let host_user=host_user.as_deref();
    if let Some(prefix) = task.expand_prefix.clone() {
        let listing = tokio::select! { _=stop.cancelled()=>return Ok(()), result=adb::run_as_user(Some(serial), &["shell","pm","list","packages"],host_user)=> result? };
        let key=crate::activity::session_key()?;
        let mut child = task;
        child.expand_prefix = None;
        return library(app.clone(),move |lib|{
            let tx=lib.db.transaction().map_err(|e|e.to_string())?;
            let updated=tx.execute("UPDATE warmup_tasks SET state='completed',message='expanded to child tasks',finished=unixepoch() WHERE id=? AND state='running' AND EXISTS(SELECT 1 FROM activity_session WHERE task=?1 AND token=?2)",params![id,key]).map_err(|e|e.to_string())?;
            if updated==1 {
                for pkg in warmup::queue::clone_packages(&listing,&prefix) {
                    child.package=pkg.to_owned();
                    let config=serde_json::to_string(&child).map_err(|e|e.to_string())?;
                    tx.execute("INSERT INTO warmup_tasks(serial,config,due,message) VALUES((SELECT serial FROM warmup_tasks WHERE id=?),?,unixepoch(),'child task')",params![id,config]).map_err(|e|e.to_string())?;
                    let child_id=tx.last_insert_rowid();
                    tx.execute("INSERT INTO schedule_post_tasks SELECT ?,template,day,time,serial,username,package FROM schedule_post_tasks WHERE task=?",params![child_id,id]).map_err(|e|e.to_string())?;
                    tx.execute("INSERT INTO schedule_post_origins SELECT ?,identity FROM schedule_post_origins WHERE task=?",params![child_id,id]).map_err(|e|e.to_string())?;
                    tx.execute("INSERT INTO feed_occurrence_tasks SELECT ?,plan,day,slot,serial,username,package FROM feed_occurrence_tasks WHERE task=?",params![child_id,id]).map_err(|e|e.to_string())?;
                }
            }
            tx.commit().map_err(|e|e.to_string())
        }).await;
    }
    if task.package.is_empty()
        || !task
            .package
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
    {
        return Err("Incorrect package name".into());
    }
    let dcim = work_user
        .map(|id| format!("/storage/emulated/{id}/DCIM"))
        .unwrap_or_else(|| "/sdcard/DCIM".into());
    for agent in [false, true] {
        if stop.is_cancelled() {
            return Ok(());
        }
        adb::install_companion(app, serial, agent).await?;
    }
    adb::start_phone_agent(serial).await?;
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(|_| "No agent port")?;
    let token=delivery::ATTEMPT.try_with(|a|a.token.clone()).map_err(|e|e.to_string())?;
    let mut rotation_failed = false;

    let mut dcim_started = false;
    let session = async {
        let threads = task.platform == warmup::Platform::Threads;
        let expected = if reel {3} else if threads { 2 } else if instagram_editor { 6 } else { 3 };
        let version = || {
            warmup::rpc_with_timeout(
                port,
                json!({"action":if reel {"reel_post_version"} else if threads {"threads_post_version"} else if instagram_editor {"story_post_version"} else {"feed_post_version"}}),
                6,
            )
        };
        if version().await != Ok(json!(expected)) {
            let _ = warmup::rpc_with_timeout(port, json!({"action":"stop"}), 6).await;
            for _ in 0..24 {
                if warmup::rpc_with_timeout(port, json!({"action":"ping"}), 2)
                    .await
                    .is_err()
                {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
            adb::start_phone_agent(serial).await?;
            if version().await != Ok(json!(expected)) {
                return Err("The identified agent does not support the publication in the tape".into());
            }
        }
        if task.hook.rotate_proxy {
            if let Err(error) = rotation::before(app, serial, task.username.as_deref()).await {
                rotation_failed = true;
                return Err(error);
            }
        }
        warmup::hooks::before_script(
            port,
            app,
            serial,
            &task.package,
            task.platform.name(),
            task.username.as_deref(),
            task.hook.before_task_custom_script_id,
            task.hook.before_task_wait_secs,
            task.hook.before_task_continue_on_error,
        )
        .await?;
        if threads {
            warmup::threads::prepare(
                serial,
                port,
                &task.package,
                0,
                "",
                task.username.as_deref(),
                &task.switch_account_method,
            )
            .await?;
        } else {
            warmup::prepare_instagram_for_user(
                serial,
                port,
                &task.package,
                0,
                "",
                task.username.as_deref(),
                &task.switch_account_method,
                false,
                host_user,
            )
            .await?;
        }
        if instagram_editor && task.profile.save_draft {
            return Err(if reel {"save_draft is not supported on Instagram: the post would be published instead"}else{"Instagram stories do not support drafts"}.into());
        }
        let profile = task.profile.clone();
        let user = task.username.clone().unwrap_or_default();
        let key=crate::activity::session_key()?;
        let batch=library(app.clone(),move |lib|delivery::prepare_owned(lib,id,&token,profile,task.group,&user,task.job_count,task.platform,Some(&key))).await?;
        log(
            app,
            id,
            format!("Files prepared: {}", batch.files.len()),
        )
        .await?;
        let media = task.profile.content_type != 2;
        let source_sound = if reel {reels::folder_sound(&task.profile,task.username.as_deref())}else{None};
        let mut uploaded = Vec::new();
        if media {
            dcim_started = true;
            for warning in media::clean_dcim_at(serial, &dcim, host_user).await? {
                log(app, id, format!("Cleanup DCIM: {warning}")).await?;
            }
            let transfer;
            let paths=if reel {
                transfer=batch.files.iter().flat_map(|p|p.to_string_lossy().split(',').map(std::path::PathBuf::from).collect::<Vec<_>>()).collect::<Vec<_>>();
                &transfer
            }else{&batch.files};
            uploaded = media::push(serial,paths,&dcim,host_user).await?;
        }
        if threads {
            let wait = task.profile.threads_wait();
            let outcome=warmup::rpc_with_timeout(port,json!({"action":"threads_publish_guarded","package":task.package,
                "media":media,"count":batch.files.len(),"caption":batch.caption,"draft":task.profile.save_draft,"wait":wait}),
                900u64.saturating_add(wait.saturating_mul(6))).await?;
            log(app, id, format!("Threads: {outcome}")).await?;
            return Ok(());
        }
        if instagram_editor {
            let wait=reel_timers.map(|t|t.1).unwrap_or_else(||task.profile.threads_wait());
            let way = if source_sound.is_some() {"useSound"} else {task
                .profile
                .extra
                .get("post_way")
                .and_then(Value::as_str)
                .unwrap_or("addButton")};
            if way == "share" {
                let mut opened = false;
                for attempt in 0..3 {
                    story_share::launch(serial, &task.package, &uploaded, work_user, host_user)
                        .await?;
                    if step(port, &task.package, "story_shared_next", json!({"reel":reel}))
                        .await?
                        .as_str()
                        == Some("opened")
                    {
                        opened = true;
                        break;
                    }
                    if attempt < 2 {
                        sleep(Duration::from_secs(5)).await;
                    }
                }
                if !opened {
                    return Err("Share method failed after 3 attempts".into());
                }
            } else if way == "useSound" {
                let opened=step(port,&task.package,"story_sound_start",json!({"reel":reel,"work_user":host_user,"sound":source_sound.as_deref().or_else(||task.profile.extra.get("sound_name").and_then(Value::as_str)).unwrap_or("")})).await?;
                if let Some(label) = opened.as_str().and_then(|v| v.strip_prefix("ocr:")) {
                    if crate::task_settings::load_launch_options(app.clone())?
                        .get("ocr_fallback_enabled")
                        != Some(&Value::Bool(true))
                    {
                        return Err("click Audio failed".into());
                    }
                    let (x, y) = story_ocr::find(serial, label.into())
                        .await
                        .ok_or("click Audio failed")?;
                    step(port, &task.package, "story_ocr_audio", json!({"x":x,"y":y})).await?;
                }
                step(
                    port,
                    &task.package,
                    "story_sound_gallery",
                    json!({"count":uploaded.len(),"reel":reel}),
                )
                .await?;
            } else if way == "addButton" {
                step(port, &task.package, if reel {"reel_open"}else{"story_open"}, json!({})).await?;
                step(
                    port,
                    &task.package,
                    if reel {"reel_gallery"}else{"story_gallery"},
                    json!({"count":uploaded.len(),"reel":reel}),
                )
                .await?;
            } else {
                return Err("Invalid post way".into());
            }
            if let Some((sound_wait,_))=reel_timers {
                reels::publish(app,id,serial,port,&task.package,&task.profile,&batch.caption,sound_wait).await?;
            } else {
            let compose=step(port,&task.package,"story_compose",json!({"work_user":host_user,"caption":batch.caption,"url":task.profile.extra.get("story_link").and_then(Value::as_str).unwrap_or(""),"link_text":task.profile.extra.get("story_link_text").and_then(Value::as_str).unwrap_or("")})).await?;
            if let Some(label) = compose.as_str().and_then(|v| v.strip_prefix("ocr:")) {
                if crate::task_settings::load_launch_options(app.clone())?
                    .get("ocr_fallback_enabled")
                    != Some(&Value::Bool(true))
                {
                    return Err("Failed to click Customize sticker text button".into());
                }
                let (x, y) = story_ocr::find(serial, label.into())
                    .await
                    .ok_or("Failed to click Customize sticker text button")?;
                step(
                    port,
                    &task.package,
                    "story_ocr_customize",
                    json!({"work_user":host_user,"x":x,"y":y,"link_text":task.profile.extra.get("story_link_text")}),
                )
                .await?;
            }
            step(port, &task.package, "story_share", json!({})).await?;
            }
            let mut remaining = wait;
            while remaining > 0 {
                let negative=reel && task.profile.upload_wait_time<0 && task.profile.upload_wait_time_min==0 && task.profile.upload_wait_time_max==0;
                let chunk=if negative {remaining}else{remaining.min(5)};
                sleep(Duration::from_secs(chunk)).await;
                remaining -= chunk;
                if remaining > 0 {
                    log(
                        app,
                        id,
                        format!("Publishing: {remaining} remains with"),
                    )
                    .await?;
                }
            }
            log(
                app,
                id,
                if reel {"Reel's loading wait is over"}else{"The wait is over after clicking \"Your Story\""}.into(),
            )
            .await?;
            return Ok(());
        }
        let ratio = prepare_editor(
            port,
            &task.package,
            &task.profile,
            batch.files.len(),
            &batch.caption,
        )
        .await?;
        log(app, id, format!("Feedback: {ratio}")).await?;
        log(app, id, "Sending through Share".into()).await?;
        let outcome = step(port, &task.package, "share", json!({})).await?;
        log(app, id, format!("Result of the sending screen: {outcome}")).await?;
        sleep(Duration::from_secs(task.profile.upload_wait_time.max(0) as u64)).await;
        Ok(())
    };
    let result = tokio::select! { biased; _=stop.cancelled()=>Ok(()),r=session=>r };
    if stop.is_cancelled() {
        // A closed socket alone does not interrupt an in-flight UI Automator operation.
        adb::run(
            Some(serial),
            &["shell", "am", "force-stop", "local.matrih.plus"],
        )
        .await
        .ok();
    }
    if dcim_started && !stop.is_cancelled() {
        let warnings = media::clean_dcim_at(serial, &dcim, host_user)
            .await
            .unwrap_or_else(|e| vec![e]);
        for warning in warnings {
            let _ = log(app, id, format!("Cleanup DCIM: {warning}")).await;
        }
    }
    let result = if instagram_editor && result.is_ok() && !stop.is_cancelled() {
        match step(port, &task.package, "story_profile", json!({})).await {
            Ok(value) => {
                let _ = log(app, id, format!("Going to profile after the story: {value}")).await;
                Ok(())
            }
            Err(error) => Err(error),
        }
    } else {
        result
    };
    if !rotation_failed && task.close_app && !stop.is_cancelled() {
        if let Err(e) = warmup::close::instagram_for_user(serial, &task.package, host_user).await {
            let _ = log(app, id, format!("Failed to close {}: {e}", task.package)).await;
        }
    }
    let cleanup = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    if let Err(error) = cleanup {
        let _ = log(
            app,
            id,
            format!("The ADB redirect could not be removed: {error}"),
        )
        .await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    async fn fake_agent(fail_gallery: bool) -> (u16, tokio::task::JoinHandle<Vec<Value>>) {
        let socket = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let mut calls = vec![];
            loop {
                let (connection, _) = socket.accept().await.unwrap();
                let (read, mut write) = connection.into_split();
                let mut line = String::new();
                BufReader::new(read).read_line(&mut line).await.unwrap();
                let call: Value = serde_json::from_str(&line).unwrap();
                let name = call["step"].as_str().unwrap();
                let failed = fail_gallery && name == "gallery";
                let end = failed || name == "compose";
                let result = if failed {
                    json!({"error":"gallery count mismatch"})
                } else {
                    json!({"result":if name=="ratio" {"preview_unavailable"}else{"ok"}})
                };
                write
                    .write_all(format!("{result}\n").as_bytes())
                    .await
                    .unwrap();
                calls.push(call);
                if end {
                    return calls;
                }
            }
        });
        (port, handle)
    }
    #[tokio::test]
    async fn editor_preserves_partial_allocation_caption_and_options() {
        let (port, agent) = fake_agent(false).await;
        let p = Profile {
            post_ratio: "portrait".into(),
            enable_setup_cover: true,
            ai_label: true,
            ..Profile::default()
        };
        let result = prepare_editor(port, "com.example.fixture", &p, 2, "One\nTwo")
            .await
            .unwrap();
        assert_eq!(result, "preview_unavailable");
        let calls = agent.await.unwrap();
        assert_eq!(
            calls
                .iter()
                .map(|c| c["step"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["open", "gallery", "next", "ratio", "compose"]
        );
        assert_eq!(calls[1]["count"], 2);
        assert_eq!(calls[4]["caption"], "One\nTwo");
        assert_eq!(calls[4]["cover"], true);
        assert!(calls.iter().all(|c| c["package"] == "com.example.fixture"));
    }
    #[tokio::test]
    async fn gallery_error_terminates_before_editor_or_share() {
        let (port, agent) = fake_agent(true).await;
        assert_eq!(
            prepare_editor(port, "com.example.fixture", &Profile::default(), 3, "")
                .await
                .unwrap_err(),
            "gallery count mismatch"
        );
        assert_eq!(agent.await.unwrap().len(), 2);
    }
}
