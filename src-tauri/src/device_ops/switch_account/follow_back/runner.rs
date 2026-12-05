use super::*;

const VERSION: (&str, u64) = ("follow_back_version", 9);

struct Run<'a> {
    id: i64,
    session: &'a str,
    options: &'a Options,
    target: &'a Destination,
    settings: &'a Settings,
}

impl Run<'_> {
    async fn exchange(&self, app: &AppHandle, device: &ScopedTarget, route: AgentRoute, state: Value) -> Result<String, String> {
        let verify = !state["held"].is_null();
        let socket = route.connect().await?;
        let (read, mut write) = tokio::io::split(socket);
        let request = json!({"action":"follow_back_run", "platform":self.options.platform,
            "package":self.target.package,"username":self.target.username,"android_user":self.target.android_user,
            "method":self.options.switch_account_method, "limit":self.settings.max_follow_count,
            "send_message":self.settings.enable_send_message,"message":self.settings.message_content,
            "insert_emoji":self.settings.insert_emoji, "state":state});
        write.write_all(format!("{request}\n").as_bytes()).await.map_err(err)?;
        let mut read = BufReader::new(read);
        let mut texts = HashMap::<String,String>::new();
        loop {
            let event: Value = serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
            if let Some(error) = event["error"].as_str() { return Err(error.into()); }
            if event["event"].is_null() {
                return event["result"].as_str().map(str::to_owned).ok_or("Android result not available".into());
            }
            let kind = event["event"].as_str().ok_or("Android's incorrect move")?;
            let staged = if kind == "follow_back_message_text" && !verify {
                let name = ledger::key(&event)?.to_owned();
                let text = texts.entry(name.clone()).or_insert_with(|| {
                    if self.settings.insert_emoji { warmup::text::with_emoji(&self.settings.message_content) }
                    else { self.settings.message_content.clone() }
                });
                Some((name,text.clone()))
            } else { None };
            if kind == "follow_back_permit" && event["operation"] == "message" &&
                texts.get(ledger::key(&event)?).map(String::as_str) != event["payload"].as_str() {
                return Err("The text is different from the one prepared for the recipient".into());
            }
            // The host owns the final authorization and the Android side verifies the fresh window again.
            if matches!(kind,"follow_back_permit" | "follow_back_switch" | "follow_back_result" | "follow_back_readback") {
                validate_binding(app, device, self.options, self.target).await?;
                foreground(device, &self.target.package).await?;
            }
            let aliases = assignment::device_aliases(app).await;
            let (id, session, platform, target, settings) = (self.id, self.session.to_owned(),self.options.platform,self.target.clone(),self.settings.clone());
            let answer = library(app.clone(), move |lib| {
                let journal = ledger::Journal { id, session: &session, platform, target: &target, settings: &settings, verify };
                if let Some((name,text)) = staged {
                    ledger::active(&lib.db, id, &session)?;
                    binding(&lib.db, platform, &aliases, &target)?;
                    journal.allow_message(&lib.db,&name)?;
                    return Ok(json!({"text":text}).to_string());
                }
                let response = journal.event(&mut lib.db, &aliases, &event)?;
                Ok(response.as_str().ok_or("Incorrect local response")?.to_owned())
            }).await?;
            write.write_all(format!("{answer}\n").as_bytes()).await.map_err(err)?;
        }
    }
}

pub(crate) async fn execute(app: &AppHandle, id: i64, config: Value, session: &str, stop: &CancellationToken) -> Result<String, String> {
    let options = serde_json::from_value::<Options>(config["follow_back_options"].clone()).map_err(err)?.checked()?;
    let target: Destination = serde_json::from_value(config["follow_back_target"].clone())
        .map_err(|_| "No saved assignment. Create a task with a new preview.")?;
    let settings = Settings::read(&config["follow_back_settings"])?;
    let key = session.to_owned();
    let state = library(app.clone(), move |lib| {
        ledger::active(&lib.db, id, &key)?;
        ledger::snapshot(&lib.db, id)
    }).await?;
    let verify_only = !state["held"].is_null();
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&target.serial)).await?;
    let device = devices.first().ok_or("Device or work profile not available")?;
    validate_binding(app, device, &options, &target).await?;
    let transport = &device.device.transport;
    let route = AgentRoute { port: adb::server_port(), transport_id: device.device.transport_id };
    let run = Run { id, session, options: &options, target: &target, settings: &settings };

    let reason = tokio::select! { biased;
        _ = stop.cancelled() => return Err("Reply follow stopped".into()),
        result = async {
            if !verify_only && options.rotate_proxy {
                crate::feed::rotation::before(app, transport, Some(&target.username)).await?;
            }
            ensure_agent(app, device, &options, &target, route, stop, VERSION).await?;
            if let Some(script) = options.before_task_custom_script_id.filter(|_| !verify_only) {
                let relay = Relay::open(route).await?;
                warmup::hooks::before_script_on_transport(route.transport_id, relay.port, app, transport,
                    &target.package, options.platform.name(), Some(&target.username), Some(script),
                    options.before_task_wait_secs, options.before_task_continue_on_error).await?;
            }
            validate_binding(app, device, &options, &target).await?;
            open_app(device, &target.package).await?;
            if !verify_only && options.dialog_wait_time > 0 {
                tokio::time::sleep(Duration::from_secs(options.dialog_wait_time)).await;
            }
            let maximum = Duration::from_secs(180 + 90 * u64::from(settings.max_follow_count));
            tokio::time::timeout(maximum, run.exchange(app, device, route, state)).await
                .map_err(|_| "Android did not confirm a return follow on time".to_owned())?
        } => result?,
    };
    if !matches!(reason.as_str(), "limit" | "empty" | "end" | "verified") {
        return Err(match reason.as_str() {
            "uncertain" => "The result of the action is not confirmed",
            "wrong_owner" => "No confirmed assigned account",
            "list_unavailable" => "Subscriber list of assigned account not confirmed",
            "incomplete" => "The list could not be finished",
            _ => "Android did not confirm the result of the script",
        }.into());
    }
    if !verify_only && options.close_app && !stop.is_cancelled() {
        let close = async {
            validate_binding(app, device, &options, &target).await?;
            foreground(device, &target.package).await?;
            let user = target.android_user.to_string();
            let output = device.device.adb(&["shell","am","force-stop","--user",&user,&target.package],ADB_LIMIT).await?;
            if ["Error","Exception","Permission Denial"].iter().any(|word| output.contains(word)) {
                return Err("Android has not confirmed the closure of the application".into());
            }
            Ok::<(), String>(())
        };
        tokio::select! { biased;
            _=stop.cancelled()=>{},
            result=close=>if let Err(error)=result { log_step(app,id,session,error).await; }
        }
    }
    Ok(reason)
}
