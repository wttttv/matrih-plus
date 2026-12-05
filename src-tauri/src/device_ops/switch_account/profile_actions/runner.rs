use super::*;

const VERSION: (&str, u64) = ("profile_action_version", 7);

async fn navigate(device: &ScopedTarget, job: &Job) -> Result<(), String> {
    open_profile(device, &job.target, job.options.platform, &job.recipient).await
}

pub(in super::super) async fn open_profile(device: &ScopedTarget, target: &Destination, platform: Platform,
    recipient: &str) -> Result<(), String> {
    let user = target.android_user.to_string();
    let url = match platform {
        Platform::Instagram => format!("https://www.instagram.com/{recipient}/"),
        Platform::Threads => format!("https://www.threads.com/@{recipient}"),
    };
    let output = device.device.adb(&["shell","am","start","--user",&user,"-a","android.intent.action.VIEW",
        "-d",&url,"-p",&target.package], ADB_LIMIT).await?;
    if ["Error", "Exception", "Permission Denial"].iter().any(|word| output.contains(word)) {
        return Err("Android has not opened its target profile".into());
    }
    Ok(())
}

async fn close(device: &ScopedTarget, job: &Job) -> Result<(), String> {
    let user = job.target.android_user.to_string();
    let output = device.device.adb(&["shell","am","force-stop","--user",&user,&job.target.package], ADB_LIMIT).await?;
    if ["Error","Exception","Permission Denial"].iter().any(|word| output.contains(word)) {
        return Err("Android has not confirmed the closure of the application".into());
    }
    Ok(())
}

async fn exchange(app: &AppHandle, device: &ScopedTarget, route: AgentRoute, run: &journal::Journal<'_>) -> Result<String, String> {
    let job = run.job;
    let (read, mut write) = tokio::io::split(route.connect().await?);
    let request = json!({"action":"profile_action_run","platform":job.options.platform,"package":job.target.package,
        "username":job.target.username,"android_user":job.target.android_user,"method":job.options.switch_account_method,
        "operation":job.action,"recipient":job.recipient,"access_method":job.method,"verify":run.verify});
    write.write_all(format!("{request}\n").as_bytes()).await.map_err(err)?;
    let mut read = BufReader::new(read);
    let mut navigated = false;
    let mut restarted = false;
    loop {
        let event: Value = serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
        if let Some(error) = event["error"].as_str() { return Err(error.into()); }
        if event["event"].is_null() {
            return event["result"].as_str().map(str::to_owned).ok_or("Android did not return the result".into());
        }
        let kind = event["event"].as_str().ok_or("Android's incorrect move")?.to_owned();
        if kind != "profile_action_continue" {
            validate_binding(app, device, &job.options, &job.target).await?;
            foreground(device, &job.target.package).await?;
        }
        if kind == "profile_action_navigate" && navigated { return Err("The profile was already open".into()); }
        if kind == "profile_action_restart" && restarted { return Err("The search has already been repeated".into()); }
        let aliases = assignment::device_aliases(app).await;
        let (id, session, verify, snapshot) = (run.id, run.session.to_owned(), run.verify, job.clone());
        let answer = library(app.clone(), move |lib| journal::Journal { id, session: &session, verify, job: &snapshot }
            .event(&mut lib.db, &aliases, &event)).await?;
        if kind == "profile_action_navigate" {
            navigate(device, job).await?;
            navigated = true;
        }
        if kind == "profile_action_restart" {
            close(device, job).await?;
            open_app(device, &job.target.package).await?;
            restarted = true;
        }
        write.write_all(format!("{answer}\n").as_bytes()).await.map_err(err)?;
    }
}

pub(crate) async fn execute(app: &AppHandle, id: i64, config: Value, session: &str, stop: &CancellationToken) -> Result<String, String> {
    let job: Job = serde_json::from_value(config["profile_action"].clone())
        .map_err(|_| "No saved destination. Create a task with a new preview.")?;
    job.options.clone().checked()?;
    if assignment::normalized_handle(&job.recipient).as_deref() != Some(job.recipient.as_str()) ||
        job.target.username == job.recipient || config["script"] != job.action.name() {
        return Err("Target profile or action not confirmed".into());
    }
    let (key, snapshot) = (session.to_owned(), job.clone());
    let verify = library(app.clone(), move |lib| {
        journal::active(&lib.db, id, &key, &snapshot)?;
        journal::armed(&lib.db, id)
    }).await?;
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&job.target.serial)).await?;
    let device = devices.first().ok_or("Device or work profile not available")?;
    let route = AgentRoute { port: adb::server_port(), transport_id: device.device.transport_id };
    let target = &job.target;
    let options = &job.options;
    let transport = &device.device.transport;
    let run = journal::Journal { id, session, job: &job, verify };
    let result = tokio::select! { biased;
        _ = stop.cancelled() => return Err("Action halted".into()),
        result = async {
            validate_binding(app, device, options, target).await?;
            if !verify && options.rotate_proxy { crate::feed::rotation::before(app, transport, Some(&target.username)).await?; }
            ensure_agent(app, device, options, target, route, stop, VERSION).await?;
            if let Some(script) = options.before_task_custom_script_id.filter(|_| !verify) {
                let relay = Relay::open(route).await?;
                warmup::hooks::before_script_on_transport(route.transport_id, relay.port, app, transport, &target.package,
                    options.platform.name(), Some(&target.username), Some(script), options.before_task_wait_secs,
                    options.before_task_continue_on_error).await?;
            }
            validate_binding(app, device, options, target).await?;
            open_app(device, &target.package).await?;
            if !verify && options.dialog_wait_time > 0 { tokio::time::sleep(Duration::from_secs(options.dialog_wait_time)).await; }
            tokio::time::timeout(Duration::from_secs(150), exchange(app, device, route, &run)).await
                .map_err(|_| "Android did not confirm the result on time".to_owned())?
        } => result?,
    };
    if result != "done" {
        return Err(match result.as_str() {
            "wrong_owner" => "Unconfirmed executing account",
            "profile_unavailable" => "Target Profile or Action Not Available",
            "screen_changed" => "The screen changed before pressing",
            _ => "The result of the action is not confirmed",
        }.into());
    }
    if !verify && options.close_app && !stop.is_cancelled() {
        let close = async {
            validate_binding(app, device, options, target).await?;
            foreground(device, &target.package).await?;
            close(device, &job).await
        };
        tokio::select! { biased;
            _ = stop.cancelled() => {},
            result = close => if let Err(error) = result { log_step(app, id, session, error).await; }
        }
    }
    Ok(result)
}
