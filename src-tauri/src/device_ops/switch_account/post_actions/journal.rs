use super::*;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS post_action_attempt(
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        session TEXT NOT NULL, permit TEXT UNIQUE, outcome TEXT NOT NULL,
        platform TEXT NOT NULL, owner TEXT NOT NULL, post TEXT NOT NULL, action TEXT NOT NULL,
        baseline TEXT, viewed_ms INTEGER NOT NULL DEFAULT 0);
        CREATE UNIQUE INDEX IF NOT EXISTS post_action_pending ON post_action_attempt(platform,owner,post,action) WHERE outcome='armed';
        CREATE TRIGGER IF NOT EXISTS post_action_hold_delete BEFORE DELETE ON warmup_tasks
        WHEN EXISTS(SELECT 1 FROM post_action_attempt WHERE task=OLD.id AND outcome='armed')
        BEGIN SELECT RAISE(ABORT,'First, check the retained result'); END;").map_err(err)
}

pub(super) fn active(db: &Connection, id: i64, session: &str, job: &Job) -> Result<(), String> {
    let stored=db.query_row("SELECT json_extract(t.config,'$.post_action'),
        json_type(t.config,'$.super_marketing_parent')='integer' FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
        WHERE t.id=? AND s.token=? AND t.state='running' AND t.serial=? AND json_extract(t.config,'$.script')=?",
        params![id,session,job.target.serial,job.action.name()],
        |row|Ok((row.get::<_,String>(0)?,row.get::<_, Option<bool>>(1)?.unwrap_or(false)))).optional().map_err(err)?;
    let (raw, campaign_step) = stored.ok_or("The task is stopped or the assignment has changed")?;
    if serde_json::from_str::<Value>(&raw).ok().as_ref() != Some(&json!(job)) {
        return Err("The task is stopped or the assignment has changed".into());
    }
    if campaign_step { super::super::super_marketing::guard_step_parent(db, id)?; }
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    ids: Vec<String>,
    count: Option<u64>,
}

impl Baseline {
    fn read(raw: &Value) -> Result<Self, String> {
        let baseline: Self = serde_json::from_value(raw.clone()).map_err(err)?;
        let distinct: HashSet<_> = baseline
            .ids
            .iter()
            .filter(|id| links::identifier(id))
            .collect();
        if baseline.ids.len() > 160
            || distinct.len() != baseline.ids.len()
            || baseline
                .count
                .is_some_and(|count| count != baseline.ids.len() as u64)
        {
            return Err("Original list of comments not confirmed".into());
        }
        Ok(baseline)
    }
}

