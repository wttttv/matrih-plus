use crate::{adb, materials::library, warmup, Sessions};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Default)]
pub struct Runs(Mutex<HashMap<String, CancellationToken>>);

pub(crate) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS profile_leases(serial TEXT PRIMARY KEY, run TEXT NOT NULL, pid INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS profile_task_devices(task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,physical TEXT NOT NULL);
        CREATE TRIGGER IF NOT EXISTS task_recorded_device AFTER INSERT ON profile_task_devices
        WHEN NEW.physical<>'' BEGIN
            UPDATE warmup_tasks SET serial=NEW.physical WHERE id=NEW.task AND serial<>NEW.physical;
        END;

        CREATE TABLE IF NOT EXISTS profile_history(id INTEGER PRIMARY KEY, run TEXT NOT NULL UNIQUE,
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE, username TEXT NOT NULL COLLATE NOCASE,
        observed INTEGER NOT NULL DEFAULT(unixepoch()), metrics TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS profile_home(run TEXT PRIMARY KEY REFERENCES profile_history(run) ON DELETE CASCADE, warning TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS profile_account_history ON profile_history(account,username,id);").map_err(err)?;
    let mut stmt = db
        .prepare("SELECT DISTINCT pid FROM profile_leases")
        .map_err(err)?;
    let pids = stmt
        .query_map([], |row| row.get::<_, i32>(0))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    for pid in pids {
        if unsafe { libc::kill(pid, 0) } == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        {
            db.execute("DELETE FROM profile_leases WHERE pid=?", [pid])
                .map_err(err)?;
        }
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct Metric {
    raw: String,
    exact: Option<u64>,
}
#[derive(Deserialize, Serialize)]
struct Metrics {
    posts: Option<Metric>,
    followers: Metric,
    #[serde(default)]
    platform: Option<String>,
    following: Option<Metric>,
}

#[tauri::command]
pub async fn profile_history(app: AppHandle) -> Result<Vec<Value>> {
    library(app,|lib|{
        initialize(&lib.db)?;
        let mut stmt=lib.db.prepare("SELECT h.account,h.observed,h.metrics,coalesce(s.warning,'Return to Home unconfirmed') FROM profile_history h LEFT JOIN profile_home s USING(run) JOIN account a ON a.id=h.account WHERE h.username=ltrim(trim(a.username),'@') COLLATE NOCASE AND a.platform=coalesce(json_extract(h.metrics,'$.platform'),'instagram') ORDER BY h.id DESC").map_err(err)?;
        let rows=stmt.query_map([],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).map_err(err)?;
        rows.map(|row|{
            let (account,time,data,home)=row.map_err(err)?;
            let metrics:Metrics=serde_json::from_str(&data).map_err(err)?;
            let display=|m:Metric| json!({"raw":m.raw,"exact":m.exact.map(|n|n.to_string())});
            Ok(json!({"account":account,"time":time,"home":home,"metrics":{
                "posts":metrics.posts.map(display),"followers":display(metrics.followers),"following":metrics.following.map(display)
            }}))
        }).collect()
    }).await
}

#[derive(PartialEq)]
struct Target {
    platform: String,
    name: String,
    package: String,
    binding: String,
}
fn target(db: &Connection, id: i64, aliases: &[String]) -> Result<Target> {
    let (name,package,binding,platform):(String,String,String,String)=db.query_row(
        "SELECT coalesce(username,''),coalesce(nullif(trim(packagename),''),CASE platform WHEN 'threads' THEN 'com.instagram.barcelona' ELSE 'com.instagram.android' END),coalesce(device,''),platform
         FROM account WHERE id=? AND platform IN ('instagram','threads')",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(err)?.ok_or("No account binding")?;
    if !aliases.contains(&binding) {
        return Err("A designated phone is not available".into());
    }
    let count:i64=db.query_row("SELECT count(*) FROM account WHERE platform=? AND device IN(SELECT value FROM json_each(?))",params![platform,serde_json::to_string(aliases).map_err(err)?],|r|r.get(0)).map_err(err)?;
    if count != 1 {
        return Err("Several accounts of this platform are linked to the phone".into());
    }
    let name = name.trim().trim_start_matches('@').to_owned();
    if name.is_empty()
        || name.len() > 30
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._".contains(&c))
    {
        return Err("Incorrect username of the account".into());
    }
    if !package.contains('.')
        || !package
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
    {
        return Err("The Wrong Instagram Package".into());
    }
    Ok(Target {
        platform,
        name,
        package,
        binding,
    })
}

fn reserve(db: &mut Connection, id: i64, run: &str, aliases: &[String]) -> Result<Target> {
    warmup::queue::initialize(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let seen: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM profile_history WHERE run=?)",
            [run],
            |r| r.get(0),
        )
        .map_err(err)?;
    if seen {
        return Err("This measurement is already saved".into());
    }
    let target = target(&tx, id, aliases)?;
    for serial in aliases {
        let busy:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t LEFT JOIN profile_task_devices d ON t.id=d.task WHERE (t.serial=?1 OR d.physical=?1 OR (instr(t.serial,':')>0 AND d.physical IS NULL)) AND state IN('running','cancelling') UNION ALL SELECT 1 FROM profile_leases WHERE serial=?1)",[serial],|r|r.get(0)).map_err(err)?;
        if busy {
            return Err("Phone's busy".into());
        }
        tx.execute(
            "INSERT INTO profile_leases VALUES(?,?,?)",
            params![serial, run, std::process::id()],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(target)
}
fn active(token: &CancellationToken) -> Result<()> {
    if token.is_cancelled() {
        Err("Gathering stopped".into())
    } else {
        Ok(())
    }
}
async fn read_profile(port: u16, t: &Target, token: &CancellationToken) -> Result<Metrics> {
    let mut open = true;
    let mut message = "Profile didn't load".to_owned();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
    while tokio::time::Instant::now() < deadline {
        active(token)?;
        let request = json!({"action":"account_profile_stats","username":t.name,"package":t.package,"platform":t.platform,"open":open});
        let reply = warmup::rpc_with_timeout(port, request, 4).await?;
        if let Some(actual) = reply["mismatch"].as_str() {
            message = format!("Expected @{}open @{actual}", t.name);
        }
        if !open {
            if let Some(metrics) = reply.get("metrics") {
                let mut data: Metrics = serde_json::from_value(metrics.clone()).map_err(err)?;
                if t.platform == "instagram" && (data.posts.is_none() || data.following.is_none()) {
                    return Err("Incomplete Instagram performance".into());
                }
                data.platform = Some(t.platform.clone());
                return Ok(data);
            }
        }
        if reply["opened"] == true {
            open = false;
        }
        if let Some(reason) = reply["wait"].as_str() {
            message = reason.to_owned();
        }
        tokio::select! {
            _ = token.cancelled() => return Err("Gathering stopped".into()),
            _ = tokio::time::sleep(Duration::from_millis(400)) => {}
        }
    }
    Err(message)
}
async fn measure(
    app: &AppHandle,
    serial: &str,
    t: &Target,
    token: &CancellationToken,
) -> Result<Metrics> {
    for agent in [false, true] {
        active(token)?;
        adb::install_companion(app, serial, agent).await?;
    }
    active(token)?;
    adb::start_phone_agent(serial).await?;
    let port: u16 = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse()
    .map_err(err)?;
    let result = async {
        active(token)?;
        let version =
            || warmup::rpc_with_timeout(port, json!({"action":"profile_stats_version"}), 3);
        if version().await != Ok(json!(4)) {
            let _ = warmup::rpc_with_timeout(port, json!({"action":"stop"}), 3).await;
            for _ in 0..30 {
                if warmup::rpc_with_timeout(port, json!({"action":"ping"}), 1)
                    .await
                    .is_err()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            active(token)?;
            adb::start_phone_agent(serial).await?;
            if version().await != Ok(json!(4)) {
                return Err("Unable to launch updated statistics agent".into());
            }
        }
        active(token)?;
        let activity = if t.platform == "threads" {
            "com.instagram.barcelona.mainactivity.BarcelonaActivity"
        } else {
            "com.instagram.mainactivity.LauncherActivity"
        };
        let out = adb::run(
            Some(serial),
            &[
                "shell",
                "am",
                "start",
                "-n",
                &format!("{}/{activity}", t.package),
            ],
        )
        .await?;
        if out.contains("Error") || out.contains("Exception") {
            return Err(out);
        }
        read_profile(port, t, token).await
    }
    .await;
    let _ = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

fn foreground_is_home(resumed: &str, home: &str) -> bool {
    fn parts(component: &str) -> Option<(String, String)> {
        let (pkg, activity) = component
            .trim_matches(|c| c == '{' || c == '}')
            .split_once('/')?;
        if pkg.is_empty() || activity.is_empty() {
            return None;
        }
        let class = if activity.starts_with('.') {
            format!("{pkg}{activity}")
        } else {
            activity.to_owned()
        };
        Some((pkg.to_owned(), class))
    }
    let Some(expected) = parts(home) else {
        return false;
    };
    for marker in ["topResumedActivity", "mResumedActivity", "ResumedActivity:"] {
        let mut lines = resumed
            .lines()
            .filter(|line| line.trim_start().starts_with(marker))
            .peekable();
        if lines.peek().is_some() {
            return lines
                .all(|line| line.split_whitespace().find_map(parts).as_ref() == Some(&expected));
        }
    }
    false
}

async fn return_home(serial: &str) -> Result<()> {
    adb::run(Some(serial), &["shell", "input", "keyevent", "3"]).await?;
    let output = adb::run(
        Some(serial),
        &[
            "shell",
            "cmd",
            "package",
            "resolve-activity",
            "--brief",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.HOME",
        ],
    )
    .await?;
    let launcher = output
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.contains('/') && !line.contains(' '))
        .ok_or("Failed to identify the main screen application")?;
    for _ in 0..5 {
        let resumed=adb::run(Some(serial), &["shell","dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'"]).await?;
        if foreground_is_home(&resumed, launcher) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    Err("The main Android screen is not confirmed".into())
}

async fn collect(
    app: AppHandle,
    id: i64,
    serial: String,
    run: String,
    token: CancellationToken,
) -> Result<String> {
    let online = app.state::<adb::OnlineDevices>().0.lock().await.clone();
    if !online.contains(&serial) {
        return Err("Offline phone".into());
    }
    let cache = app.state::<adb::DeviceCache>();
    let entries = cache.0.lock().await;
    let physical = entries
        .iter()
        .find(|((s, _), _)| s == &serial)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| serial.clone());
    let mut aliases = vec![serial.clone(), physical.clone()];
    aliases.extend(
        entries
            .iter()
            .filter(|(_, v)| **v == physical)
            .map(|((s, _), _)| s.clone()),
    );
    drop(entries);
    aliases.sort();
    aliases.dedup();
    let keys = aliases.clone();
    let key = run.clone();
    let t = library(app.clone(), move |lib| {
        reserve(&mut lib.db, id, &key, &keys)
    })
    .await?;
    let mut began = false;
    let result = async {
        active(&token)?;
        began = true;
        let data = measure(&app, &serial, &t, &token).await?;
        let key = run.clone();
        let stop = token.clone();
        library(app.clone(), move |lib| {
            let tx = lib
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            if target(&tx, id, &aliases)? != t {
                return Err("Account binding has changed".into());
            }
            active(&stop)?;
            tx.execute(
                "INSERT INTO profile_history(run,account,username,metrics) VALUES(?,?,?,?)",
                params![key, id, t.name, serde_json::to_string(&data).map_err(err)?],
            )
            .map_err(err)?;
            tx.commit().map_err(err)
        })
        .await
    }
    .await;
    let home = if began {
        return_home(&serial).await
    } else {
        Ok(())
    };
    let warning = home
        .as_ref()
        .err()
        .map(|e| format!("Couldn't get back to Home: {e}"))
        .unwrap_or_default();
    let saved = result.is_ok();
    library(app, move |lib| {
        // Release the phone even when recording its Home outcome fails.
        let status = if saved {
            lib.db
                .execute(
                    "INSERT INTO profile_home(run,warning) VALUES(?,?)",
                    params![run, warning],
                )
                .map_err(err)
        } else {
            Ok(0)
        };
        lib.db
            .execute("DELETE FROM profile_leases WHERE run=?", [run])
            .map_err(err)?;
        status.map(|_| ()).map_err(|e| {
            format!("Measurement saved. Couldn't record the return result on Home: {e}")
        })
    })
    .await?;
    match (result, home) {
        (Ok(()), Ok(())) => Ok("Saved".into()),
        (Ok(()), Err(h)) => Ok(format!("Saved. Could not return to the Android home screen: {h}")),
        (Err(e), Ok(())) => Err(e),
        (Err(e), Err(h)) => Err(format!("{e}. Could not return to the Android home screen: {h}")),
    }
}

#[tauri::command]
pub async fn profile_collect(
    app: AppHandle,
    id: i64,
    serial: String,
    run: String,
) -> Result<String> {
    uuid::Uuid::parse_str(&run).map_err(err)?;
    let sessions = app.state::<Sessions>().inner().clone();
    let token = sessions.closing.child_token();
    active(&token)?;
    {
        let state = app.state::<Runs>();
        let mut runs = state.0.lock().map_err(err)?;
        if runs.contains_key(&run) {
            return Err("The collection is already underway".into());
        }
        runs.insert(run.clone(), token.clone());
    }
    let task = collect(app.clone(), id, serial, run.clone(), token);
    let result = sessions.tasks.spawn(task).await.map_err(err);
    app.state::<Runs>().0.lock().map_err(err)?.remove(&run);
    result?
}
#[tauri::command]
pub fn profile_stop(app: AppHandle, run: String) -> Result<()> {
    if let Some(token) = app.state::<Runs>().0.lock().map_err(err)?.get(&run) {
        token.cancel();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_requires_foremost_launcher_activity() {
        let home = "launcher/.Home";
        assert!(foreground_is_home(
            "mResumedActivity: ActivityRecord{31 u0 launcher/launcher.Home t1}",
            home
        ));
        assert!(!foreground_is_home("topResumedActivity=ActivityRecord{31 u0 insta/.Main t1}\nmResumedActivity: ActivityRecord{88 u0 launcher/.Home t2}",home));
        assert!(!foreground_is_home(
            "topResumedActivity=ActivityRecord{31 u0 launcher/.Recents t1}",
            home
        ));
    }

    #[tokio::test]
    async fn delayed_profile_uses_one_tap_then_read_only_requests() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let value = json!({"raw":"0","exact":0});
            for (open, reply) in [
                (true, json!({"opened":true})),
                (false, json!({"mismatch":"old.name"})),
                (false, json!({"wait":"Loading"})),
                (
                    false,
                    json!({"metrics":{"posts":value,"followers":{"raw":"1.2K"},"following":value}}),
                ),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream)
                    .read_line(&mut line)
                    .await
                    .unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["open"], open);
                assert_eq!(request["username"], "Ann");
                stream
                    .write_all(format!("{}\n", json!({"result":reply})).as_bytes())
                    .await
                    .unwrap();
            }
        });
        let t = Target {
            platform: "instagram".into(),
            name: "Ann".into(),
            package: "com.instagram.android".into(),
            binding: "usb".into(),
        };
        let result = read_profile(port, &t, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(result.posts.unwrap().exact, Some(0));
        assert_eq!(result.followers.exact, None);
        server.await.unwrap();
    }

    #[test]
    fn legacy_history_and_exclusive_device() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO account(id,email,pwd,username,device) VALUES(1,'','','Ann','usb')",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO account_analytics(platform,username,videos,hearts) VALUES('instagram','Ann',10,20)",[]).unwrap();
        let aliases = vec!["usb".to_owned(), "wifi".to_owned()];
        reserve(&mut db, 1, "a", &aliases).unwrap();
        assert!(matches!(reserve(&mut db,1,"b",&aliases),Err(e) if e=="Phone's busy"));
        db.execute("DELETE FROM profile_leases", []).unwrap();
        db.execute(
            "INSERT INTO warmup_tasks(serial,config,state,due) VALUES('wifi','{}','cancelling',0)",
            [],
        )
        .unwrap();
        assert!(matches!(reserve(&mut db,1,"c",&aliases),Err(e) if e=="Phone's busy"));
        assert_eq!(
            db.query_row("SELECT count(*) FROM profile_leases", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute("UPDATE warmup_tasks SET serial='192.0.2.1:5555'", [])
            .unwrap();
        assert!(matches!(reserve(&mut db,1,"unknown",&aliases),Err(e) if e=="Phone's busy"));
        db.execute("DELETE FROM warmup_tasks", []).unwrap();
        db.execute(
            "INSERT INTO profile_history(account,username,metrics,run) VALUES(1,'Ann','{}','seen')",
            [],
        )
        .unwrap();
        assert!(reserve(&mut db, 1, "seen", &aliases).is_err());
        db.execute(
            "INSERT INTO account(email,pwd,username,device) VALUES('','','another','wifi')",
            [],
        )
        .unwrap();
        assert!(matches!(reserve(&mut db,1,"d",&aliases),Err(e) if e.contains("Several accounts")));
        assert_eq!(
            db.query_row("SELECT videos+hearts FROM account_analytics", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            30
        );
    }
}
