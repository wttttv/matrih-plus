use super::*;
use rusqlite::{types::Value as SqlValue, TransactionBehavior};
use std::sync::Mutex;
use tauri::Manager;

pub(crate) mod scheduled;
pub(crate) use scheduled::{recover_scheduled, run_scheduled_scan, scheduled_configurations};

pub(crate) const NAME: &str = "unfollow_all";
const SCAN_VERSION: (&str, u64) = ("unfollow_all_scan_version", 15);
const SCAN_TIMEOUT: Duration = Duration::from_secs(900);
const PREVIEW_LIFETIME: Duration = Duration::from_secs(600);
type PreviewPlans = HashMap<String, (std::time::Instant, Plan, &'static str, Option<String>, Option<uuid::Uuid>)>;

#[derive(Default)]
struct Previews {
    plans: PreviewPlans,
    latest: HashMap<(i64, &'static str), (std::time::Instant, uuid::Uuid)>,
}

impl Previews {
    fn start(&mut self, account: i64, purpose: &'static str) -> uuid::Uuid {
        self.plans.retain(|_, (created, plan, kind, _, _)| {
            created.elapsed() < PREVIEW_LIFETIME && (plan.target.account_id != account || *kind != purpose)
        });
        self.latest.retain(|_, (started, _)| started.elapsed() < SCAN_TIMEOUT + PREVIEW_LIFETIME);
        let version = uuid::Uuid::new_v4();
        self.latest.insert((account, purpose), (std::time::Instant::now(), version));
        version
    }

    fn current(&self, account: i64, purpose: &'static str, version: uuid::Uuid) -> bool {
        self.latest.get(&(account, purpose)).is_some_and(|(_, id)| *id == version)
    }
}

#[derive(Default)]
struct ActiveScans {
    running: HashMap<uuid::Uuid, CancellationToken>,
    cancelled: HashMap<uuid::Uuid, std::time::Instant>,
}

impl ActiveScans {
    fn expire(&mut self) {
        self.cancelled.retain(|_, time| time.elapsed() < PREVIEW_LIFETIME);
    }
}

#[derive(Default)]
pub(crate) struct Scans {
    active: Mutex<ActiveScans>,
    previews: Mutex<Previews>,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
pub(crate) struct Launch {
    options: Options,
    serials: Vec<String>,
    #[serde(default)]
    max_unfollow_count: u64,
}

#[derive(Clone)]
pub(crate) struct Plan {
    launch: Launch,
    target: Destination,
    names: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Snapshot {
    names: Vec<String>,
    total: Option<usize>,
    complete: bool,
    reason: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    target: Destination,
    snapshot: Snapshot,
    task_count: usize,
    token: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Created {
    ids: Vec<i64>,
}

impl Launch {
    fn validated(mut self) -> Result<Self, String> {
        self.options = self.options.checked()?;
        if self.options.account_id.is_none() {
            return Err("Select a saved executor account".into());
        }
        if self.options.platform == Platform::Instagram {
            self.max_unfollow_count = 0;
        }
        Ok(self)
    }

    fn limit(&self, found: usize) -> usize {
        if self.max_unfollow_count == 0 {
            return found;
        }
        found.min(usize::try_from(self.max_unfollow_count).unwrap_or(usize::MAX))
    }

    async fn destination(&self, app: &AppHandle) -> Result<Destination, String> {
        let prepared = prepare(app, &self.serials, self.options.clone()).await?;
        match prepared.plan.targets.as_slice() {
            [target] => Ok(target.clone()),
            _ => Err(prepared.issues.errors.first().cloned().unwrap_or_else(|| {
                "Unable to confirm single assignment".into()
            })),
        }
    }
}

impl Plan {
    pub(crate) async fn recheck(&self, app: &AppHandle) -> Result<(), String> {
        let current = self.launch.destination(app).await?;
        if self.target != current {
            return Err("Your Android account, device, package or profile has changed. Update your preview.".into());
        }
        Ok(())
    }

    pub(crate) fn task_count(&self) -> usize {
        self.launch.limit(self.names.len())
    }

    pub(crate) fn targets(&self) -> Vec<assignment::Target> {
        vec![assignment::Target { serial:self.target.serial.clone(),username:Some(self.target.username.clone()),
            package:Some(self.target.package.clone()) }]
    }

    pub(crate) fn details(&self) -> Value {
        json!(self.names.iter().take(self.task_count()).map(|recipient|json!({
            "serial":self.target.serial,"username":self.target.username,"package":self.target.package,
            "android_user":self.target.android_user,"recipient":recipient
        })).collect::<Vec<_>>())
    }

    pub(crate) fn enqueue_db(&self,db:&mut Connection,aliases:&HashMap<String,String>, due:&SqlValue,
        source:&str,start:Option<&str>) -> Result<Vec<i64>,String> {
        let profile = profile_actions::Plan::following(self.launch.options.clone(), self.target.clone(),
            self.names.iter().take(self.task_count()).cloned().collect());
        let batch=uuid::Uuid::new_v4().to_string();
        profile.enqueue_with_batch(db,aliases,due,source,start,Some(&batch))
    }
}
struct ScanRegistration {
    app: AppHandle,
    id: uuid::Uuid,
}

impl Drop for ScanRegistration {
    fn drop(&mut self) {
        if let Ok(mut scans) = self.app.state::<Scans>().active.lock() {
            scans.running.remove(&self.id);
        }
    }
}

#[tauri::command]
pub(crate) async fn preview_unfollow_all(
    app: AppHandle,
    request: Launch,
    scan_id: String,
) -> Result<Preview, String> {
    let id = uuid::Uuid::parse_str(&scan_id).map_err(err)?;
    let stop = CancellationToken::new();
    {
        use std::collections::hash_map::Entry;
        let state = app.state::<Scans>();
        let mut scans = state.active.lock().map_err(err)?;
        scans.expire();
        if scans.cancelled.contains_key(&id) {
            return Err("Gathering stopped".into());
        }
        match scans.running.entry(id) {
            Entry::Vacant(slot) => slot.insert(stop.clone()),
            Entry::Occupied(_) => return Err("This collection is already under way".into()),
        };
    }
    let _registration = ScanRegistration { app: app.clone(), id };
    let launch = request.validated()?;
    let target = launch.destination(&app).await?;
    if stop.is_cancelled() { return Err("Gathering stopped".into()); }
    let version = start_preview(&app, &target, "ui")?;
    let snapshot = collect(&app, &launch.options, &target, &stop).await?;
    publish_preview(&app, launch, target, snapshot, &stop, "ui", None, Some(id), version)
}

fn start_preview(app: &AppHandle, target: &Destination, purpose: &'static str) -> Result<uuid::Uuid, String> {
    Ok(app.state::<Scans>().previews.lock().map_err(err)?.start(target.account_id, purpose))
}

fn publish_preview(
    app: &AppHandle,
    launch: Launch,
    target: Destination,
    snapshot: Snapshot,
    stop: &CancellationToken,
    purpose: &'static str,
    start: Option<String>,
    scan: Option<uuid::Uuid>,
    version: uuid::Uuid,
) -> Result<Preview, String> {
    let state = app.state::<Scans>();
    let mut previews = state.previews.lock().map_err(err)?;
    if stop.is_cancelled() {
        return Err("Gathering stopped".into());
    }
    if !previews.current(target.account_id, purpose, version) {
        return Err("A new preview of this account has already been requested".into());
    }
    let task_count = if snapshot.complete { launch.limit(snapshot.names.len()) } else { 0 };
    let token = if task_count > 0 {
        let token = uuid::Uuid::new_v4().to_string();
        let now = std::time::Instant::now();
        previews.plans.insert(token.clone(), (now, Plan { launch, target: target.clone(), names: snapshot.names.clone() }, purpose, start, scan));
        Some(token)
    } else {
        None
    };
    Ok(Preview { target, snapshot, task_count, token })
}

#[tauri::command]
pub(crate) fn stop_unfollow_all_scan(app: AppHandle, scan_id: String) -> Result<(), String> {
    let id = uuid::Uuid::parse_str(&scan_id).map_err(err)?;
    let state = app.state::<Scans>();
    {
        let mut scans = state.active.lock().map_err(err)?;
        scans.expire();
        scans.cancelled.insert(id, std::time::Instant::now());
        if let Some(stop) = scans.running.get(&id) {
            stop.cancel();
        }
    }
    state.previews.lock().map_err(err)?.plans.retain(|_, (_, _, _, _, scan)| *scan != Some(id));
    Ok(())
}

#[tauri::command]
pub(crate) async fn create_unfollow_all(
    app: AppHandle,
    request: Launch,
    token: String,
) -> Result<Created, String> {
    let plan = consume(&app, request, &token, "ui", None)?;
    plan.recheck(&app).await?;
    let aliases = assignment::device_aliases(&app).await;
    let ids = library(app.clone(), move |lib| {
        warmup::queue::initialize(&lib.db)?;
        let due = lib.db.query_row("SELECT unixepoch()", [], |row| row.get(0)).map_err(err)?;
        plan.enqueue_db(&mut lib.db,&aliases,&SqlValue::Integer(due),"ui",None)
    }).await?;
    let _=app.emit("tasks_changed",());
    Ok(Created {ids})
}

pub(crate) fn consume(app:&AppHandle, request:Launch, token:&str, purpose:&str, start:Option<&str>) -> Result<Plan,String> {
    let request=request.validated()?;
    let state=app.state::<Scans>();
    let mut previews=state.previews.lock().map_err(err)?;
    let plans=&mut previews.plans;
    let (_,_,kind,_,_)=plans.get(token).ok_or("The preview is outdated or already used. Re-assemble the list.")?;
    if *kind!=purpose { return Err("Preview refers to another method of launch".into()); }
    let (_,plan,_,_,_)=plans.remove(token).filter(|(created,plan,_,saved_start,_)| {
        created.elapsed()<PREVIEW_LIFETIME && request==plan.launch && start==saved_start.as_deref()
    }).ok_or("The preview has changed. Re-assemble the list.")?;
    Ok(plan)
}

pub(crate) fn schema(platform:Platform) -> Value {
    let mut properties=json!({
        "username":{"type":"string","description":"Saved account used to read and execute the approved plan."},
        "preview_token":{"type":"string","description":"One-time token for a matching REST preview. MCP uses plan_tasks and approval."}
    });
    if platform==Platform::Threads {
        properties["max_unfollow_count"]=json!({"type":"integer","minimum":0,"default":0,"description":"Maximum number to queue. Zero queues the full proved list."});
    }
    let fields:Vec<_>=properties.as_object().unwrap().iter().map(|(key,value)|{
        json!({"key":key,"type":value["type"],"required":false,"description":value["description"],"default":value["default"]})
    }).collect();
    json!({"name":NAME,"internal_name":NAME,"platforms":crate::feed::api::supported_platforms(),
        "summary":"Read the full Following list of one saved account and queue the approved scope.",
        "available":true,"fields":fields,"config_schema":{"type":"object","properties":properties}})
}

pub(crate) fn validate_external(platform:Platform, config:&Value) -> Result<u64,String> {
    let fields=config.as_object().ok_or("The script_config object is expected")?;
    for (key,value) in fields {
        let allowed = match key.as_str() {
            "username" => value.as_str().and_then(assignment::normalized_handle).is_some(),
            "preview_token" => value.as_str().is_some_and(|token| uuid::Uuid::parse_str(token).is_ok()),
            "max_unfollow_count" => platform == Platform::Threads && value.as_u64().is_some(),
            option => profile_actions::EXTERNAL_OPTIONS.contains(&option),
        };
        if allowed { continue; }
        return Err(format!("Unsupported parameter or type {key}"));
    }
    Ok(if platform==Platform::Threads {config["max_unfollow_count"].as_u64().unwrap_or_default()} else {0})
}

pub(crate) async fn external_launch(app:&AppHandle, platform:Platform, serials:&[String], names:&[String],
    multi:bool, close_app:bool, config:&Value) -> Result<Launch,String> {
    let max_unfollow_count=validate_external(platform,config)?;
    let mut scope=profile_actions::external_saved_scope(app,platform,serials,names,multi,close_app,config).await?;
    let [target]=scope.destinations.as_slice() else {return Err("For one preview, select one saved account".into())};
    scope.options.account_id=Some(target.account_id);
    Launch {options:scope.options,serials:vec![target.serial.clone()],max_unfollow_count}.validated()
}

pub(crate) async fn preview_external(app:&AppHandle, launch:Launch, start:Option<String>) -> Result<Preview,String> {
    let target=launch.destination(app).await?;
    let version=start_preview(app, &target, "api")?;
    let stop=CancellationToken::new();
    let snapshot=collect(app,&launch.options,&target,&stop).await?;
    publish_preview(app,launch,target,snapshot,&stop,"api",start,None,version)
}

pub(crate) async fn plan_external(app:&AppHandle, launch:Launch) -> Result<Plan,String> {
    let target=launch.destination(app).await?;
    let snapshot=collect(app,&launch.options,&target,&CancellationToken::new()).await?;
    if !snapshot.complete {return Err(snapshot.reason.unwrap_or("Completeness of list not confirmed".into()));}
    if snapshot.names.is_empty() {return Err("No subscriptions".into());}
    Ok(Plan {launch,target,names:snapshot.names})
}

async fn collect(app: &AppHandle, options: &Options, target: &Destination, stop: &CancellationToken) -> Result<Snapshot, String> {
    let (app, options, target, token) = (app.clone(), options.clone(), target.clone(), stop.clone());
    let caller = stop.clone().drop_guard();
    let worker = tokio::spawn(async move { collect_owned(&app, &options, &target, &token).await });
    let result = worker.await.map_err(err)?;
    caller.disarm();
    result
}

async fn collect_owned(app: &AppHandle, options: &Options, target: &Destination, stop: &CancellationToken) -> Result<Snapshot, String> {
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&target.serial)).await?;
    let device = devices.into_iter().next().ok_or("Device unavailable")?;
    super::super::with_device(app, device.device.clone(), |_| {
        read_following(app, &device, options, target, stop)
    }).await
}

async fn read_following(app: &AppHandle, device: &ScopedTarget, options: &Options, target: &Destination, stop: &CancellationToken) -> Result<Snapshot, String> {
    tokio::select! {
        biased;
        _ = stop.cancelled() => Err("Gathering stopped".into()),
        result = async {
            validate_binding(app, device, options, target).await?;
            let route = AgentRoute { port: adb::server_port(), transport_id: device.device.transport_id };
            ensure_agent(app, device, options, target, route, stop, SCAN_VERSION).await?;
            validate_binding(app, device, options, target).await?;
            open_app(device, &target.package).await?;
            tokio::time::timeout(SCAN_TIMEOUT, exchange(app, device, options, target, route))
                .await.map_err(|_| "Follow reading time has expired".to_owned())?
        } => result
    }
}

#[derive(Default)]
struct Evidence {
    names: Vec<String>,
    seen: HashSet<String>,
}

impl Evidence {
    fn push(&mut self, names: &[Value], owner: &str) -> Result<(), String> {
        if names.is_empty() || names.len() > 100 {
            return Err("Received incorrect follow page".into());
        }
        for name in names {
            let name = name.as_str().filter(|name| {
                *name != owner && assignment::normalized_handle(name).as_deref() == Some(*name)
            }).ok_or("Name on the list of subscriptions not confirmed")?;
            if !self.seen.insert(name.to_owned()) {
                return Err("Follow list contains recurring profiles".into());
            }
            self.names.push(name.to_owned());
        }
        Ok(())
    }

    fn finish(self, summary: &Value) -> Snapshot {
        let total = summary["total"].as_u64().and_then(|count| usize::try_from(count).ok());
        let complete = summary["complete"].as_bool() == Some(true) && total == Some(self.names.len());
        let reason = (!complete).then(|| match summary["reason"].as_str() {
            Some("wrong_owner") => "Unconfirmed own account",
            Some("unavailable") => "Follow list not available",
            Some("scope") => "Your account or window changed during reading",
            Some("changed") => "The list has changed on re-reading",
            _ => "It was not possible to confirm the completeness of the follow list",
        }.to_owned());
        Snapshot { names: self.names, total, complete, reason }
    }
}

async fn exchange(app: &AppHandle, device: &ScopedTarget, options: &Options, target: &Destination,
    route: AgentRoute) -> Result<Snapshot, String> {
    let (read, mut write) = tokio::io::split(route.connect().await?);
    let request = json!({"action":"unfollow_all_scan","platform":options.platform,"package":target.package,
        "username":target.username,"android_user":target.android_user,"method":options.switch_account_method});
    write.write_all(format!("{request}\n").as_bytes()).await.map_err(err)?;
    let mut read = BufReader::new(read);
    let mut evidence = Evidence::default();
    loop {
        let value: Value = serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
        if let Some(error) = value["error"].as_str() {
            return Err(error.into());
        }
        let answer = match value["event"].as_str() {
            Some("unfollow_all_continue") => "ok",
            Some("unfollow_all_switch") if value["username"] == target.username => {
                validate_binding(app, device, options, target).await?;
                foreground(device, &target.package).await?;
                "permit"
            }
            Some("unfollow_all_names") if value["username"] == target.username => {
                evidence.push(value["names"].as_array().ok_or("No listing on the page")?, &target.username)?;
                "ok"
            }
            None if value["result"].is_object() => {
                validate_binding(app, device, options, target).await?;
                foreground(device, &target.package).await?;
                return Ok(evidence.finish(&value["result"]));
            }
            _ => return Err("The Unknown Step of Reading Subscriptions".into()),
        };
        write.write_all(format!("{answer}\n").as_bytes()).await.map_err(err)?;
    }
}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    scheduled::initialize(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS unfollow_all_batch(
        id TEXT PRIMARY KEY, stopped INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX IF NOT EXISTS unfollow_all_task_batch ON warmup_tasks(
            json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.unfollow_all_batch'));
        CREATE TRIGGER IF NOT EXISTS unfollow_all_no_restart BEFORE UPDATE OF state ON warmup_tasks
        WHEN NEW.state='pending'
          AND EXISTS(SELECT 1 FROM unfollow_all_batch WHERE stopped=1
            AND id=json_extract(CASE WHEN json_valid(NEW.config) THEN NEW.config ELSE '{}' END,'$.unfollow_all_batch'))
          AND NOT EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=OLD.id AND outcome='armed')
        BEGIN SELECT RAISE(IGNORE); END;").map_err(err)
}

pub(crate) fn stop_batch(db: &mut Connection, id: i64) -> Result<Option<Vec<i64>>, String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
    let Some(batch) = batch_for(&tx, id)? else { return Ok(None) };
    tx.execute("UPDATE unfollow_all_batch SET stopped=1 WHERE id=?", [&batch]).map_err(err)?;
    let running = {
        let mut statement = tx.prepare("SELECT id FROM warmup_tasks WHERE state IN ('running','cancelling')
            AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.unfollow_all_batch')=?").map_err(err)?;
        let rows = statement.query_map([&batch], |row| row.get(0)).map_err(err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    tx.execute("UPDATE warmup_tasks SET state=CASE WHEN state='running' THEN 'cancelling' ELSE 'cancelled' END,
        message='cancel',finished=unixepoch() WHERE state IN ('pending','running')
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.unfollow_all_batch')=?", [&batch]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Some(running))
}

pub(crate) fn batch_for(db: &Connection, id: i64) -> Result<Option<String>, String> {
    db.query_row(
        "SELECT unfollow_all_batch.id FROM warmup_tasks JOIN unfollow_all_batch
         ON unfollow_all_batch.id=json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.unfollow_all_batch')
         WHERE warmup_tasks.id=?", [id], |row| row.get(0)).optional().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(platform: Platform, limit: u64) -> (Connection, Plan) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        warmup::queue::initialize(&db).unwrap();
        db.execute("INSERT INTO account(id,email,pwd,username,device,packagename,platform)
            VALUES(7,'','','owner','REAL','com.fixture.app',?)", [platform.name()]).unwrap();
        db.execute("INSERT INTO account_match_binding VALUES(7,'REAL','com.fixture.app',10)", []).unwrap();
        let launch: Launch = serde_json::from_value(json!({"options":{"platform":platform,"account_id":7,
            "min_interval":2,"max_interval":2},"serials":["REAL"],"max_unfollow_count":limit})).unwrap();
        let target = serde_json::from_value(json!({"account_id":7,"username":"owner",
            "serial":"REAL","package":"com.fixture.app","android_user":10})).unwrap();
        (db, Plan { launch: launch.validated().unwrap(), target, names: vec!["zoe".into(), "alice".into(), "bob".into()] })
    }

    #[test]
    fn truncated_and_malformed_evidence_never_confirms() {
        let mut evidence = Evidence::default();
        evidence.push(&[json!("zoe"),json!("alice")],"owner").unwrap();
        let incomplete = evidence.finish(&json!({"complete":true,"total":3}));
        assert_eq!(incomplete.names, ["zoe","alice"]);
        assert!(!incomplete.complete);
        for bad in [json!(""), json!("owner"),json!("Alice"),json!("@alice"),json!(null)] {
            assert!(Evidence::default().push(&[bad],"owner").is_err());
        }
        let mut duplicate = Evidence::default();
        duplicate.push(&[json!("bob")],"owner").unwrap();
        assert!(duplicate.push(&[json!("bob")],"owner").is_err());
        assert!(Evidence::default().finish(&json!({"complete":true,"total":0})).complete);
        assert!(!Evidence::default().finish(&json!({"complete":true})).complete);
        assert!(!Evidence::default().finish(&json!({"complete":"true","total":0})).complete);
    }

    #[test]
    fn cap_atomic_enqueue_and_stop_only_the_selected_batch() {
        for (platform, count) in [(Platform::Instagram,3), (Platform::Threads,2)] {
            let (mut db, plan) = fixture(platform,2);
            assert_eq!(plan.details()[0]["recipient"],"zoe");
            assert_eq!(plan.task_count(), count);
            db.execute_batch("CREATE TRIGGER reject_alice BEFORE INSERT ON warmup_tasks
                WHEN json_extract(NEW.config,'$.profile_action.recipient')='alice'
                BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
            let insert = |db: &mut Connection| plan.enqueue_db(db,&HashMap::new(),&SqlValue::Integer(100),"mcp",None);
            assert!(insert(&mut db).is_err());
            for table in ["warmup_tasks","unfollow_all_batch","api_task_params"] {
                assert_eq!(db.query_row(&format!("SELECT count(*) FROM {table}"),[],|r|r.get::<_,i32>(0)).unwrap(),0);
            }
            db.execute_batch("DROP TRIGGER reject_alice").unwrap();
            db.execute("UPDATE account_match_binding SET android_user=12",[]).unwrap();
            assert!(insert(&mut db).is_err());
            db.execute("UPDATE account_match_binding SET android_user=10",[]).unwrap();
            let ids=insert(&mut db).unwrap();
            let other=insert(&mut db).unwrap();
            assert_eq!(ids.len(),count);
            for (offset,id) in ids.iter().enumerate() {
                let row=db.query_row("SELECT due,json_extract(config,'$.profile_action.recipient'),
                    json_extract(config,'$.script'),json_extract(config,'$.profile_action.target.android_user')
                    FROM warmup_tasks WHERE id=?", [id],
                    |r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))).unwrap();
                assert_eq!(row,(100+120*offset as i64,plan.names[offset].clone(),"unfollow".into(),10));
            }
            db.execute("UPDATE warmup_tasks SET state='running' WHERE id=?",[ids[0]]).unwrap();
            assert_eq!(stop_batch(&mut db,ids[1]).unwrap(),Some(vec![ids[0]]));
            for (id,state) in [(ids[0],"cancelling"),(ids[1],"cancelled"),(other[0],"pending")] {
                assert_eq!(db.query_row("SELECT state FROM warmup_tasks WHERE id=?",[id],|r|r.get::<_,String>(0)).unwrap(),state);
            }
            assert_eq!(db.execute("UPDATE warmup_tasks SET state='pending' WHERE id=?",[ids[1]]).unwrap(),0);
            assert_ne!(batch_for(&db,ids[0]).unwrap(),batch_for(&db,other[0]).unwrap());
        }
    }

    #[test]
    fn external_refuses_raw_candidates_and_invalid_limits() {
        assert_eq!(validate_external(Platform::Threads,&json!({})).unwrap(),0);
        assert_eq!(validate_external(Platform::Threads,&json!({"max_unfollow_count":4})).unwrap(),4);
        for config in [json!({"max_unfollow_count":-1}),json!({"max_unfollow_count":"4"}),
            json!({"max_unfollow_count":2.0}),json!({"targets":["alice"]}),json!({"preview_token":""})] {
            assert!(validate_external(Platform::Threads,&config).is_err(), "{config}");
        }
        assert!(validate_external(Platform::Instagram,&json!({"max_unfollow_count":3})).is_err());
    }

    #[test]
    fn starting_a_new_preview_fences_an_older_scan_and_its_token() {
        let (_, plan) = fixture(Platform::Threads, 2);
        let actor = plan.target.account_id;
        let mut previews = Previews::default();
        let old = previews.start(actor,"api");
        let other_source = previews.start(actor,"ui");
        previews.plans.insert("old".into(), (std::time::Instant::now(), plan,"api",None,None));
        let current = previews.start(actor,"api");
        assert!(!previews.current(actor,"api",old));
        assert!(previews.current(actor,"api",current));
        assert!(previews.current(actor,"ui",other_source));
        assert!(!previews.plans.contains_key("old"));
    }
}
