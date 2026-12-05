use super::*;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS follow_back_action(
        task INTEGER NOT NULL REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        recipient TEXT NOT NULL, operation TEXT NOT NULL CHECK(operation IN ('follow','message')),
        session TEXT NOT NULL, permit TEXT UNIQUE, outcome TEXT NOT NULL,
        payload TEXT, proof TEXT, PRIMARY KEY(task,recipient,operation));
        CREATE UNIQUE INDEX IF NOT EXISTS follow_back_one_armed
            ON follow_back_action(task) WHERE outcome='armed';
        CREATE TABLE IF NOT EXISTS follow_back_finish(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            reason TEXT NOT NULL);").map_err(err)
}

pub(super) fn active(db: &Connection, id: i64, session: &str) -> Result<(), String> {
    let running: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t
        JOIN activity_session s ON s.task=t.id WHERE t.id=? AND s.token=? AND t.state='running'
        AND json_extract(t.config,'$.script')='follow_back')", params![id, session], |row| row.get(0)).map_err(err)?;
    if running { Ok(()) } else { Err("Reply follow stopped".into()) }
}

#[derive(Serialize)]
pub(super) struct Held {
    recipient: String,
    operation: String,
    payload: Option<String>,
    proof: Option<Value>,
}

pub(super) fn held(db: &Connection, id: i64) -> Result<Option<Held>, String> {
    let raw = db.query_row("SELECT recipient,operation,payload,proof FROM follow_back_action WHERE task=? AND outcome='armed'",
        [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, Option<String>>(3)?)))
        .optional().map_err(err)?;
    raw.map(|(recipient, operation, payload, proof)| {
        let proof = proof.map(|text| serde_json::from_str(&text).map_err(err)).transpose()?;
        Ok(Held { recipient, operation, payload, proof })
    }).transpose()
}

pub(super) fn snapshot(db: &Connection, id: i64) -> Result<Value, String> {
    let mut stmt = db.prepare("SELECT recipient,permit IS NOT NULL,outcome='confirmed' AND NOT EXISTS(
        SELECT 1 FROM follow_back_action m WHERE m.task=f.task AND m.recipient=f.recipient AND m.operation='message')
        FROM follow_back_action f WHERE task=? AND operation='follow' ORDER BY recipient").map_err(err)?;
    let follow = stmt.query_map([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, bool>(2)?)))
        .map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
    Ok(json!({"seen":follow.iter().map(|(name,_,_)|name).collect::<Vec<_>>(),
        "pending_messages":follow.iter().filter_map(|(name,_,pending)|pending.then_some(name)).collect::<Vec<_>>(),
        "used":follow.iter().filter(|(_,permitted,_)|*permitted).count(), "held":held(db,id)?}))
}

pub(super) struct Journal<'a> {
    pub id: i64,
    pub session: &'a str,
    pub platform: Platform,
    pub target: &'a Destination,
    pub settings: &'a Settings,
    pub verify: bool,
}

pub(super) fn key(fields: &Value) -> Result<&str, String> {
    let raw = fields["recipient"].as_str().ok_or("No subscriber name")?;
    if assignment::normalized_handle(raw).as_deref() != Some(raw) {
        return Err("Subscriber name unconfirmed".into());
    }
    Ok(raw)
}

fn baseline(fields: &Value) -> Result<String, String> {
    let raw = &fields["proof"];
    let dialog = raw["dialog"].as_str().ok_or("There's no copy of the correspondence")?;
    let ids = raw["ids"].as_array().ok_or("No snapshot of outgoing messages")?;
    if dialog.is_empty() || dialog.len() > 128 || ids.len() > 240
        || ids.iter().any(|id| id.as_str().is_none_or(|id| id.is_empty() || id.len() > 200))
    {
        return Err("Inadmissible photo of correspondence".into());
    }
    Ok(json!({"dialog":dialog,"ids":ids}).to_string())
}

