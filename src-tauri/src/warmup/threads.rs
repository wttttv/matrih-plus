use super::{
    adb, choose, completion, json, rpc, rpc_with_timeout, sample_duration, sleep, text, Duration,
    Instant, Settings, Value,
};

async fn command(port: u16, step: &str, value: &str) -> Result<Value, String> {
    rpc_with_timeout(
        port,
        json!({"action":"warmup_threads","step":step,"value":value}),
        if step == "return_feed" { 600 } else { 150 },
    )
    .await
}

async fn reveal_action_bar(serial: &str, port: u16, action: &str) -> Result<(), String> {
    for attempt in 0..=4 {
        if command(port, "action_bar", action).await? == true {
            return Ok(());
        }
        if attempt < 4 {
            super::swipe_ratio(serial, port, false, 0.4, false).await?;
            sleep(Duration::from_secs(1)).await;
        }
    }
    Err("post action bar never appeared on the post page".into())
}

async fn post_action(serial: &str, port: u16, action: &str, value: &str) -> Result<Value, String> {
    if matches!(action, "like" | "repost" | "comment" | "reply_first") {
        reveal_action_bar(serial, port, action).await?;
    }
    command(port, action, value).await
}

async fn interact(
    serial: &str,
    port: u16,
    settings: &Settings,
    caption: &str,
    index: usize,
    report: &mut impl FnMut(&str),
) -> Result<(), String> {
    for (action, probability) in [
        ("follow", settings.follow),
        ("like", settings.like),
        ("save", settings.save),
        ("repost", settings.repost_probable),
        ("comment", settings.comment),
    ] {
        if probability == 0 || choose(0, 99) >= probability {
            continue;
        }
        let mut data = None;
        let result = if action == "comment" {
            let generated;
            let messages = if settings.generate_by_chatgpt {
                generated = match completion::generate(&settings.chatgpt_settings, caption).await {
                    Ok(value) if value.is_empty() => {
                        report("Comment Generation Error: An Empty ChatGPT Response");
                        continue;
                    }
                    Ok(value) => value,
                    Err(error) => {
                        report(&format!("Comment generation error: {error}"));
                        continue;
                    }
                };
                text::lines(&generated)
            } else {
                text::lines(&settings.messages)
            };
            if messages.is_empty() {
                continue;
            }
            let pos = if settings.sequential {
                index % messages.len()
            } else {
                choose(0, messages.len() as u64 - 1) as usize
            };
            let message = if settings.emoji {
                text::with_emoji(messages[pos].trim())
            } else {
                messages[pos].trim().to_owned()
            };
            data = Some(json!({"comment":message}));
            post_action(
                serial,
                port,
                if settings.reply {
                    "reply_first"
                } else {
                    "comment"
                },
                &message,
            )
            .await
        } else {
            post_action(serial, port, action, "").await
        };
        match result {
            Ok(value) => {
                if value != "unchanged" && !value.is_null() && value != false {
                    crate::activity::warmup(if action == "save" { "favorite" } else { action }, data)
                        .await;
                }
                report(&format!("Threads · {action} · {value}"));
            }
            Err(error) => report(&format!("Threads · {action} · {error}")),
        };
    }
    Ok(())
}

async fn post(
    serial: &str,
    port: u16,
    settings: &Settings,
    index: usize,
    seconds: u64,
    report: &mut impl FnMut(&str),
) -> Result<(), String> {
    if command(port, "open_post", "").await? != true {
        return Ok(());
    }
    let caption = match command(port, "caption", "").await {
        Ok(caption) => caption,
        Err(error) if error == super::AGENT_CONNECTION_LOST => return Err(error),
        Err(_) => Value::Null,
    };
    let sponsored = command(port, "sponsored", "").await? == true;
    report(&format!("Publication {} · {seconds} sec.", index + 1));
    sleep(Duration::from_secs(seconds)).await;
    crate::activity::warmup(
            "browse_video",
            Some(json!({"duration":seconds,"caption":caption.as_str().unwrap_or("")})),
        )
        .await;
    if !sponsored {
        interact(
            serial,
            port,
            settings,
            caption.as_str().unwrap_or(""),
            index,
            report,
        )
        .await?;
    }
    Ok(())
}

