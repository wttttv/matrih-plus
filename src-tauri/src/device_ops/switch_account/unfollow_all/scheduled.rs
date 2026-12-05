use super::*;

const WAITING: &str = "Follow list awaits confirmation";

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Scan {
    options: Options,
    target: Destination,
    start: String,
}

pub(crate) fn scheduled_configurations(
    db: &Connection,
    serials: &[String],
    aliases: &HashMap<String, String>,
    raw: &Value,
    start: &str,
) -> Result<(Vec<(String, Value)>, Vec<String>), String> {
    let options = serde_json::from_value::<Options>(raw.clone())
        .map_err(err)?
        .checked()?;
    let (targets, errors) = scheduled_destinations(
        db,
        serials,
        aliases,
        &options,
        raw["enable_multi_account"] == true,
    )?;
    let jobs = targets
        .into_iter()
        .map(|target| {
            let scan = Scan {
                options: options.clone(),
                target,
                start: start.into(),
            };
            (
                scan.target.serial.clone(),
                json!({"script":NAME,"platform":scan.options.platform,
            "username":scan.target.username,"package":scan.target.package,"source":"schedule",
            "start_time":start,"scheduled_unfollow_scan":scan}),
            )
        })
        .collect();
    Ok((jobs, errors))
}

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS scheduled_unfollow_review(
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        token TEXT NOT NULL UNIQUE, scope TEXT NOT NULL, scan TEXT NOT NULL, names TEXT NOT NULL,
        expires INTEGER NOT NULL, state TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS scheduled_unfollow_review_scope ON scheduled_unfollow_review(scope,state);
        CREATE TRIGGER IF NOT EXISTS scheduled_unfollow_no_rescan BEFORE UPDATE OF state ON warmup_tasks
        WHEN NEW.state='pending' AND EXISTS(SELECT 1 FROM scheduled_unfollow_review WHERE task=OLD.id)
        BEGIN SELECT RAISE(IGNORE); END;").map_err(err)
}

pub(crate) fn recover_scheduled(db: &Connection, active: &[i64]) -> Result<(), String> {
    db.execute(
        "UPDATE warmup_tasks SET state='completed',finished=unixepoch(),message=?1
        WHERE state='running' AND id IN(SELECT task FROM scheduled_unfollow_review)
        AND id NOT IN(SELECT value FROM json_each(?2))",
        params![WAITING, json!(active).to_string()],
    )
    .map_err(err)?;
    db.execute("UPDATE scheduled_unfollow_review SET state='expired' WHERE state='waiting' AND expires<=unixepoch()", []).map_err(err)?;
    db.execute("UPDATE warmup_tasks SET config=json_remove(config,'$.scheduled_unfollow_review'),
        message='Follow preview is outdated' WHERE state='completed'
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.scheduled_unfollow_review')='waiting'
        AND id IN(SELECT task FROM scheduled_unfollow_review WHERE state IN('expired','superseded'))", []).map_err(err)?;
    Ok(())
}

pub(crate) async fn run_scheduled_scan(
    app: &AppHandle,
    task: i64,
    config: &Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let scan: Scan =
        serde_json::from_value(config["scheduled_unfollow_scan"].clone()).map_err(err)?;
    if config["source"] != "schedule" || config["script"] != NAME {
        return Err("Follow verification must be set up by a schedule".into());
    }
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&scan.target.serial)).await?;
    let device = devices.first().ok_or("Device unavailable")?;
    let snapshot = read_following(app, device, &scan.options, &scan.target, stop).await?;
    if !snapshot.complete {
        return Err(snapshot
            .reason
            .unwrap_or_else(|| "Complete list of subscriptions not confirmed".into()));
    }
    if snapshot.names.is_empty() {
        return Ok("No subscriptions".into());
    }
    validate_binding(app, device, &scan.options, &scan.target).await?;
    let session = session.to_owned();
    let aliases = assignment::device_aliases(app).await;
    let stop = stop.clone();
    library(app.clone(), move |lib| {
        publish(
            &mut lib.db,
            task,
            &session,
            &scan,
            &snapshot.names,
            &aliases,
            &stop,
        )
    })
    .await?;
    Ok(WAITING.into())
}