impl Journal<'_> {
    pub fn allow_message(&self, db: &Connection, recipient: &str) -> Result<(), String> {
        let confirmed = self.settings.enable_send_message && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM follow_back_action WHERE task=? AND recipient=? AND operation='follow' AND outcome='confirmed')
                AND NOT EXISTS(SELECT 1 FROM follow_back_action WHERE task=? AND recipient=? AND operation='message')",
            params![self.id,recipient,self.id,recipient], |row| row.get::<_, bool>(0)).map_err(err)?;
        if confirmed { Ok(()) } else { Err("The message requires a confirmed new follow".into()) }
    }

    pub fn event(&self, db: &mut Connection, aliases: &HashMap<String, String>, fields: &Value) -> Result<Value, String> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
        active(&tx, self.id, self.session)?;
        binding(&tx, self.platform, aliases, self.target)?;
        let answer = match fields["event"].as_str() {
            Some("follow_back_continue") => json!("ok"),
            Some("follow_back_switch") if !self.verify && fields["username"] == self.target.username => json!("permit"),
            Some("follow_back_observe") if !self.verify => self.observe(&tx, fields)?,
            Some("follow_back_permit") if !self.verify => self.permit(&tx, fields)?,
            Some("follow_back_message_skip") if !self.verify => self.skip_message(&tx, fields)?,
            Some("follow_back_result") if !self.verify => self.receipt(&tx, fields)?,
            Some("follow_back_readback") if self.verify => self.readback(&tx, fields)?,
            Some("follow_back_finish") => self.finish(&tx, fields)?,
            _ => return Err("The Unknown Step of Reciprocating Follow".into()),
        };
        tx.commit().map_err(err)?;
        Ok(answer)
    }

    fn observe(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let name = key(fields)?;
        let state = fields["state"].as_str().unwrap_or_default();
        if !matches!(state, "already" | "pending_before") { return Err("Unknown status of follow".into()); }
        db.execute("INSERT OR IGNORE INTO follow_back_action(task,recipient,operation,session,outcome) VALUES(?,?,'follow',?,?)",
            params![self.id, name, self.session, state]).map_err(err)?;
        Ok(json!("ok"))
    }

    fn permit(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let name = key(fields)?;
        if name == self.target.username || fields["owner"] != self.target.username {
            return Err("Subscriber or contractor has changed".into());
        }
        if held(db, self.id)?.is_some() { return Ok(json!("held")); }
        let operation = fields["operation"].as_str().unwrap_or_default();
        let existing = db.query_row("SELECT EXISTS(SELECT 1 FROM follow_back_action WHERE task=? AND recipient=? AND operation=?)",
            params![self.id, name, operation], |row| row.get::<_, bool>(0)).map_err(err)?;
        if existing { return Ok(json!("duplicate")); }
        let (payload, proof) = match operation {
            "follow" => {
                let used = db.query_row("SELECT count(*) FROM follow_back_action WHERE task=? AND operation='follow' AND permit IS NOT NULL",
                    [self.id], |row| row.get::<_, u32>(0)).map_err(err)?;
                if used >= self.settings.max_follow_count { return Ok(json!("limit")); }
                (None, None)
            }
            "message" if self.settings.enable_send_message => {
                self.allow_message(db, name)?;
                let text = fields["payload"].as_str().filter(|value| !value.is_empty() && value.len() <= 4200)
                    .ok_or("The text of the message is not confirmed")?;
                if !self.settings.insert_emoji && text != self.settings.message_content {
                    return Err("The text is different from the saved".into());
                }
                (Some(text), Some(baseline(fields)?))
            }
            _ => return Err("The operation is not allowed by the settings".into()),
        };
        let permit = uuid::Uuid::new_v4().to_string();
        db.execute("INSERT INTO follow_back_action(task,recipient,operation,session,permit,outcome,payload,proof) VALUES(?,?,?,?,?,'armed',?,?)",
            params![self.id, name, operation, self.session, permit, payload, proof]).map_err(err)?;
        Ok(json!(permit))
    }

    fn skip_message(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let name = key(fields)?;
        let existed = db.query_row("SELECT EXISTS(SELECT 1 FROM follow_back_action WHERE task=? AND recipient=? AND operation='message' AND outcome='not_tapped')",
            params![self.id,name],|row|row.get::<_,bool>(0)).map_err(err)?;
        if !existed {
            self.allow_message(db,name)?;
            db.execute("INSERT INTO follow_back_action(task,recipient,operation,session,outcome) VALUES(?,?,'message',?,'not_tapped')",
                params![self.id,name,self.session]).map_err(err)?;
        }
        Ok(json!("ok"))
    }

    fn add_activity(&self, db: &Connection, name: &str, operation: &str, outcome: &str) -> Result<(), String> {
        let action = if operation == "follow" { NAME } else { "message" };
        let status = if outcome == "requested" { "pending" } else { "success" };
        db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
            VALUES(?,?,?,?,?,?,?)", params![self.target.serial,self.platform.name(),action,name,self.id,NAME,status]).map_err(err)?;
        Ok(())
    }

    fn receipt(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let name = key(fields)?;
        let operation = fields["operation"].as_str().unwrap_or_default();
        let permit = fields["permit"].as_str().ok_or("No clearance")?;
        let outcome = fields["outcome"].as_str().unwrap_or_default();
        if !(matches!(operation, "follow" | "message") && matches!(outcome, "confirmed" | "uncertain" | "not_tapped")
            || operation == "follow" && outcome == "requested") {
            return Err("Unknown result of the response follow".into());
        }
        let updated = db.execute("UPDATE follow_back_action SET outcome=? WHERE task=? AND recipient=? AND operation=? AND permit=? AND session=? AND outcome='armed'",
            params![if outcome=="uncertain" { "armed" } else { outcome },self.id,name,operation,permit,self.session]).map_err(err)?;
        if updated != 1 { return Err("Receipt does not correspond to the current admission".into()); }
        if matches!(outcome,"confirmed" | "requested") { self.add_activity(db, name, operation, outcome)?; }
        Ok(json!("ok"))
    }

    fn readback(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let action = held(db, self.id)?.ok_or("No sustained action")?;
        let outcome = fields["outcome"].as_str().unwrap_or_default();
        if fields["recipient"] != action.recipient || fields["operation"] != action.operation
            || !(outcome == "confirmed" || action.operation == "follow" && outcome == "requested") {
            return Err("Observation does not apply to retained action".into());
        }
        db.execute("UPDATE follow_back_action SET outcome=? WHERE task=? AND outcome='armed'", params![outcome,self.id]).map_err(err)?;
        self.add_activity(db, &action.recipient, &action.operation, outcome)?;
        db.execute("INSERT INTO follow_back_finish(task,reason) VALUES(?,'verified')",[self.id]).map_err(err)?;
        Ok(json!("ok"))
    }

    fn finish(&self, db: &Connection, fields: &Value) -> Result<Value, String> {
        let reason = fields["reason"].as_str().unwrap_or_default();
        if !matches!(reason, "limit" | "empty" | "end" | "verified")
            || self.verify != (reason == "verified") || held(db, self.id)?.is_some() {
            return Err("The outcome of the script requires confirmation".into());
        }
        if reason == "limit" {
            let used = db.query_row("SELECT count(*) FROM follow_back_action WHERE task=? AND operation='follow' AND permit IS NOT NULL",
                [self.id], |row| row.get::<_, u32>(0)).map_err(err)?;
            if used < self.settings.max_follow_count { return Err("Follow limit not yet reached".into()); }
        }
        db.execute("INSERT INTO follow_back_finish(task,reason) VALUES(?,?) ON CONFLICT(task) DO NOTHING",
            params![self.id, reason]).map_err(err)?;
        Ok(json!("ok"))
    }
}

