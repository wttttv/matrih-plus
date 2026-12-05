use super::*;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS profile_action_attempt(
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        account INTEGER NOT NULL, recipient TEXT NOT NULL, session TEXT NOT NULL, permit TEXT UNIQUE,
        outcome TEXT NOT NULL, confirm_used INTEGER NOT NULL DEFAULT 0);
        CREATE UNIQUE INDEX IF NOT EXISTS profile_action_armed_target
        ON profile_action_attempt(account,recipient) WHERE outcome='armed';
        CREATE TRIGGER IF NOT EXISTS profile_action_hold_delete BEFORE DELETE ON warmup_tasks
        WHEN EXISTS(SELECT 1 FROM profile_action_attempt WHERE task=OLD.id AND outcome='armed')
        BEGIN SELECT RAISE(ABORT,'First, check the retained result'); END;").map_err(err)
}

pub(super) fn active(db: &Connection, id: i64, session: &str, job: &Job) -> Result<(), String> {
    let value = db.query_row("SELECT json_extract(t.config,'$.profile_action'),
        json_type(t.config,'$.super_marketing_parent')='integer' FROM warmup_tasks t
        JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=? AND t.state='running'
        AND t.serial=? AND json_extract(t.config,'$.script')=?",
        params![id, session, job.target.serial, job.action.name()],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<bool>>(1)?.unwrap_or(false)))).optional().map_err(err)?;
    let (raw, campaign_step) = value.ok_or("The task is stopped or the assignment has changed")?;
    if serde_json::from_str::<Value>(&raw).ok().as_ref() != Some(&json!(job)) {
        return Err("The task is stopped or the assignment has changed".into());
    }
    if campaign_step { super::super::super_marketing::guard_step_parent(db, id)?; }
    Ok(())
}

fn state(db: &Connection, id: i64) -> Result<Option<String>, String> {
    db.query_row("SELECT outcome FROM profile_action_attempt WHERE task=?", [id], |row| row.get(0)).optional().map_err(err)
}

pub(super) fn armed(db: &Connection, id: i64) -> Result<bool, String> {
    Ok(state(db, id)?.as_deref() == Some("armed"))
}

pub(super) struct Journal<'a> {
    pub id: i64,
    pub session: &'a str,
    pub job: &'a Job,
    pub verify: bool,
}