fn publish(
    db: &mut Connection,
    task: i64,
    session: &str,
    scan: &Scan,
    names: &[String],
    aliases: &HashMap<String, String>,
    stop: &CancellationToken,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let active: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s
        ON s.task=t.id WHERE t.id=? AND s.token=? AND t.state='running')",
            params![task, session],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !active || stop.is_cancelled() {
        return Err("Gathering stopped".into());
    }
    binding(&tx, scan.options.platform, aliases, &scan.target)?;
    let scope = json!([
        scan.options.platform,
        scan.target.serial,
        scan.target.package,
        scan.target.android_user,
        scan.target.username
    ])
    .to_string();
    tx.execute(
        "UPDATE scheduled_unfollow_review SET state='superseded' WHERE scope=? AND state='waiting'",
        [&scope],
    )
    .map_err(err)?;
    tx.execute(
        "INSERT INTO scheduled_unfollow_review(task,token,scope,scan,names,expires,state)
        VALUES(?,?,?,?,?,unixepoch()+?,'waiting')",
        params![
            task,
            uuid::Uuid::new_v4().to_string(),
            scope,
            serde_json::to_string(scan).map_err(err)?,
            json!(names).to_string(),
            PREVIEW_LIFETIME.as_secs() as i64
        ],
    )
    .map_err(err)?;
    tx.execute("UPDATE warmup_tasks SET config=json_set(config,'$.scheduled_unfollow_review','waiting') WHERE id=?",[task]).map_err(err)?;
    tx.commit().map_err(err)
}

