use super::{
    assignment, err, json, library, params, steps, Access, AppHandle, Connection, Destination,
    OptionalExtension, Options, TransactionBehavior,
};
use crate::device_ops::switch_account::{
    binding, diagnosis, ensure_agent, foreground, open_app, profile_actions, scoped_selection,
    validate_binding, AgentRoute,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests {
    use super::super::{lifecycle, StepAction};
    use super::*;

    #[test]
    fn interrupted_message_verifies_only_in_new_session_without_another_permit() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::accounts::migrate(&mut db).unwrap();
        crate::warmup::queue::initialize(&db).unwrap();
        db.execute(
            "INSERT INTO account(id,email,pwd,username,device,packagename,platform)
            VALUES(8,'','','owner','REAL','com.fixture.ig','instagram')",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO warmup_tasks(serial,config,due,state) VALUES('REAL','{\"script\":\"super_marketing\"}',1,'running')",[]).unwrap();
        let parent = db.last_insert_rowid();
        let parent_session = db
            .query_row(
                "SELECT token FROM activity_session WHERE task=?",
                [parent],
                |r| r.get::<_, String>(0),
            )
            .unwrap();
        let options = serde_json::from_value(json!({"platform":"instagram"})).unwrap();
        let target=serde_json::from_value(json!({"account_id":8,"username":"owner","serial":"REAL","package":"com.fixture.ig","android_user":0})).unwrap();
        let action = config(options, target, "peer", Access::Direct, "hello".into()).unwrap();
        let job: Message = serde_json::from_value(action["campaign_message"].clone()).unwrap();
        let key = steps::Key {
            target_index: 0,
            repeat: 0,
            post: None,
            action: StepAction::Message,
        };
        let steps::Work::Run { task, session, .. } = steps::begin(
            &mut db,
            parent,
            &parent_session,
            &key,
            "REAL",
            action.clone(),
            false,
        )
        .unwrap() else {
            panic!("message was not started");
        };
        let old = Journal {
            task,
            session: &session,
            message: &job,
            verify: false,
        };
        let aliases = HashMap::new();
        let arm = json!({"event":"follow_back_permit","owner":"owner","recipient":"peer","operation":"message","payload":"hello",
            "proof":{"dialog":"thread1","ids":["before"]}});
        let mut foreign = arm.clone();
        foreign["recipient"] = json!("other");
        assert!(old.event(&mut db, &aliases, &foreign).is_err());
        let permit = old.event(&mut db, &aliases, &arm).unwrap();
        assert!(old.event(&mut db, &aliases, &arm).is_err());
        assert_eq!(
            db.query_row("SELECT count(*) FROM task_rows", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        db.execute(
            "UPDATE warmup_tasks SET state='cancelling' WHERE id=?",
            [parent],
        )
        .unwrap();
        let receipt = json!({"event":"follow_back_result","recipient":"peer","operation":"message","permit":permit,"outcome":"confirmed"});
        assert!(old.event(&mut db, &aliases, &receipt).is_err());
        lifecycle::recover(&mut db, &[]).unwrap();
        assert!(lifecycle::held(&db, parent).unwrap());
        assert_eq!(
            db.query_row("SELECT state FROM warmup_tasks WHERE id=?", [parent], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "uncertain"
        );
        db.execute(
            "UPDATE warmup_tasks SET state='running' WHERE id=?",
            [parent],
        )
        .unwrap();
        db.execute(
            "UPDATE activity_session SET token='new' WHERE task=?",
            [parent],
        )
        .unwrap();
        let steps::Work::Run {
            session: verification,
            ..
        } = steps::begin(&mut db, parent, "new", &key, "REAL", action, true).unwrap()
        else {
            panic!("verification was not started");
        };
        let check = Journal {
            task,
            session: &verification,
            message: &job,
            verify: true,
        };
        assert!(old.event(&mut db, &aliases, &receipt).is_err());
        assert!(check.event(&mut db, &aliases, &arm).is_err());
        let readback = json!({"event":"follow_back_readback","recipient":"peer","operation":"message","outcome":"confirmed"});
        assert_eq!(check.event(&mut db, &aliases, &readback).unwrap(), "ok");
        assert!(check.event(&mut db, &aliases, &readback).is_err());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM activity_log WHERE task_id=?",
                [parent],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS super_marketing_message_attempt (
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        platform TEXT NOT NULL, owner TEXT NOT NULL, recipient TEXT NOT NULL,
        session TEXT NOT NULL, permit TEXT NOT NULL UNIQUE, outcome TEXT NOT NULL, proof TEXT NOT NULL
    );
    CREATE UNIQUE INDEX IF NOT EXISTS super_marketing_message_hold
        ON super_marketing_message_attempt(platform,owner,recipient) WHERE outcome='armed';
    CREATE TRIGGER IF NOT EXISTS super_marketing_message_hold_delete BEFORE DELETE ON warmup_tasks
    WHEN EXISTS(SELECT 1 FROM super_marketing_message_attempt WHERE task=OLD.id AND outcome='armed')
    BEGIN SELECT RAISE(ABORT,'First, check the retained message'); END;").map_err(err)
}

#[derive(Clone, Deserialize, Serialize)]
struct Message {
    options: Options,
    target: Destination,
    recipient: String,
    access: Access,
    text: String,
}

impl Message {
    fn checked(&self) -> Result<(), String> {
        self.options.clone().checked()?;
        if self.recipient == self.target.username
            || assignment::normalized_handle(&self.recipient).as_deref() != Some(&self.recipient)
        {
            return Err("Target message profile not confirmed".into());
        }
        if self.text.trim().is_empty() || self.text.len() > 4200 || self.text.contains('\0') {
            return Err("The text of the message should contain from 1 to 4200 bytes".into());
        }
        Ok(())
    }
}

pub(super) fn config(
    options: Options,
    target: Destination,
    recipient: &str,
    access: Access,
    text: String,
) -> Result<Value, String> {
    let message = Message {
        options,
        target,
        recipient: recipient.to_owned(),
        access,
        text,
    };
    message.checked()?;
    Ok(
        json!({"script":"super_marketing_message","platform":message.options.platform,
        "package":message.target.package,"username":message.target.username,"campaign_message":message}),
    )
}

fn active(db: &Connection, task: i64, session: &str, message: &Message) -> Result<(), String> {
    steps::guard_parent(db, task)?;
    let stored = db.query_row("SELECT json_extract(t.config,'$.campaign_message') FROM warmup_tasks t
        JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=? AND t.state='running' AND t.serial=?
        AND json_extract(t.config,'$.script')='super_marketing_message'", params![task, session, message.target.serial],
        |row| row.get::<_, String>(0)).optional().map_err(err)?;
    if stored
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .as_ref()
        != Some(&json!(message))
    {
        return Err("Message stopped or assignment changed".into());
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    dialog: String,
    ids: Vec<String>,
}

impl Proof {
    fn read(value: Value) -> Result<Self, String> {
        let proof: Self = serde_json::from_value(value).map_err(err)?;
        if proof.dialog.is_empty()
            || proof.dialog.len() > 128
            || proof.ids.len() > 240
            || proof.ids.iter().any(|id| id.is_empty() || id.len() > 200)
            || proof.ids.iter().collect::<HashSet<_>>().len() != proof.ids.len()
        {
            return Err("Photo of correspondence not confirmed".into());
        }
        Ok(proof)
    }
}

fn held(db: &Connection, task: i64, message: &Message) -> Result<Option<Value>, String> {
    let proof = db
        .query_row(
            "SELECT proof FROM super_marketing_message_attempt WHERE task=? AND outcome='armed'",
            [task],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    proof.map(|raw| Ok(json!({"payload":message.text,"proof":Proof::read(serde_json::from_str(&raw).map_err(err)?)?}))).transpose()
}

struct Journal<'a> {
    task: i64,
    session: &'a str,
    message: &'a Message,
    verify: bool,
}

impl Journal<'_> {
    fn arm(&self, db: &Connection, frame: &Value) -> Result<String, String> {
        let message = self.message;
        let proof = Proof::read(frame["proof"].clone())?;
        let conflict = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM super_marketing_message_attempt
            WHERE task<>? AND platform=? AND owner=? AND recipient=? AND outcome='armed')",
                params![
                    self.task,
                    message.options.platform.name(),
                    message.target.username,
                    message.recipient
                ],
                |row| row.get::<_, bool>(0),
            )
            .map_err(err)?;
        if conflict {
            return Err("First, check the withheld message to that recipient".into());
        }
        let permit = uuid::Uuid::new_v4().to_string();
        let count = db.execute("INSERT INTO super_marketing_message_attempt(task,platform,owner,recipient,session,permit,outcome,proof)
            VALUES(?,?,?,?,?,?,'armed',?) ON CONFLICT(task) DO UPDATE SET session=excluded.session,permit=excluded.permit,
            outcome='armed',proof=excluded.proof WHERE outcome='not_tapped' AND session<>excluded.session",
            params![self.task,message.options.platform.name(),message.target.username,message.recipient,self.session,permit,
                serde_json::to_string(&proof).map_err(err)?]).map_err(err)?;
        if count != 1 {
            return Err("There is already a tolerance or result for the message".into());
        }
        Ok(permit)
    }

    fn receipt(&self, db: &Connection, frame: &Value) -> Result<String, String> {
        let outcome = frame["outcome"].as_str().unwrap_or_default();
        if !matches!(outcome, "confirmed" | "not_tapped" | "uncertain")
            || self.verify && outcome != "confirmed"
        {
            return Err("Report result unconfirmed".into());
        }
        let count = db.execute("UPDATE super_marketing_message_attempt SET outcome=? WHERE task=? AND outcome='armed'
            AND ((? AND session<>?) OR (NOT ? AND session=? AND permit=?))",
            params![if outcome=="uncertain" {"armed"} else {outcome},self.task,self.verify,self.session,self.verify,self.session,frame["permit"].as_str()]).map_err(err)?;
        if count != 1 {
            return Err("Admission of the communication is out of date".into());
        }
        if outcome == "confirmed" {
            let message = self.message;
            db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
                SELECT ?,?,'message',?,parent,'super_marketing','success' FROM super_marketing_step WHERE task=?",
                params![message.target.serial,message.options.platform.name(),message.recipient,self.task]).map_err(err)?;
        }
        Ok("ok".into())
    }

    fn event(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        frame: &Value,
    ) -> Result<String, String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let message = self.message;
        active(&tx, self.task, self.session, message)?;
        binding(&tx, message.options.platform, aliases, &message.target)?;
        let event = frame["event"].as_str().unwrap_or_default();
        if event.starts_with("profile_action_")
            && (frame["owner"] != message.target.username || frame["operation"] != "follow")
        {
            return Err("The perpetrator has changed".into());
        }
        let matches_target = frame["recipient"] == message.recipient;
        let answer = match event {
            "follow_back_continue" => "ok".into(),
            "profile_action_continue" if matches_target => "ok".into(),
            "profile_action_switch" if matches_target && !self.verify => "permit".into(),
            "profile_action_navigate" if matches_target && message.access == Access::Direct => {
                "ok".into()
            }
            "profile_action_restart"
                if matches_target && !self.verify && message.access == Access::Search =>
            {
                "ok".into()
            }
            "follow_back_message_text" if matches_target && !self.verify => {
                json!({"text":message.text}).to_string()
            }
            "follow_back_permit"
                if matches_target
                    && !self.verify
                    && frame["owner"] == message.target.username
                    && frame["operation"] == "message"
                    && frame["payload"] == message.text =>
            {
                self.arm(&tx, frame)?
            }
            "follow_back_result" | "follow_back_readback"
                if matches_target
                    && frame["operation"] == "message"
                    && self.verify == (event == "follow_back_readback") =>
            {
                self.receipt(&tx, frame)?
            }
            _ => return Err("Unknown step of campaign message".into()),
        };
        tx.commit().map_err(err)?;
        Ok(answer)
    }
}