impl Journal<'_> {
    pub fn event(&self, db: &mut Connection, aliases: &HashMap<String, String>, fields: &Value) -> Result<String, String> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        active(&tx, self.id, self.session, self.job)?;
        binding(&tx, self.job.options.platform, aliases, &self.job.target)?;
        if fields["owner"] != self.job.target.username || fields["recipient"] != self.job.recipient ||
            fields["operation"] != self.job.action.name() {
            return Err("The performer, purpose or action has changed".into());
        }
        let answer = match fields["event"].as_str() {
            Some("profile_action_continue") => "ok".into(),
            Some("profile_action_switch") if !self.verify => "permit".into(),
            Some("profile_action_navigate") if self.job.method == Access::Direct => "ok".into(),
            Some("profile_action_restart") if !self.verify && self.job.method == Access::Search &&
                self.job.options.platform == Platform::Threads && !armed(&tx, self.id)? => "ok".into(),
            Some("profile_action_permit") if !self.verify => self.permit(&tx)?,
            Some("profile_action_confirm") if !self.verify && self.job.action == Operation::Unfollow => {
                let changed = tx.execute("UPDATE profile_action_attempt SET confirm_used=1
                    WHERE task=? AND session=? AND permit=? AND outcome='armed' AND confirm_used=0",
                    params![self.id, self.session, fields["permit"].as_str()]).map_err(err)?;
                if changed != 1 { return Err("Confirmation of unfollow is no longer available".into()); }
                "ok".into()
            }
            Some("profile_action_observe") if !self.verify => self.observe(&tx, fields)?,
            Some("profile_action_result") if !self.verify => self.result(&tx, fields)?,
            Some("profile_action_readback") if self.verify => self.result(&tx, fields)?,
            _ => return Err("Unknown Action Step with Profile".into()),
        };
        tx.commit().map_err(err)?;
        Ok(answer)
    }

    fn prior(&self, db: &Connection) -> Result<bool, String> {
        db.query_row("SELECT EXISTS(SELECT 1 FROM profile_action_attempt a JOIN warmup_tasks t ON t.id=a.task
            WHERE a.task<>? AND a.recipient=? AND a.outcome='armed' AND
            (a.account=? OR (json_extract(t.config,'$.profile_action.target.username')=?
             AND json_extract(t.config,'$.profile_action.options.platform')=?)))",
            params![self.id,self.job.recipient,self.job.target.account_id,self.job.target.username,self.job.options.platform.name()],
            |row| row.get(0)).map_err(err)
    }

    fn permit(&self, db: &Connection) -> Result<String, String> {
        if self.prior(db)? { return Err("First, check the retained action for this profile".into()); }
        let permit = uuid::Uuid::new_v4().to_string();
        let changed = db.execute("INSERT INTO profile_action_attempt(task,account,recipient,session,permit,outcome)
            VALUES(?,?,?,?,?,'armed') ON CONFLICT(task) DO UPDATE SET session=excluded.session,permit=excluded.permit,
            outcome='armed',confirm_used=0 WHERE outcome='not_tapped' AND session<>excluded.session",
            params![self.id,self.job.target.account_id,self.job.recipient,self.session,permit]).map_err(err)?;
        if changed != 1 { return Err("The action has already received the result or permission".into()); }
        Ok(permit)
    }

    fn observe(&self, db: &Connection, fields: &Value) -> Result<String, String> {
        if self.prior(db)? { return Err("First, check the retained action for this profile".into()); }
        let outcome = fields["outcome"].as_str().filter(|outcome| matches!(*outcome, "already" | "pending_before"))
            .ok_or("Profile status not confirmed")?;
        let changed = db.execute("INSERT INTO profile_action_attempt(task,account,recipient,session,outcome)
            VALUES(?,?,?,?,?) ON CONFLICT(task) DO UPDATE SET session=excluded.session,permit=NULL,outcome=excluded.outcome
            WHERE outcome='not_tapped' AND session<>excluded.session",
            params![self.id,self.job.target.account_id,self.job.recipient,self.session,outcome]).map_err(err)?;
        if changed != 1 { return Err("A resolution or result has already been saved for the task".into()); }
        Ok("ok".into())
    }

    fn result(&self, db: &Connection, fields: &Value) -> Result<String, String> {
        let outcome = fields["outcome"].as_str().filter(|outcome| match *outcome {
            "confirmed" => true,
            "requested" => self.job.action == Operation::Follow,
            "not_tapped" => !self.verify,
            _ => false,
        }).ok_or("The result of the action is not confirmed")?;
        let changed = db.execute("UPDATE profile_action_attempt SET outcome=? WHERE task=? AND outcome='armed'
            AND account=? AND recipient=? AND ((? AND session<>?) OR (NOT ? AND session=? AND permit=?))
            AND (?<>'not_tapped' OR confirm_used=0)", params![outcome,self.id,self.job.target.account_id,self.job.recipient,
            self.verify,self.session,self.verify,self.session,fields["permit"].as_str(),outcome]).map_err(err)?;
        if changed != 1 { return Err("The permit or inspection session is no longer valid".into()); }
        if outcome != "not_tapped" {
            let status = if outcome == "requested" { "pending" } else { "success" };
            db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
                VALUES(?,?,?,?,?,?,?)", params![self.job.target.serial,self.job.options.platform.name(),self.job.action.name(),
                self.job.recipient,self.id,self.job.action.name(),status]).map_err(err)?;
        }
        Ok("ok".into())
    }
}

pub(crate) fn settle(db: &Connection, id: i64, fallback: &str, detail: &str) -> Result<(String, String), String> {
    let outcome = state(db, id)?;
    let (status, message) = match outcome.as_deref() {
        Some("confirmed") => ("completed", "Change confirmed"),
        Some("requested") => ("completed", "Follow request sent"),
        Some("already") => ("completed", "The required condition has already been established"),
        Some("pending_before") => ("completed", "Follow request awaits response"),
        Some("armed") => ("uncertain", "The result is unknown. Testing is available without a new action."),
        Some("not_tapped") if fallback != "cancelled" => ("failed", "The screen changed before pressing"),
        _ => (if fallback == "completed" { "failed" } else { fallback }, detail),
    };
    let name = db.query_row("SELECT json_extract(config,'$.profile_action.recipient') FROM warmup_tasks WHERE id=?", [id],
        |row| row.get::<_, Option<String>>(0)).map_err(err)?;
    Ok((status.into(), name.map_or_else(|| message.into(), |name| format!("@{name} · {message}"))))
}

pub(crate) fn recover(db: &mut Connection, active_ids: &[i64]) -> Result<(), String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
    let jobs = {
        let mut stmt = tx.prepare("SELECT id FROM warmup_tasks WHERE state IN ('running','cancelling')
            AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script') IN ('follow','unfollow')
            AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL
            AND id NOT IN (SELECT value FROM json_each(?))").map_err(err)?;
        let rows = stmt.query_map([json!(active_ids).to_string()], |row| row.get::<_, i64>(0)).map_err(err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    for id in jobs {
        let (state, message) = settle(&tx, id, "failed", "Implementation interrupted")?;
        tx.execute("UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?", params![state,message,id]).map_err(err)?;
    }
    tx.commit().map_err(err)
}