pub(super) fn held(db: &Connection, id: i64) -> Result<Option<Value>, String> {
    let value = db
        .query_row(
            "SELECT baseline FROM post_action_attempt WHERE task=? AND outcome='armed'",
            [id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(err)?;
    value
        .map(|raw| {
            raw.map_or(Ok(Value::Null), |raw| {
                serde_json::from_str(&raw).map_err(err)
            })
        })
        .transpose()
}

pub(super) struct Journal<'a> {
    pub id: i64,
    pub session: &'a str,
    pub job: &'a Job,
    pub verify: bool,
}

impl Journal<'_> {
    pub fn event(
        &self,
        db: &mut Connection,
        aliases: &HashMap<String, String>,
        fields: &Value,
    ) -> Result<String, String> {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        active(&tx, self.id, self.session, self.job)?;
        binding(&tx, self.job.options.platform, aliases, &self.job.target)?;
        if fields["owner"] != self.job.target.username
            || fields["post"] != self.job.post.code
            || fields["operation"] != self.job.action.name()
        {
            return Err("Act, publication, or act has changed".into());
        }
        let answer = match fields["event"].as_str() {
            Some("post_action_continue" | "post_action_navigate") => "ok".into(),
            Some("post_action_view_ready") if self.job.action == Action::View => "ok".into(),
            Some("post_action_switch") if !self.verify => "permit".into(),
            Some("post_action_view") if !self.verify && self.job.action == Action::View => {
                self.view(&tx, fields)?
            }
            Some("post_action_already")
                if !self.verify
                    && matches!(
                        self.job.action,
                        Action::Like | Action::Favorite | Action::Repost
                    ) =>
            {
                self.already(&tx)?
            }
            Some("post_action_permit") if !self.verify && self.job.action != Action::View => {
                self.permit(&tx, fields)?
            }
            Some("post_action_result") if !self.verify => self.result(&tx, fields)?,
            Some("post_action_readback") if self.verify => self.result(&tx, fields)?,
            _ => return Err("Unknown Action Step With Publication".into()),
        };
        tx.commit().map_err(err)?;
        Ok(answer)
    }

    fn add_activity(&self, db: &Connection, details: Value) -> Result<(), String> {
        db.execute("INSERT INTO activity_log(serial,platform,action_type,action_data,task_id,script_name,status)
            VALUES(?,?,?,?,?,?,?)",params![self.job.target.serial,self.job.options.platform.name(),self.job.action.name(),
            details.to_string(),self.id,self.job.action.name(),"success"]).map_err(err)?;
        Ok(())
    }

    fn view(&self, db: &Connection, fields: &Value) -> Result<String, String> {
        let goal = self.job.view_seconds * 1000;
        let millis = fields["viewed_ms"]
            .as_u64()
            .filter(|ms| *ms > 0 && *ms <= goal)
            .ok_or("Incorrect viewing duration")?;
        let outcome = if millis == goal {
            "confirmed"
        } else {
            "watching"
        };
        let changed=db.execute("INSERT INTO post_action_attempt(task,session,platform,owner,post,action,outcome,viewed_ms)
            VALUES(?,?,?,?,?,'view',?,?) ON CONFLICT(task) DO UPDATE SET session=excluded.session,viewed_ms=excluded.viewed_ms,outcome=excluded.outcome
            WHERE outcome='watching' AND (session<>excluded.session OR viewed_ms<excluded.viewed_ms)",params![self.id,self.session,
            self.job.options.platform.name(),self.job.target.username,self.job.post.code,outcome,millis as i64]).map_err(err)?;
        if changed != 1 {
            return Err("The viewing has already been completed or a new interval has not been confirmed".into());
        }
        if outcome == "confirmed" {
            self.add_activity(db, json!({"url":self.job.post.url,"viewed_ms":millis}))?;
        }
        Ok("ok".into())
    }

    fn already(&self, db: &Connection) -> Result<String, String> {
        let changed=db.execute("INSERT INTO post_action_attempt(task,session,platform,owner,post,action,outcome)
            VALUES(?,?,?,?,?,?,'already') ON CONFLICT(task) DO UPDATE SET session=excluded.session,permit=NULL,outcome='already'
            WHERE outcome='not_tapped' AND session<>excluded.session",params![self.id,self.session,self.job.options.platform.name(),
            self.job.target.username,self.job.post.code,self.job.action.name()]).map_err(err)?;
        if changed != 1 {
            return Err("The task already has a tolerance or a result".into());
        }
        Ok("ok".into())
    }

    fn permit(&self, db: &Connection, fields: &Value) -> Result<String, String> {
        let pending:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM post_action_attempt WHERE platform=? AND owner=? AND post=? AND action=? AND outcome='armed')",
            params![self.job.options.platform.name(),self.job.target.username,self.job.post.code,self.job.action.name()],|row|row.get(0)).map_err(err)?;
        if pending {
            return Err("First, check the withheld action for this publication".into());
        }
        let baseline = if self.job.action == Action::Comment {
            if fields["text"].as_str() != self.job.comment.as_deref() {
                return Err("The text is different from the saved comment".into());
            }
            let baseline = Baseline::read(&fields["baseline"])?;
            if baseline.count.is_none() {
                return Err("There is no complete source list of comments".into());
            }
            Some(serde_json::to_string(&baseline).map_err(err)?)
        } else {
            None
        };
        let permit = uuid::Uuid::new_v4().to_string();
        let changed=db.execute("INSERT INTO post_action_attempt(task,session,platform,owner,post,action,permit,baseline,outcome)
            VALUES(?,?,?,?,?,?,?,?,'armed') ON CONFLICT(task) DO UPDATE SET session=excluded.session,permit=excluded.permit,
                baseline=excluded.baseline,outcome='armed' WHERE outcome='not_tapped' AND session<>excluded.session",
            params![self.id,self.session,self.job.options.platform.name(),self.job.target.username,self.job.post.code,
                self.job.action.name(),permit,baseline]).map_err(err)?;
        if changed != 1 {
            return Err("The task already has a tolerance or a result".into());
        }
        Ok(permit)
    }

    fn result(&self, db: &Connection, fields: &Value) -> Result<String, String> {
        let outcome = fields["outcome"]
            .as_str()
            .filter(|state| *state == "confirmed" || *state == "not_tapped" && !self.verify)
            .ok_or("The result of the action is not confirmed")?;
        let mut details = json!({"url":self.job.post.url});
        if outcome == "confirmed" && self.job.action == Action::Comment {
            let saved = held(db, self.id)?.ok_or("There is no saved access to comments")?;
            let baseline = Baseline::read(&saved)?;
            let count = baseline
                .count
                .ok_or("The original list of comments was incomplete")?;
            let id = fields["comment_id"]
                .as_str()
                .filter(|id| links::identifier(id) && !baseline.ids.iter().any(|old| old == id))
                .ok_or("No new comment")?;
            if fields["count"].as_u64() != Some(count + 1)
                || fields["text"].as_str() != self.job.comment.as_deref()
            {
                return Err("Receipt of comment differs from the issued admission".into());
            }
            details["comment_id"] = json!(id);
        }
        let changed = db
            .execute(
                "UPDATE post_action_attempt SET outcome=? WHERE task=? AND outcome='armed'
            AND ((? AND session<>?) OR (NOT ? AND session=? AND permit=?))",
                params![
                    outcome,
                    self.id,
                    self.verify,
                    self.session,
                    self.verify,
                    self.session,
                    fields["permit"].as_str()
                ],
            )
            .map_err(err)?;
        if changed != 1 {
            return Err("Obsolete or incorrect permission to act".into());
        }
        if outcome == "confirmed" {
            self.add_activity(db, details)?;
        }
        Ok("ok".into())
    }
}