pub(super) fn settle(
    db: &Connection,
    id: i64,
    fallback: &str,
    detail: &str,
) -> Result<(String, String), String> {
    let outcome = db
        .query_row(
            "SELECT outcome FROM super_marketing_message_attempt WHERE task=?",
            [id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    let result = match outcome.as_deref() {
        Some("confirmed") => ("completed", "Personal message confirmed"),
        Some("armed") => (
            "uncertain",
            "Personal message awaits verification without resending",
        ),
        Some("not_tapped") => ("failed", "Sending wasn't pressed"),
        _ => (
            if fallback == "completed" {
                "failed"
            } else {
                fallback
            },
            detail,
        ),
    };
    Ok((result.0.into(), result.1.into()))
}

pub(super) async fn execute(
    app: &AppHandle,
    task: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    let message: Message =
        serde_json::from_value(config["campaign_message"].clone()).map_err(err)?;
    message.checked()?;
    let state = library(app.clone(), {
        let (key, snapshot) = (session.to_owned(), message.clone());
        move |lib| {
            active(&lib.db, task, &key, &snapshot)?;
            held(&lib.db, task, &snapshot)
        }
    })
    .await?;
    let verify = state.is_some();
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&message.target.serial)).await?;
    let device = devices
        .first()
        .ok_or("Device or work profile not available")?;
    let route = AgentRoute {
        port: crate::adb::server_port(),
        transport_id: device.device.transport_id,
    };
    let run = async {
        validate_binding(app, device, &message.options, &message.target).await?;
        ensure_agent(
            app,
            device,
            &message.options,
            &message.target,
            route,
            stop,
            super::AGENT_VERSION,
        )
        .await?;
        open_app(device, &message.target.package).await?;
        let (read, mut write) = tokio::io::split(route.connect().await?);
        let request = json!({"action":"super_marketing_message","platform":message.options.platform,
            "package":message.target.package,"username":message.target.username,"android_user":message.target.android_user,
            "method":message.options.switch_account_method,"operation":"follow","recipient":message.recipient,
            "access_method":message.access,"verify":verify,"held":state});
        write
            .write_all(format!("{request}\n").as_bytes())
            .await
            .map_err(err)?;
        let mut read = BufReader::new(read);
        let mut navigation = false;
        let mut restarted = false;
        loop {
            let frame: Value =
                serde_json::from_slice(&diagnosis::read_frame(&mut read).await?).map_err(err)?;
            if let Some(error) = frame["error"].as_str() {
                return Err(error.into());
            }
            if frame["event"].is_null() {
                return match frame["result"].as_str() {
                    Some("confirmed") => Ok("Personal message confirmed".into()),
                    Some("existing_draft") => Err("There's already a draft in the correspondence".into()),
                    _ => Err("Personal message not confirmed".into()),
                };
            }
            let event = frame["event"].as_str().unwrap_or_default().to_owned();
            if event != "profile_action_continue" && event != "follow_back_continue" {
                validate_binding(app, device, &message.options, &message.target).await?;
                foreground(device, &message.target.package).await?;
            }
            if (event == "profile_action_navigate" && navigation)
                || (event == "profile_action_restart" && restarted)
            {
                return Err("The profile was already open".into());
            }
            let aliases = assignment::device_aliases(app).await;
            let (key, snapshot) = (session.to_owned(), message.clone());
            let answer = library(app.clone(), move |lib| {
                Journal {
                    task,
                    session: &key,
                    message: &snapshot,
                    verify,
                }
                .event(&mut lib.db, &aliases, &frame)
            })
            .await?;
            if event == "profile_action_navigate" {
                profile_actions::open_profile(
                    device,
                    &message.target,
                    message.options.platform,
                    &message.recipient,
                )
                .await?;
                navigation = true;
            }
            if event == "profile_action_restart" {
                open_app(device, &message.target.package).await?;
                restarted = true;
            }
            write
                .write_all(format!("{answer}\n").as_bytes())
                .await
                .map_err(err)?;
        }
    };
    tokio::select! { biased;
        _ = stop.cancelled() => Err("Campaign halted".into()),
        result = tokio::time::timeout(Duration::from_secs(180), run) => result.map_err(|_|"Android confirmed the message on time".to_owned())?,
    }
}
