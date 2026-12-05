use super::{
    config::{Channel, Config, Profile},
    desk::{self, Outbound, Owner, SendState, Target},
    err, profiles,
    rules::{self, Input},
    schedule::{Account, Round},
};
use crate::{
    adb,
    materials::library,
    warmup::{self, Platform},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
struct Incoming {
    target: Target,
    text: String,
    #[serde(default)]
    has_media: bool,
    #[serde(default)]
    already_answered: bool,
    #[serde(default)]
    context: Vec<String>,
}

impl Incoming {
    fn fingerprint(&self) -> String {
        // A neighbouring bubble or an optional preview may disappear when the
        // viewport changes. Neither constitutes evidence of a new inbound event.
        let material = json!([
            self.target.channel,
            rules::normalize(&self.text),
            self.has_media
        ]);
        format!("{:x}", Sha256::digest(material.to_string()))
    }
}

#[derive(Default)]
struct Counts {
    dm: [u32; 3],
    comments: [u32; 3],
}

struct Runner<'a> {
    app: &'a AppHandle,
    serial: &'a str,
    round: &'a Round,
    task: i64,
    session: &'a str,
    stop: &'a CancellationToken,
    port: u16,
    host_user: Option<&'a str>,
}

impl Runner<'_> {
    async fn call(
        &self,
        action: &str,
        package: &str,
        data: Value,
        seconds: u64,
    ) -> Result<Value, String> {
        tokio::select! {
            biased;
            _=self.stop.cancelled()=>Err("cancel".into()),
            response=warmup::rpc_with_timeout(self.port,json!({"action":"auto_reply_phone","step":action,
                "package":package,"platform":self.round.platform,"data":data}),seconds)=>response,
        }
    }

    async fn owner(&self, account: &Account) -> Result<Owner, String> {
        if account.package.is_empty()
            || !account
                .package
                .split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        {
            return Err("Incorrect autoresponse account package".into());
        }
        match self.round.platform {
            Platform::Instagram => {
                warmup::prepare_instagram_for_user(
                    self.serial,
                    self.port,
                    &account.package,
                    0,
                    "en",
                    account.username.as_deref(),
                    "profile",
                    false,
                    self.host_user,
                )
                .await?
            }
            Platform::Threads => {
                warmup::threads::prepare(
                    self.serial,
                    self.port,
                    &account.package,
                    0,
                    "en",
                    account.username.as_deref(),
                    "profile",
                )
                .await?
            }
        }
        let identity = self
            .call("owner", &account.package, Value::Null, 35)
            .await?;
        let current = identity
            .as_str()
            .and_then(desk::normalize_handle)
            .ok_or("I was unable to read the open account")?;
        if account
            .username
            .as_ref()
            .is_some_and(|username| username != &current)
        {
            return Err("Another account has been opened. Round is stopped".into());
        }
        Ok(Owner {
            profile_id: self.round.profile_id,
            platform: self.round.platform,
            account_username: current,
            serial: self.round.physical.clone(),
            package: account.package.clone(),
        })
    }

    async fn send(
        &self,
        owner: &Owner,
        message: Outbound,
        scope: Option<(i64, i64)>,
    ) -> Result<bool, String> {
        let mut target = message.target;
        if scope.is_none() {
            target.message_key.clear();
        }
        let id = message.id;
        let prepared = self
            .call(
                "prepare_send",
                &owner.package,
                json!({"id":id,"target":target,"text":message.text}),
                50,
            )
            .await;
        if prepared.as_ref().ok().and_then(Value::as_bool) != Some(true) {
            let error = prepared
                .err()
                .unwrap_or_else(|| "Response field or recipient not confirmed".into());
            return Err(error);
        }
        let task = self.task;
        let session = self.session.to_owned();
        let manual = self.round.manual_conversation;
        let permit = library(self.app.clone(), move |lib| {
            desk::arm(&mut lib.db, id, task, &session, scope, manual)
        })
        .await?;
        let Some(permit) = permit else {
            return Ok(false);
        };
        // This call is a single terminal operation. A broken connection is an
        // unknown outcome and may never issue a second click for the same row.
        let sent = self
            .call(
                "commit_send",
                &owner.package,
                json!({"id":id,"permit":permit}),
                38,
            )
            .await;
        let (status, detail) = match sent.as_ref().ok().and_then(Value::as_str) {
            Some("sent") => (SendState::Sent, String::new()),
            Some("not_tapped") => (
                SendState::FailedBeforeTap,
                "The sending button is now unavailable".into(),
            ),
            _ => (
                SendState::Uncertain,
                sent.err()
                    .unwrap_or_else(|| "No response to the delivery received".into()),
            ),
        };
        let acknowledged = library(self.app.clone(), move |lib| {
            desk::acknowledge(&mut lib.db, id, &permit, status, &detail)
        })
        .await?;
        profiles::changed(self.app);
        let confirmed = acknowledged && matches!(status, SendState::Sent);
        if confirmed && message.like && !self.stop.is_cancelled() {
            let _ = self
                .call("like_comment", &owner.package, json!({"target":target}), 12)
                .await;
        }
        Ok(confirmed)
    }

    async fn consume(
        &self,
        owner: &Owner,
        profile: &Profile,
        config: &Config,
        revision: i64,
        item: Incoming,
        counts: &mut [u32; 3],
    ) -> Result<(), String> {
        if item.already_answered || item.target.thread_key.trim().is_empty() {
            return Ok(());
        }
        let fingerprint = item.fingerprint();
        let target = item.target;
        if desk::normalize_handle(&target.peer_username).is_none()
            || target.peer_username == owner.account_username
        {
            return Ok(());
        }
        let input = Input {
            channel: target.channel,
            text: item.text,
            has_media: item.has_media,
            peer_username: target.peer_username.clone(),
            sender_username: owner.account_username.clone(),
            context: item.context,
        };
        let usage = library(self.app.clone(), {
            let (owner, target, fingerprint) = (owner.clone(), target.clone(), fingerprint.clone());
            move |lib| {
                if desk::seen(&lib.db, &owner, &target, &fingerprint)? {
                    Ok(None)
                } else {
                    desk::usage(&lib.db, &owner, &target).map(Some)
                }
            }
        })
        .await?;
        let Some(usage) = usage else {
            return Ok(());
        };
        let outcome = rules::decide(self.app.clone(), config, &input, &usage, true).await;
        let task = self.task;
        let session = self.session.to_owned();
        let recorded = library(self.app.clone(), {
            let (owner, profile) = (owner.clone(), profile.clone());
            move |lib| {
                desk::record(
                    &mut lib.db,
                    &owner,
                    &target,
                    &input,
                    &fingerprint,
                    outcome,
                    &profile,
                    revision,
                    task,
                    &session,
                )
            }
        })
        .await?;
        counts[0] += u32::from(recorded.new);
        counts[2] += u32::from(recorded.handoff);
        if recorded.new {
            profiles::changed(self.app);
        }
        if recorded.handoff && config.handoff.notify && !profile.dry_run {
            let _ = self.app.emit(
                "NOTIFY",
                json!({"message": "Responsibility: The operator needs a response", "timeout":4000}),
            );
        }

        let scope = profile.id.map(|id| (id, revision));
        let mut previous_sent = true;
        for reply in recorded.messages {
            if !previous_sent {
                break;
            }
            let wait = warmup::choose(
                config.pacing.reply_delay.min_secs,
                config.pacing.reply_delay.max_secs,
            );
            tokio::select! { biased; _=self.stop.cancelled()=>return Err("cancel".into()), _=sleep(Duration::from_secs(wait))=>{} }
            previous_sent = self.send(owner, reply, scope).await?;
            if previous_sent {
                counts[1] += 1;
            }
        }
        Ok(())
    }

    async fn scan(
        &self,
        owner: &Owner,
        channel: Channel,
        config: &Config,
    ) -> Result<Vec<Incoming>, String> {
        let options = match channel {
            Channel::Dm => serde_json::to_value(&config.dm),
            Channel::Comment => serde_json::to_value(&config.comment),
        }
        .map_err(err)?;
        let value = self
            .call(
                "scan",
                &owner.package,
                json!({"channel":channel,"options":options}),
                160,
            )
            .await?;
        let rows: Vec<Incoming> = serde_json::from_value(value).map_err(err)?;
        if rows.iter().any(|item| item.target.channel != channel) {
            return Err("Received data from another channel".into());
        }
        Ok(rows)
    }

    async fn scan_round(
        &self,
        owner: &Owner,
        profile: &Profile,
        config: &Config,
        revision: i64,
        counts: &mut Counts,
    ) -> Result<(), String> {
        if config.dm.enabled {
            for item in self
                .scan(owner, Channel::Dm, config)
                .await?
                .into_iter()
                .take(config.dm.max_threads_per_round)
            {
                self.consume(owner, profile, config, revision, item, &mut counts.dm)
                    .await?;
            }
        }
        if config.comment.enabled {
            let items = self.scan(owner, Channel::Comment, config).await?;
            let needs_baseline = library(self.app.clone(), {
                let (owner, config) = (owner.clone(), config.clone());
                move |lib| desk::baseline(&lib.db, &owner, &config)
            })
            .await?;
            if needs_baseline {
                let entries = items
                    .into_iter()
                    .map(|item| {
                        let fingerprint = item.fingerprint();
                        (item.target, fingerprint)
                    })
                    .collect::<Vec<_>>();
                let (owner, task, session) = (owner.clone(), self.task, self.session.to_owned());
                library(self.app.clone(), move |lib| {
                    desk::record_baseline(&mut lib.db, &owner, &entries, revision, task, &session)
                })
                .await?;
            } else {
                for item in items.into_iter().take(config.comment.max_replies_per_round) {
                    self.consume(owner, profile, config, revision, item, &mut counts.comments)
                        .await?;
                }
            }
        }
        Ok(())
    }

    async fn automatic(&self) -> Result<(), String> {
        let id = self.round.profile_id.ok_or("Round not linked to profile")?;
        let revision = self
            .round
            .profile_revision
            .ok_or("No version of round settings")?;
        let valid=library(self.app.clone(),move |lib| {
            let current=lib.db.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_profile WHERE id=? AND revision=? AND enabled=1)",params![id,revision],|r|r.get::<_,bool>(0)).map_err(err)?;
            if !current || profiles::paused(&lib.db)? { return Ok(None); }
            let profile=profiles::get(&lib.db,id)?;
            let config=Config::decode(profile.config.clone())?;
            Ok(Some((profile,config)))
        }).await?;
        let Some((profile, config)) = valid else {
            return Ok(());
        };
        let mut succeeded = false;
        let mut cancelled = false;
        let mut last_error = None;
        for account in &self.round.accounts {
            if self.stop.is_cancelled() {
                cancelled = true;
                break;
            }
            let start = chrono::Utc::now().timestamp();
            let mut counts = Counts::default();
            let mut username = account.username.clone().unwrap_or_default();
            let result = match self.owner(account).await {
                Ok(owner) => {
                    username = owner.account_username.clone();
                    self.scan_round(&owner, &profile, &config, revision, &mut counts)
                        .await
                }
                Err(e) => Err(e),
            };
            let (result_code, note) = match result {
                _ if self.stop.is_cancelled() => {
                    cancelled = true;
                    ("stopped", "Round stopped".into())
                }
                Ok(()) => {
                    succeeded = true;
                    (
                        if counts.dm[0] + counts.comments[0] > 0 {
                            "ok"
                        } else {
                            "no_unread"
                        },
                        String::new(),
                    )
                }
                Err(error) => {
                    last_error = Some(error.clone());
                    ("failed", error)
                }
            };
            let (task, serial, platform) = (
                self.task,
                self.round.physical.clone(),
                self.round.platform.name(),
            );
            let session = self.session.to_owned();
            let threshold = config.limits.pause_after_failed_rounds;
            let updated=library(self.app.clone(),move |lib| {
                let tx=lib.db.transaction().map_err(err)?;
                let exists=tx.query_row("SELECT EXISTS(SELECT 1 FROM auto_reply_profile WHERE id=?)",[id],|r|r.get::<_,bool>(0)).map_err(err)?;
                if !exists || !desk::task_active(&tx,task,&session)? { return Ok(false); }
                tx.execute("INSERT INTO auto_reply_run(task_id,profile_id,serial,platform,account_username,dm_new,dm_replied,dm_handoff,cm_new,cm_replied,cm_handoff,result,note,started_at,finished_at)
                    VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,unixepoch())",params![task,id,serial,platform,username,counts.dm[0],counts.dm[1],counts.dm[2],counts.comments[0],counts.comments[1],counts.comments[2],result_code,note,start]).map_err(err)?;
                if result_code=="failed" {
                    tx.execute("INSERT INTO auto_reply_device_state(profile,platform,serial,consecutive_failures) VALUES(?,?,?,1)
                        ON CONFLICT(profile,platform,serial) DO UPDATE SET consecutive_failures=consecutive_failures+1",params![id,platform,serial]).map_err(err)?;
                } else if matches!(result_code,"ok"|"no_unread") {
                    tx.execute("UPDATE auto_reply_device_state SET consecutive_failures=0 WHERE profile=? AND platform=? AND serial=?",params![id,platform,serial]).map_err(err)?;
                }
                let alarm=tx.execute("UPDATE auto_reply_device_state SET paused=1 WHERE profile=? AND platform=? AND serial=? AND paused=0 AND consecutive_failures>=?",
                    params![id,platform,serial,threshold]).map_err(err)? > 0;
                if alarm {tx.execute("INSERT INTO auto_reply_run(task_id,profile_id,serial,platform,result,note,started_at,finished_at)
                    VALUES(?,?,?,?,'paused','Too many mistakes in a row',unixepoch(),unixepoch())",params![task,id,serial,platform]).map_err(err)?;}
                tx.commit().map_err(err)?;
                Ok(alarm)
            }).await?;
            profiles::changed(self.app);
            if updated || cancelled {
                break;
            }
        }
        if succeeded || cancelled {
            Ok(())
        } else {
            last_error.map_or(Ok(()), Err)
        }
    }

    async fn manual(&self, id: i64) -> Result<(), String> {
        let aliases = crate::warmup::assignment::device_aliases(self.app).await;
        let aliases = serde_json::to_string(&aliases).map_err(err)?;
        let (expected, rows) = library(self.app.clone(), move |lib| {
            desk::canonicalize_devices(&lib.db, &aliases)?;
            desk::manual(&lib.db, id)
        })
        .await?;
        if rows.is_empty() {
            return Ok(());
        }
        let account = self
            .round
            .accounts
            .first()
            .ok_or("Not selected account for manual response")?;
        let owner = match self.owner(account).await {
            Ok(owner)
                if owner.account_username == expected.account_username
                    && owner.package == expected.package
                    && owner.serial == expected.serial =>
            {
                owner
            }
            Ok(_) => return Err("The address of the manual response has changed".into()),
            Err(e) => return Err(e),
        };
        let mut last_error = None;
        for reply in rows {
            if self.stop.is_cancelled() {
                return Err("cancel".into());
            }
            let msg = reply.id;
            if let Err(error) = self.send(&owner, reply, None).await {
                if self.stop.is_cancelled() {
                    return Err(error);
                }
                let detail = error.clone();
                library(self.app.clone(),move|lib| {
                    lib.db.execute("UPDATE auto_reply_message SET state='failed',error=? WHERE id=? AND state='pending'",params![detail,msg]).map_err(err)?;
                    Ok(())
                }).await?;
                profiles::changed(self.app);
                last_error = Some(error);
            }
        }
        last_error.map_or(Ok(()), Err)
    }
}

pub(crate) async fn execute(
    app: &AppHandle,
    task: i64,
    serial: &str,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    let mut round: Round = serde_json::from_value(config).map_err(err)?;
    let aliases = crate::warmup::assignment::device_aliases(app).await;
    if let Some(physical) = aliases.get(&round.physical) {
        round.physical = physical.clone();
    }
    let actual = aliases.get(serial).map(String::as_str).unwrap_or(serial);
    if round.physical != actual {
        return Err("The physical structure of the auto-response task has changed".into());
    }
    let (_, host_user) = crate::task_settings::work_users(app, serial).await?;
    for agent in [false, true] {
        tokio::select! {biased; _=stop.cancelled()=>return Ok(()), result=adb::install_companion(app,serial,agent)=>result?}
    }
    adb::start_phone_agent(serial).await?;
    let port = adb::run(
        Some(serial),
        &["forward", "tcp:0", "localabstract:local.matrih.plus.agent"],
    )
    .await?
    .parse::<u16>()
    .map_err(err)?;
    let runner = Runner {
        app,
        serial,
        round: &round,
        task,
        session,
        stop,
        port,
        host_user: host_user.as_deref(),
    };
    let run = async {
        if warmup::rpc_with_timeout(port, json!({"action":"auto_reply_version"}), 6).await
            != Ok(json!(1))
        {
            return Err("The installed agent does not support auto-response".into());
        }
        match round.manual_conversation {
            Some(id) => runner.manual(id).await,
            None => runner.automatic().await,
        }
    };
    let result = tokio::select! {biased; _=stop.cancelled()=>Ok(()), outcome=run=>outcome};
    let _ = adb::run(
        Some(serial),
        &["forward", "--remove", &format!("tcp:{port}")],
    )
    .await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        net::TcpListener,
    };

    #[test]
    fn lost_visual_context_does_not_make_a_second_event() {
        let first: Incoming = serde_json::from_value(json!({
            "text":"  Hello there ", "has_media":false,
            "target":{"channel":"dm","thread_key":"peer","peer_username":"peer","message_key":"earlier bubble is visible"},
            "context":["previous","Hello there"]
        })).unwrap();
        let clipped: Incoming = serde_json::from_value(json!({
            "text":"hello there", "has_media":false,
            "target":{"channel":"dm","thread_key":"peer","peer_username":"peer","message_key":"only last bubble is visible"},
            "context":["Hello there"]
        })).unwrap();
        assert_eq!(first.fingerprint(), clipped.fingerprint());
        assert_ne!(first.target.message_key, clipped.target.message_key);
    }

    #[tokio::test]
    async fn disconnected_send_rpc_never_taps_twice() {
        for tapped in [false, true] {
            let mut db = Connection::open_in_memory().unwrap();
            crate::warmup::queue::initialize(&db).unwrap();
            db.execute(
                "INSERT INTO warmup_tasks VALUES(1,'fixture','{}',0,'running','',0,NULL)",
                [],
            )
            .unwrap();
            let target = serde_json::to_string(&desk::dm_target("peer", "").unwrap()).unwrap();
            db.execute("INSERT INTO auto_reply_conversation(id,platform,account_username,serial,package,channel,thread_key,create_time,update_time,target_json)
                VALUES(1,'threads','owner','fixture','com.instagram.barcelona','dm','peer',0,0,?)",[target]).unwrap();
            db.execute("INSERT INTO auto_reply_message(id,conversation_id,direction,text,source,state,create_time)
                VALUES(1,1,'out','reply','human','pending',0)",[]).unwrap();
            let session: String = db
                .query_row("SELECT token FROM activity_session WHERE task=1", [], |r| {
                    r.get(0)
                })
                .unwrap();
            let permit = desk::arm(&mut db, 1, 1, &session, None, Some(1))
                .unwrap()
                .unwrap();
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let count = Arc::new(AtomicUsize::new(0));
            let clicks = count.clone();
            let server = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(socket).read_line(&mut line).await.unwrap();
                let req: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(req["step"], "commit_send");
                if tapped {
                    clicks.fetch_add(1, Ordering::Relaxed);
                }
                assert!(
                    tokio::time::timeout(Duration::from_millis(80), listener.accept())
                        .await
                        .is_err()
                );
            });
            let answer = warmup::rpc_with_timeout(
                port,
                json!({"action":"auto_reply_phone","step":"commit_send",
                "data":{"id":1,"permit":permit}}),
                1,
            )
            .await;
            assert!(answer.is_err());
            server.await.unwrap();
            assert_eq!(count.load(Ordering::Relaxed), usize::from(tapped));

            // Simulate losing the entire worker before it can acknowledge.
            desk::recover(&mut db, &[]).unwrap();
            assert!(desk::manual(&db, 1).unwrap().1.is_empty());
            assert!(desk::arm(&mut db, 1, 1, &session, None, Some(1))
                .unwrap()
                .is_none());
            assert!(!desk::acknowledge(&mut db, 1, &permit, SendState::Sent, "late").unwrap());
        }
    }
}