fn waiting(db: &Connection, task: i64) -> Result<(String, Scan, Vec<String>), String> {
    let (token, scan, names): (String, String, String) = db
        .query_row(
            "SELECT r.token,r.scan,r.names
        FROM scheduled_unfollow_review r JOIN warmup_tasks t ON r.task=t.id
        WHERE r.task=? AND r.state='waiting' AND r.expires>unixepoch() AND t.state='completed'",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(err)?
        .ok_or("Preview is closed or outdated")?;
    Ok((
        token,
        serde_json::from_str(&scan).map_err(err)?,
        serde_json::from_str(&names).map_err(err)?,
    ))
}

#[tauri::command]
pub(crate) async fn read_scheduled_unfollow(app: AppHandle, task: i64) -> Result<Value, String> {
    library(app, move |lib| {
        let (token, scan, names) = waiting(&lib.db, task)?;
        Ok(json!({"token":token,"target":scan.target,"names":names}))
    })
    .await
}

#[tauri::command]
pub(crate) async fn approve_scheduled_unfollow(
    app: AppHandle,
    task: i64,
    token: String,
    accept: bool,
) -> Result<Vec<i64>, String> {
    let checked = if accept {
        let (current, scan, _) = library(app.clone(), move |lib| waiting(&lib.db, task)).await?;
        if current != token {
            return Err("The preview has changed".into());
        }
        let fresh = collect(&app, &scan.options, &scan.target, &CancellationToken::new()).await?;
        if !fresh.complete {
            return Err(fresh
                .reason
                .unwrap_or_else(|| "I was unable to confirm the follow list again".into()));
        }
        Some((scan, fresh.names))
    } else {
        None
    };
    let aliases = assignment::device_aliases(&app).await;
    let decision = library(app.clone(), move |lib| {
        decide(&mut lib.db, task, &token, checked, &aliases)
    })
    .await?;
    let _ = app.emit("tasks_changed", ());
    match decision {
        Decision::Queued(ids) => Ok(ids),
        Decision::Changed(message) => Err(message),
    }
}

#[derive(Debug)]
enum Decision {
    Queued(Vec<i64>),
    Changed(String),
}

fn decide(
    db: &mut Connection,
    task: i64,
    token: &str,
    checked: Option<(Scan, Vec<String>)>,
    aliases: &HashMap<String, String>,
) -> Result<Decision, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let (current, scan, names) = waiting(&tx, task)?;
    if current != token {
        return Err("The preview has changed".into());
    }
    let (state, message, ids) = if let Some((checked_scan, fresh)) = checked {
        if checked_scan != scan {
            return Err("The preview has changed".into());
        }
        binding(&tx, scan.options.platform, aliases, &scan.target)?;
        if fresh != names {
            let (state, message) = if fresh.is_empty() {
                ("empty", "The list has changed. Subscriptions are gone.")
            } else {
                (
                    "waiting",
                    "The list has changed. Open it up again and check it before you confirm it.",
                )
            };
            tx.execute(
                "UPDATE scheduled_unfollow_review SET token=?,names=?,expires=unixepoch()+?,state=? WHERE task=?",
                params![uuid::Uuid::new_v4().to_string(), json!(fresh).to_string(),
                    PREVIEW_LIFETIME.as_secs() as i64, state, task],
            ).map_err(err)?;
            record_decision(&tx, task, state, message)?;
            tx.commit().map_err(err)?;
            return Ok(Decision::Changed(message.to_owned()));
        }
        let plan = profile_actions::Plan::following(scan.options, scan.target, names);
        let batch = uuid::Uuid::new_v4().to_string();
        let due = tx
            .query_row("SELECT unixepoch()", [], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        let ids = plan.insert_with_batch(
            &tx,
            aliases,
            &SqlValue::Integer(due),
            "schedule",
            Some(&scan.start),
            Some(&batch),
        )?;
        (
            "approved",
            format!("List confirmed. Tasks assigned: {}", ids.len()),
            ids,
        )
    } else {
        ("declined", "Unsubscribed by the operator".into(), Vec::new())
    };
    tx.execute(
        "UPDATE scheduled_unfollow_review SET state=? WHERE task=?",
        params![state, task],
    )
    .map_err(err)?;
    record_decision(&tx, task, state, &message)?;
    tx.commit().map_err(err)?;
    Ok(Decision::Queued(ids))
}

fn record_decision(db: &Connection, task: i64, state: &str, message: &str) -> Result<(), String> {
    db.execute(
        "UPDATE warmup_tasks SET message=?1,config=CASE WHEN ?2='waiting' THEN config
         ELSE json_remove(config,'$.scheduled_unfollow_review') END WHERE id=?3",
        params![message, state, task],
    )
    .map_err(err)?;
    db.execute(
        "INSERT INTO warmup_task_log(task_id,message) VALUES(?,?)",
        params![task, message],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_review_is_fenced_by_session_binding_and_one_atomic_decision() {
        for &platform in crate::feed::api::supported_platforms() {
            let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir(&folder).unwrap();
            let path = folder.join("materials.sqlite3");
            let mut db = Connection::open(&path).unwrap();
            crate::accounts::migrate(&mut db).unwrap();
            crate::warmup::queue::initialize(&db).unwrap();
            let options: Options = serde_json::from_value(json!({"platform":platform})).unwrap();
            db.execute("INSERT INTO account(id,email,pwd,username,platform,packagename,device) VALUES(7,'','','owner',?1,?2,'A')",
                params![platform,options.platform.package()]).unwrap();
            let aliases = HashMap::new();
            let scan = Scan {
                target: scheduled_destinations(&db, &["A".into()], &aliases, &options, false)
                    .unwrap()
                    .0
                    .remove(0),
                options,
                start: "09:00".into(),
            };
            db.execute(
                "INSERT INTO warmup_tasks(serial,config,state,due) VALUES('A',?,'running',unixepoch())",
                [
                    json!({"script":NAME,"source":"schedule","scheduled_unfollow_scan":scan})
                        .to_string(),
                ],
            )
            .unwrap();
            let task = db.last_insert_rowid();
            db.execute(
                "INSERT OR REPLACE INTO activity_session(task,token) VALUES(?,'active')",
                [task],
            )
            .unwrap();
            let stop = CancellationToken::new();
            let names = vec!["alice".into(), "bob".into()];
            assert!(publish(&mut db, task, "old", &scan, &names, &aliases, &stop).is_err());
            publish(&mut db, task, "active", &scan, &names, &aliases, &stop).unwrap();
            assert!(waiting(&db, task).is_err());
            drop(db);

            let mut db = Connection::open(&path).unwrap();
            recover_scheduled(&db, &[]).unwrap();
            let (token, _, saved_names) = waiting(&db, task).unwrap();
            assert_eq!(names, saved_names);
            let unchanged = || Some((scan.clone(), names.clone()));
            assert!(decide(&mut db, task, "wrong", unchanged(), &aliases).is_err());
            let second = Connection::open(&path).unwrap();
            second
                .execute("UPDATE account SET status=1 WHERE id=7", [])
                .unwrap();
            assert!(decide(&mut db, task, &token, unchanged(), &aliases).is_err());
            second
                .execute("UPDATE account SET status=0 WHERE id=7", [])
                .unwrap();
            db.execute_batch("CREATE TRIGGER broken_review_log BEFORE INSERT ON warmup_task_log BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
            assert!(decide(&mut db, task, &token, unchanged(), &aliases).is_err());
            assert_eq!(
                db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                1
            );
            assert!(waiting(&db, task).is_ok());
            db.execute_batch("DROP TRIGGER broken_review_log").unwrap();

            let different = vec!["alice".to_owned(), "carol".to_owned()];
            assert!(matches!(
                decide(
                    &mut db,
                    task,
                    &token,
                    Some((scan.clone(), different.clone())),
                    &aliases
                )
                .unwrap(),
                Decision::Changed(_)
            ));
            assert_eq!(
                db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                1
            );
            let (new_token, _, new_names) = waiting(&db, task).unwrap();
            assert_ne!(token, new_token);
            assert_eq!(new_names, different);
            assert!(decide(&mut db, task, &token, unchanged(), &aliases).is_err());
            let Decision::Queued(ids) = decide(
                &mut db,
                task,
                &new_token,
                Some((scan.clone(), different.clone())),
                &aliases,
            )
            .unwrap() else {
                panic!("unchanged list must queue the approved names")
            };
            let names_after=ids.iter().map(|id|db.query_row("SELECT json_extract(config,'$.profile_action.recipient') FROM warmup_tasks WHERE id=?",
                [id],|row|row.get::<_,String>(0)).unwrap()).collect::<Vec<_>>();
            assert_eq!(names_after, different);
            assert!(decide(&mut db, task, &new_token, Some((scan, different)), &aliases).is_err());
            assert_eq!(
                db.query_row("SELECT count(*) FROM warmup_tasks", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                3
            );
            drop(second);
            drop(db);
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
