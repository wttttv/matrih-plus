use super::*;

const VERSION: (&str, u64) = ("post_action_version", 7);

async fn navigate(device: &ScopedTarget, job: &Job) -> Result<(), String> {
    open_post(device, &job.target, &job.post.url).await
}

pub(in super::super) async fn open_post(device: &ScopedTarget, target: &Destination, url: &str) -> Result<(), String> {
    let user = target.android_user.to_string();
    let output = device
        .device
        .adb(
            &[
                "shell",
                "am",
                "start",
                "-W",
                "--user",
                &user,
                "-a",
                "android.intent.action.VIEW",
                "-d",
                url,
                "-p",
                &target.package,
            ],
            ADB_LIMIT,
        )
        .await?;
    if ["Error", "Exception", "Permission Denial"]
        .iter()
        .any(|marker| output.contains(marker))
    {
        return Err("Android has not opened the publication".into());
    }
    Ok(())
}

async fn exchange(
    app: &AppHandle,
    device: &ScopedTarget,
    route: AgentRoute,
    run: &journal::Journal<'_>,
    baseline: Option<Value>,
) -> Result<String, String> {
    let job = run.job;
    let (read, mut write) = tokio::io::split(route.connect().await?);
    let request = json!({"action":"post_action_run","platform":job.options.platform,"package":job.target.package,
        "username":job.target.username,"android_user":job.target.android_user,"method":job.options.switch_account_method,
        "post":job.post.code,"operation":job.action,"view_seconds":job.view_seconds,"comment":job.comment,
        "verify":run.verify,"baseline":baseline});
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(err)?;
    let mut read = BufReader::new(read);
    let mut navigated = false;
    let mut viewing = None::<tokio::time::Instant>;
    loop {
        let event: Value =
            serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
        if let Some(error) = event["error"].as_str() {
            return Err(error.into());
        }
        if event["event"].is_null() {
            return event["result"]
                .as_str()
                .map(str::to_owned)
                .ok_or("Android did not return the result".into());
        }
        let kind = event["event"]
            .as_str()
            .ok_or("Android's incorrect move")?
            .to_owned();
        if kind != "post_action_continue" {
            validate_binding(app, device, &job.options, &job.target).await?;
            foreground(device, &job.target.package).await?;
        }
        if kind == "post_action_navigate" && navigated {
            return Err("Publication already opens".into());
        }
        if kind == "post_action_view_ready" && (!navigated || viewing.is_some()) {
            return Err("Incorrect start of viewing".into());
        }
        if kind == "post_action_view" {
            let start = viewing.ok_or("Beginning of viewing not confirmed")?;
            let millis = event["viewed_ms"]
                .as_u64()
                .ok_or("No confirmed viewing interval")?;
            if u128::from(millis) > start.elapsed().as_millis() {
                return Err("The viewing interval is not confirmed by the host time".into());
            }
        }
        let aliases = assignment::device_aliases(app).await;
        let (id, session, verify, snapshot) =
            (run.id, run.session.to_owned(), run.verify, job.clone());
        let answer = library(app.clone(), move |lib| {
            journal::Journal {
                id,
                session: &session,
                verify,
                job: &snapshot,
            }
            .event(&mut lib.db, &aliases, &event)
        })
        .await?;
        if kind == "post_action_navigate" {
            navigate(device, job).await?;
            navigated = true;
        }
        if kind == "post_action_view_ready" {
            viewing = Some(tokio::time::Instant::now());
        }
        write
            .write_all(format!("{answer}\n").as_bytes())
            .await
            .map_err(err)?;
    }
}

pub(crate) async fn execute(
    app: &AppHandle,
    id: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let job: Job = serde_json::from_value(config["post_action"].clone())
        .map_err(|_| "No saved destination. Create a task with a new preview.")?;
    job.options.clone().checked()?;
    job.action.check(job.options.platform)?;
    if post_url(&job.post.url, job.options.platform)? != job.post
        || config["script"] != job.action.name()
        || (job.action == Action::View && !(1..=i64::MAX as u64 / 1000).contains(&job.view_seconds))
        || (job.action == Action::Comment
            && job.comment.as_ref().is_none_or(|comment| {
                comment.trim().is_empty() || comment.len() > MAX_COMMENT + 200
            }))
    {
        return Err("Saved action or publication not confirmed".into());
    }
    let (key, snapshot) = (session.to_owned(), job.clone());
    let baseline = library(app.clone(), move |lib| {
        journal::active(&lib.db, id, &key, &snapshot)?;
        journal::held(&lib.db, id)
    })
    .await?;
    let verify = baseline.is_some();
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&job.target.serial)).await?;
    let device = devices
        .first()
        .ok_or("Device or work profile not available")?;
    let route = AgentRoute {
        port: adb::server_port(),
        transport_id: device.device.transport_id,
    };
    let target = &job.target;
    let options = &job.options;
    let transport = &device.device.transport;
    let run = journal::Journal {
        id,
        session,
        job: &job,
        verify,
    };
    let result = tokio::select! { biased;
        _=stop.cancelled()=>return Err("Action halted".into()),
        result=async {
            validate_binding(app,device,options,target).await?;
            if !verify && options.rotate_proxy { crate::feed::rotation::before(app,transport,Some(&target.username)).await?; }
            ensure_agent(app,device,options,target,route,stop,VERSION).await?;
            if let Some(script)=options.before_task_custom_script_id.filter(|_|!verify) {
                let relay=Relay::open(route).await?;
                warmup::hooks::before_script_on_transport(route.transport_id,relay.port,app,transport,&target.package,options.platform.name(),
                    Some(&target.username),Some(script),options.before_task_wait_secs,options.before_task_continue_on_error).await?;
            }
            validate_binding(app,device,options,target).await?;
            open_app(device,&target.package).await?;
            if !verify && options.dialog_wait_time>0 { tokio::time::sleep(Duration::from_secs(options.dialog_wait_time)).await; }
            tokio::time::timeout(Duration::from_secs(180+job.view_seconds),exchange(app,device,route,&run,baseline)).await
                .map_err(|_|"Android did not confirm the result on time".to_owned())?
        }=>result?,
    };
    if result != "done" {
        return Err(match result.as_str() {
            "wrong_owner" => "Unconfirmed executing account",
            "post_unavailable" => "Targeted publication or action not available",
            "view_interrupted" => "The viewing stopped",
            "existing_draft" => "The editor already has a draft",
            "comment_history_unavailable" => {
                "Before sending, it was not possible to confirm the original list of comments"
            }
            "screen_changed" => "The screen changed before pressing",
            _ => "The result of the action is not confirmed",
        }
        .into());
    }
    if !verify && options.close_app && !stop.is_cancelled() {
        let close = async {
            validate_binding(app, device, options, target).await?;
            foreground(device, &target.package).await?;
            let user = target.android_user.to_string();
            let output = device
                .device
                .adb(
                    &[
                        "shell",
                        "am",
                        "force-stop",
                        "--user",
                        &user,
                        &target.package,
                    ],
                    ADB_LIMIT,
                )
                .await?;
            if ["Error", "Exception", "Permission Denial"]
                .iter()
                .any(|marker| output.contains(marker))
            {
                return Err("Android has not confirmed the closure of the application".into());
            }
            Ok::<(), String>(())
        };
        tokio::select! { biased;
            _=stop.cancelled()=>{},
            result=close=>if let Err(error)=result { log_step(app,id,session,error).await; }
        }
    }
    Ok(result)
}
