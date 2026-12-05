use super::runner::Run;
use super::{
    assignment, err, json, library, params, steps, Access, Connection, OptionalExtension, Platform,
    TransactionBehavior,
};
use crate::device_ops::switch_account::{
    binding, diagnosis, ensure_agent, foreground, open_app, post_actions, profile_actions,
    scoped_selection, validate_binding, AgentRoute,
};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};
use tokio::io::{AsyncWriteExt, BufReader};

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS super_marketing_posts (
        task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        target_index INTEGER NOT NULL,
        posts TEXT NOT NULL,
        PRIMARY KEY(task,target_index)
    );",
    )
    .map_err(err)
}

pub(super) async fn posts(run: &Run<'_>, index: usize) -> Result<Vec<String>, String> {
    let task = run.task;
    let saved = library(run.app.clone(), move |lib| {
        lib.db
            .query_row(
                "SELECT posts FROM super_marketing_posts WHERE task=? AND target_index=?",
                params![task, index as i64],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(err)
    })
    .await?;
    if let Some(saved) = saved {
        return serde_json::from_str(&saved).map_err(err);
    }
    if run.verify {
        return Ok(Vec::new());
    }
    let job = run.job;
    let recipient = &job.entries[index].value;
    if assignment::normalized_handle(recipient).as_deref() != Some(recipient)
        || recipient == &job.target.username
    {
        return Err("Profile for collection of publications is not confirmed".into());
    }
    let (devices, _) = scoped_selection(run.app, std::slice::from_ref(&job.target.serial)).await?;
    let device = devices
        .first()
        .ok_or("Device or work profile not available")?;
    let route = AgentRoute {
        port: crate::adb::server_port(),
        transport_id: device.device.transport_id,
    };
    let maximum = job.settings.post_settings.max_posts_count;
    let collect = async {
        validate_binding(run.app, device, &job.options, &job.target).await?;
        ensure_agent(
            run.app,
            device,
            &job.options,
            &job.target,
            route,
            run.stop,
            super::AGENT_VERSION,
        )
        .await?;
        open_app(device, &job.target.package).await?;
        let (reader, mut write) = tokio::io::split(route.connect().await?);
        let request = json!({"action":"super_marketing_posts","platform":job.options.platform,
            "package":job.target.package,"username":job.target.username,"android_user":job.target.android_user,
            "method":job.options.switch_account_method,"operation":"follow","recipient":recipient,
            "access_method":job.settings.access_method,"verify":false,"skip":job.settings.post_settings.skip_posts_count,"max":maximum});
        write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(err)?;
        let mut read = BufReader::new(reader);
        let mut navigated = false;
        let mut restarted = false;
        loop {
            let frame: Value =
                serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
            if frame["error"].is_string() {
                return Err("Android has not confirmed the reading of publications".into());
            }
            if frame["event"].is_null() {
                if frame["result"]["status"] != "observed" {
                    return Err("Targeted publications not available".into());
                }
                foreground(device, &job.target.package).await?;
                let codes: Vec<String> =
                    serde_json::from_value(frame["result"]["codes"].clone()).map_err(err)?;
                if codes.is_empty()
                    || codes.len() > maximum
                    || codes.iter().collect::<HashSet<_>>().len() != codes.len()
                {
                    return Err("Photo of publications not confirmed".into());
                }
                return codes
                    .iter()
                    .map(|code| post_link(code, job.options.platform))
                    .collect::<Result<Vec<_>, _>>();
            }
            if frame["recipient"] != *recipient
                || frame["owner"] != job.target.username
                || frame["operation"] != "follow"
            {
                return Err("The purpose of reading has changed".into());
            }
            let event = frame["event"].as_str().ok_or("Unknown step of reading")?;
            if event != "profile_action_continue" {
                validate_binding(run.app, device, &job.options, &job.target).await?;
                foreground(device, &job.target.package).await?;
            }
            let (session, target, platform, aliases) = (
                run.session.to_owned(),
                job.target.clone(),
                job.options.platform,
                assignment::device_aliases(run.app).await,
            );
            library(run.app.clone(), move |lib| {
                steps::parent_active(&lib.db, task, &session)?;
                binding(&lib.db, platform, &aliases, &target)
            })
            .await?;
            let answer = match event {
                "profile_action_continue" => "ok",
                "profile_action_switch" => "permit",
                "profile_action_navigate"
                    if !navigated && job.settings.access_method == Access::Direct =>
                {
                    profile_actions::open_profile(
                        device,
                        &job.target,
                        job.options.platform,
                        recipient,
                    )
                    .await?;
                    navigated = true;
                    "ok"
                }
                "profile_action_restart"
                    if !restarted && job.settings.access_method == Access::Search =>
                {
                    open_app(device, &job.target.package).await?;
                    restarted = true;
                    "ok"
                }
                _ => return Err("Unknown step of reading".into()),
            };
            write
                .write_all(format!("{answer}\n").as_bytes())
                .await
                .map_err(err)?;
        }
    };
    let posts = tokio::select! { biased;
        _ = run.stop.cancelled() => return Err("Campaign halted".into()),
        result = tokio::time::timeout(Duration::from_secs(60 + 8 * maximum as u64),collect) =>
            result.map_err(|_|"Time for reading publications has expired".to_owned())??,
    };
    let encoded = serde_json::to_string(&posts).map_err(err)?;
    let (session, target, platform, aliases) = (
        run.session.to_owned(),
        job.target.clone(),
        job.options.platform,
        assignment::device_aliases(run.app).await,
    );
    library(run.app.clone(), move |lib| {
        let tx = lib
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        steps::parent_active(&tx, task, &session)?;
        binding(&tx, platform, &aliases, &target)?;
        tx.execute(
            "INSERT INTO super_marketing_posts(task,target_index,posts) VALUES(?,?,?)",
            params![task, index as i64, encoded],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    })
    .await?;
    Ok(posts)
}

fn post_link(code: &str, platform: Platform) -> Result<String, String> {
    if !crate::boost_comments::links::identifier(code) {
        return Err("Unconfirmed Publication ID".into());
    }
    let url = match platform {
        Platform::Instagram => format!("https://www.instagram.com/p/{code}/"),
        Platform::Threads => format!("https://www.threads.com/t/{code}/"),
    };
    let link = post_actions::post_url(&url, platform)?;
    Ok(link.url)
}

pub(super) async fn caption(run: &Run<'_>, post: &post_actions::Post) -> Result<String, String> {
    let job = run.job;
    let (devices, _) = scoped_selection(run.app, std::slice::from_ref(&job.target.serial)).await?;
    let device = devices
        .first()
        .ok_or("Device or work profile not available")?;
    let route = AgentRoute {
        port: crate::adb::server_port(),
        transport_id: device.device.transport_id,
    };
    let collect = async {
        validate_binding(run.app, device, &job.options, &job.target).await?;
        ensure_agent(
            run.app,
            device,
            &job.options,
            &job.target,
            route,
            run.stop,
            super::AGENT_VERSION,
        )
        .await?;
        open_app(device, &job.target.package).await?;
        let (reader, mut write) = tokio::io::split(route.connect().await?);
        let request = json!({"action":"super_marketing_context","platform":job.options.platform,
            "package":job.target.package,"username":job.target.username,"android_user":job.target.android_user,
            "method":job.options.switch_account_method,"post":post.code,"operation":"comment","verify":false});
        write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(err)?;
        let mut read = BufReader::new(reader);
        let mut navigated = false;
        loop {
            let frame: Value =
                serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
            if frame["error"].is_string() {
                return Err("Android did not confirm the reading of the publication".into());
            }
            if frame["event"].is_null() {
                if frame["result"]["status"] != "observed" {
                    return Err("Targeted publication not available".into());
                }
                foreground(device, &job.target.package).await?;
                return frame["result"]["text"]
                    .as_str()
                    .filter(|text| text.chars().count() <= 2000)
                    .map(str::to_owned)
                    .ok_or_else(|| "The text of the publication is not confirmed".into());
            }
            if frame["post"] != post.code
                || frame["owner"] != job.target.username
                || frame["operation"] != "comment"
            {
                return Err("The purpose of reading has changed".into());
            }
            let event = frame["event"].as_str().ok_or("Unknown step of reading")?;
            if event != "post_action_continue" {
                validate_binding(run.app, device, &job.options, &job.target).await?;
                foreground(device, &job.target.package).await?;
            }
            let (task, session, target, platform, aliases) = (
                run.task,
                run.session.to_owned(),
                job.target.clone(),
                job.options.platform,
                assignment::device_aliases(run.app).await,
            );
            library(run.app.clone(), move |lib| {
                steps::parent_active(&lib.db, task, &session)?;
                binding(&lib.db, platform, &aliases, &target)
            })
            .await?;
            let answer = match event {
                "post_action_continue" => "ok",
                "post_action_switch" => "permit",
                "post_action_navigate" if !navigated => {
                    post_actions::open_post(device, &job.target, &post.url).await?;
                    navigated = true;
                    "ok"
                }
                _ => return Err("The Unknown Step of Reading a Publication".into()),
            };
            write
                .write_all(format!("{answer}\n").as_bytes())
                .await
                .map_err(err)?;
        }
    };
    tokio::select! { biased;
        _ = run.stop.cancelled() => Err("Campaign halted".into()),
        result = tokio::time::timeout(Duration::from_secs(90),collect) => result.map_err(|_|"The time to read the publication has expired".to_owned())?,
    }
}