pub(crate) async fn prepare(
    serial: &str,
    port: u16,
    package: &str,
    wait: u64,
    language: &str,
    username: Option<&str>,
    method: &str,
) -> Result<(), String> {
    prepare_for_user(serial, port, package, wait, language, username, method, None).await
}

pub(crate) async fn prepare_for_user(
    serial: &str,
    port: u16,
    package: &str,
    wait: u64,
    language: &str,
    username: Option<&str>,
    method: &str,
    work_user: Option<&str>,
) -> Result<(), String> {
    rpc(port, json!({"action":"warmup_config","package":package})).await?;
    let activity = rpc(port, json!({"action":"warmup_activity"})).await?;
    // The agent reports the activity name without its Android user.
    let already_open = work_user.is_none() && activity
        .as_str()
        .unwrap_or("")
        .starts_with(&format!("{}/", package));
    if !already_open {
        let result = adb::run_as_user(
            Some(serial),
            &[
                "shell",
                "am",
                "start",
                "-n",
                &format!(
                    "{}/com.instagram.barcelona.mainactivity.BarcelonaActivity",
                    package
                ),
            ],
            work_user,
        )
        .await?;
        if result.contains("Error") || result.contains("Exception") {
            return Err(result);
        }
    }
    sleep(Duration::from_secs(wait)).await;
    rpc_with_timeout(port,json!({"action":"warmup_threads","step":"prepare","value":language,"alreadyOpen":already_open}),150).await?;
    if let Some(username) = username.filter(|s| !s.trim().is_empty()) {
        if command(
            port,
            if method == "settings" {
                "switch_settings"
            } else {
                "switch"
            },
            username,
        )
        .await?
            != true
        {
            return Err(format!("Can't confirm Threads account {username}"));
        }
    }
    Ok(())
}

pub(super) async fn run(

    serial: &str,
    port: u16,
    settings: &Settings,
    mut report: impl FnMut(&str),
) -> Result<(), String> {
    prepare(
        serial,
        port,
        &settings.package,
        settings.dialog_wait_time,
        &settings.language,
        settings.username.as_deref(),
        &settings.switch_account_method,
    )
    .await?;
    let topics = text::lines(&settings.topic);
    let topic = if topics.is_empty() {
        ""
    } else {
        topics[choose(0, topics.len() as u64 - 1) as usize]
    };
    let topic = text::expand_topic(topic);
    let mode = match settings.browse.as_str() {
        "following" => "following",
        "search" if !topic.trim().is_empty() => "search",
        _ => "for_you",
    };
    let seconds = sample_duration(
        (settings.minutes_min * 60.).round() as u64,
        (settings.minutes_max * 60.).round() as u64,
    );
    if seconds == 0 {
        return Ok(());
    }
    if command(port, mode, &topic).await? != true {
        return Err(format!("Cannot open the tape Threads: {mode}"));
    }
    report(&format!("Threads · {mode}"));

    let start = Instant::now();
    let mut seen = 0;
    loop {
        let elapsed = start.elapsed().as_secs();
        if elapsed >= seconds {
            break;
        }
        report(&format!(
            "[account_warmup][threads] post #{} {}% ({elapsed}/{seconds}s)",
            seen + 1,
            (100 * elapsed / seconds).min(100)
        ));
        let dwell = choose(
            settings.view_min.min(settings.view_max).max(1),
            settings.view_min.max(settings.view_max).max(1),
        )
        .min((seconds - elapsed).max(1));
        if let Err(error) = post(serial, port, settings, seen, dwell, &mut report).await {
            if error == super::AGENT_CONNECTION_LOST {
                return Err(error);
            }
            report(&format!("Posting error {} : {error}", seen + 1));
        }
        command(port, "dismiss", "").await?;
        if command(port, "return_feed", "").await? != true {
            return Err("Failed to return to Threads tape".into());
        }
        seen += 1;
        if start.elapsed().as_secs() >= seconds {
            break;
        }
        super::swipe_ratio(serial, port, false, 0.65, false).await?;
        crate::activity::warmup("swipe", None).await;
        sleep(Duration::from_secs(2)).await;
    }
    report(&format!("Publication counter: {seen}"));
    Ok(())
}