pub(crate) fn settle(
    db: &Connection,
    id: i64,
    fallback: &str,
    detail: &str,
) -> Result<(String, String), String> {
    let attempt = db
        .query_row(
            "SELECT outcome,viewed_ms FROM post_action_attempt WHERE task=?",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(err)?;
    let (state, message) = match attempt
        .as_ref()
        .map(|(status, millis)| (status.as_str(), *millis))
    {
        Some(("confirmed", 0)) => ("completed", "Action confirmed".into()),
        Some(("confirmed", millis)) => ("completed", format!("Viewed. {} s", millis / 1000)),
        Some(("already", _)) => ("completed", "The required condition has already been established".into()),
        Some(("armed", _)) => (
            "uncertain",
            "The result is unknown. Testing is available without a new action.".into(),
        ),
        Some(("watching", millis)) => (
            if fallback == "completed" {
                "failed"
            } else {
                fallback
            },
            format!("{detail} • Confirmed {} ms of viewing", millis),
        ),
        _ => (
            if fallback == "completed" {
                "failed"
            } else {
                fallback
            },
            detail.to_owned(),
        ),
    };
    let url = db
        .query_row(
            "SELECT json_extract(config,'$.post_action.post.url') FROM warmup_tasks WHERE id=?",
            [id],
            |row| row.get::<_, Option<String>>(0),
        )
        .map_err(err)?;
    Ok((
        state.into(),
        url.map_or_else(|| message.clone(), |url| format!("{url} · {message}")),
    ))
}

pub(crate) fn recover(db: &mut Connection, active_ids: &[i64]) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let jobs = {
        let mut stmt=tx.prepare("SELECT id FROM warmup_tasks WHERE state IN ('running','cancelling')
            AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.post_action')='object'
            AND json_type(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.super_marketing_parent') IS NULL
            AND id NOT IN (SELECT value FROM json_each(?))").map_err(err)?;
        let rows = stmt
            .query_map([json!(active_ids).to_string()], |row| row.get::<_, i64>(0))
            .map_err(err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
    };
    for id in jobs {
        let (state, detail) = settle(&tx, id, "failed", "Implementation interrupted")?;
        tx.execute(
            "UPDATE warmup_tasks SET state=?,message=?,finished=unixepoch() WHERE id=?",
            params![state, detail, id],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}