pub(crate) fn settle(db: &Connection, id: i64, state: &str, detail: &str) -> Result<(String, String), String> {
    let counts: (i64,i64,i64,i64,i64) = db.query_row("SELECT count(*) FILTER(WHERE operation='follow' AND outcome='confirmed'),
         count(*) FILTER(WHERE outcome='requested'),count(*) FILTER(WHERE operation='message' AND outcome='confirmed'),
         count(*) FILTER(WHERE operation='follow' AND outcome IN ('already','pending_before','not_tapped')),
         count(*) FILTER(WHERE operation='message' AND outcome='not_tapped') FROM follow_back_action WHERE task=?",
        [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?,row.get(4)?))).map_err(err)?;
    let summary = format!("Follow: {} • requests: {} • messages: {} • Subscriptions are missed: {} • Missed messages: {}.",counts.0,counts.1,counts.2,counts.3,counts.4);
    let finished = db.query_row("SELECT reason FROM follow_back_finish WHERE task=?", [id], |row| row.get::<_, String>(0)).optional().map_err(err)?;
    if let Some(reason) = finished.as_deref() {
        let terminal = match reason {
            "limit" => "We've reached the limit.", "empty" => "The list is blank.", "verified" => "The result of the retained action is confirmed.", _ => "Round is complete.",
        };
        return Ok(("completed".into(), format!("{summary} {terminal}")));
    }
    if held(db,id)?.is_some() {
        return Ok(("uncertain".into(), format!("{summary} The outcome of the action is unknown. Repeat will only check the condition.")));
    }
    let state = if state == "completed" { "failed" } else { state };
    Ok((state.into(), format!("{summary} {detail}")))
}

pub(crate) fn recover(db: &mut Connection, active: &[i64]) -> Result<(), String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
    let jobs = {
        let mut stmt = tx.prepare("SELECT t.id FROM warmup_tasks t WHERE t.state IN ('running','cancelling')
            AND json_extract(CASE WHEN json_valid(t.config) THEN t.config ELSE '{}' END,'$.script')='follow_back'
            AND t.id NOT IN(SELECT value FROM json_each(?))").map_err(err)?;
        let rows = stmt.query_map([json!(active).to_string()], |row| row.get::<_, i64>(0)).map_err(err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    for id in jobs {
        let (state, detail) = settle(&tx, id, "failed", "Implementation interrupted")?;
        tx.execute("UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",params![state,detail,id]).map_err(err)?;
    }
    tx.commit().map_err(err)
}
