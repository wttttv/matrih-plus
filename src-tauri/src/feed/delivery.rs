// The phone must receive permission on the same socket before dispatching a publish click.
use super::media::{Batch, Profile};
use crate::{
    materials::{library, Library},
    warmup::Platform,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Clone)]
pub(crate) struct Attempt {
    pub database: PathBuf,
    pub id: i64,
    pub token: String,
}
tokio::task_local! {pub(crate) static ATTEMPT:Attempt;}

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS publication_attempt(
        task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
        token TEXT NOT NULL, phase TEXT NOT NULL, files TEXT NOT NULL,caption TEXT NOT NULL,
        draft INTEGER NOT NULL DEFAULT 0,keep_used INTEGER NOT NULL, folder TEXT NOT NULL,pinned INTEGER NOT NULL DEFAULT 0,confirmation INTEGER NOT NULL DEFAULT 0);
      CREATE TABLE IF NOT EXISTS publication_material(material INTEGER PRIMARY KEY,task INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS publication_file(path TEXT PRIMARY KEY,task INTEGER NOT NULL,registry TEXT NOT NULL,legacy_used INTEGER NOT NULL DEFAULT 0);
      CREATE TABLE IF NOT EXISTS publication_cache_gc(folder TEXT PRIMARY KEY);
      CREATE TRIGGER IF NOT EXISTS publication_no_requeue BEFORE UPDATE OF state ON warmup_tasks
        WHEN NEW.state='pending' AND EXISTS(SELECT 1 FROM publication_attempt WHERE task=OLD.id AND phase<>'retry')
        BEGIN SELECT RAISE(ABORT,'Sending is not confirmed. Open the problem to solve.'); END;
      CREATE TRIGGER IF NOT EXISTS publication_hold AFTER UPDATE OF state ON warmup_tasks
        WHEN NEW.state IN ('failed','cancelled') AND EXISTS(SELECT 1 FROM publication_attempt WHERE task=NEW.id AND phase='armed')
        BEGIN UPDATE warmup_tasks SET state='uncertain',message='Delivery unconfirmed' WHERE id=NEW.id; END;
      CREATE TRIGGER IF NOT EXISTS publication_no_delete BEFORE DELETE ON warmup_tasks
        WHEN EXISTS(SELECT 1 FROM publication_attempt WHERE task=OLD.id)
        BEGIN SELECT RAISE(ABORT,'First, allow indefinite shipping'); END;").map_err(err)
}

/// Upgrade prototype journals without opening any active attempt for a second permit.
pub(crate) fn migrate(db: &Connection) -> Result<(), String> {
    let columns = db
        .prepare("SELECT name FROM pragma_table_info('publication_attempt')")
        .map_err(err)?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    if columns.is_empty() {
        return Ok(());
    }
    db.execute_batch("DROP TRIGGER IF EXISTS publication_no_requeue; DROP TRIGGER IF EXISTS publication_hold; DROP TRIGGER IF EXISTS publication_no_delete;
        ALTER TABLE publication_attempt RENAME TO publication_attempt_v11;").map_err(err)?;
    initialize(db)?;
    let column = |name: &str| {
        if columns.iter().any(|c| c == name) {
            name.to_string()
        } else {
            "0".into()
        }
    };
    db.execute_batch(&format!("INSERT INTO publication_attempt(task,token,phase,files,caption,keep_used,folder,draft,pinned,confirmation)
        SELECT task,token,phase,files,caption,keep_used,folder,{},{},{} FROM publication_attempt_v11",column("draft"),column("pinned"),column("confirmation"))).map_err(err)?;
    let legacy:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('publication_file') WHERE name='legacy_used')",[],|r|r.get(0)).map_err(err)?;
    if !legacy {
        db.execute_batch(
            "ALTER TABLE publication_file ADD COLUMN legacy_used INTEGER NOT NULL DEFAULT 0",
        )
        .map_err(err)?;
    }
    if columns.iter().any(|c| c == "allocation") {
        let mut stmt = db
            .prepare("SELECT task,allocation FROM publication_attempt_v11 WHERE allocation<>'null'")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?;
        for row in rows {
            let (id, raw) = row.map_err(err)?;
            match serde_json::from_str::<Option<super::media::Release>>(&raw).map_err(err)? {
                Some(super::media::Release::Folder(root, paths)) => {
                    for path in paths {
                        let registry = super::folder::registry(
                            &root,
                            path.parent().ok_or("No catalogue of material")?,
                        );
                        db.execute("INSERT OR IGNORE INTO publication_file(path,task,registry,legacy_used) VALUES(?,?,?,1)",params![path.to_string_lossy(),id,registry.to_string_lossy()]).map_err(err)?;
                    }
                }
                Some(super::media::Release::Library(csv)) => {
                    for name in csv.split(',') {
                        // Earlier journals recorded only a filename. Never release a different row
                        // on the strength of an ambiguous name; retain the recorded used flags.
                        let linked=db.execute("INSERT OR IGNORE INTO publication_material(material,task)
                            SELECT min(id),?1 FROM material WHERE name=?2 HAVING count(*)=1 AND min(used)<>0
                            AND (SELECT count(*) FROM publication_attempt_v11 WHERE instr(','||json_extract(allocation,'$.Library')||',', ','||?2||',')>0)=1",
                            params![id,name]).map_err(err)?;
                        if linked == 0 {
                            log::warn!("The old reserve of the #{id} problem is not uniquely linked to the library string. The flow marks are saved.");
                        }
                    }
                }
                None => {}
            }
        }
    }
    if !columns.iter().any(|c| c == "draft") {
        hold_prejournal_posts(db, true)?;
    }
    db.execute_batch("DROP TABLE publication_attempt_v11")
        .map_err(err)
}

pub(crate) fn hold_prejournal_posts(db: &Connection, drafts_only: bool) -> Result<(), String> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='warmup_tasks')",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !exists {
        return Ok(());
    }
    initialize(db)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS warmup_retries(task INTEGER PRIMARY KEY,count INTEGER NOT NULL)").map_err(err)?;
    let rows=db.prepare("SELECT id,config FROM warmup_tasks WHERE (state IN ('running','cancelling','failed') OR (state IN ('pending','cancelled') AND
        (started IS NOT NULL OR coalesce((SELECT count FROM warmup_retries WHERE task=id),0)>0 OR lower(message) LIKE '%retry%' OR lower(message) LIKE '%retried%')))
        AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='post'").map_err(err)?.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
    for (id, json) in rows {
        let config: serde_json::Value = serde_json::from_str(&json).map_err(err)?;
        if config["expand_prefix"].is_string() {
            continue;
        }
        let flag = config["external_profile"]
            .get("save_draft")
            .unwrap_or(&config["profile"]["save_draft"]);
        let draft = config["platform"] == "threads"
            && (flag == true
                || flag.as_i64().is_some_and(|n| n != 0)
                || flag
                    .as_str()
                    .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true")));
        if drafts_only && !draft {
            continue;
        }
        db.execute("INSERT OR IGNORE INTO publication_attempt(task,token,phase,files,caption,draft,keep_used,folder) VALUES(?,lower(hex(randomblob(16))),'legacy','[]','',?,1,'')",params![id,draft]).map_err(err)?;
        // These agents could save a draft while the journal still said prepared.
        if draft {
            db.execute("UPDATE publication_attempt SET draft=1,phase='armed' WHERE task=? AND draft=0 AND phase='prepared'",[id]).map_err(err)?;
        }
        db.execute("UPDATE warmup_tasks SET state='uncertain',message='The previous version did not maintain the final result',finished=coalesce(finished,unixepoch())
            WHERE id=? AND EXISTS(SELECT 1 FROM publication_attempt WHERE task=id AND phase IN ('legacy','armed'))",[id]).map_err(err)?;
    }
    Ok(())
}

/// Some intermediate builds converted filename-only reservations to arbitrary row IDs.
/// Where the original owner is unknowable, retain existing consumption flags.
pub(crate) fn preserve_ambiguous_imports(db: &Connection) -> Result<(), String> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='publication_material')",[],|r|r.get(0)).map_err(err)?;
    if !exists {
        return Ok(());
    }
    let links=db.prepare("SELECT h.task,h.material,m.name FROM publication_material h JOIN material m ON m.id=h.material").map_err(err)?.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
    for (task, id, name) in links {
        let base = Path::new(&name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&name);
        let ambiguous:bool=db.query_row("SELECT (SELECT count(*) FROM material WHERE name=?1)>1 OR EXISTS(
            SELECT 1 FROM publication_attempt a,json_each(CASE WHEN json_valid(a.files) THEN a.files ELSE '[]' END) f
            WHERE a.task<>?2 AND (f.value=?3 OR substr(f.value,-length(?3)-1)='/'||?3))",params![name,task,base],|r|r.get(0)).map_err(err)?;
        if ambiguous {
            db.execute(
                "DELETE FROM publication_material WHERE task=? AND material=?",
                params![task, id],
            )
            .map_err(err)?;
            log::warn!(
                "Preserved previous flow rates for ambiguous binding of the problem #{task}"
            );
        }
    }
    Ok(())
}

pub(crate) fn verify_allocation(db: &Connection, owner: Option<(i64, &str)>) -> Result<(), String> {
    if let Some((id, token)) = owner {
        let valid:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM publication_attempt a JOIN warmup_tasks t ON t.id=a.task WHERE a.task=? AND token=? AND phase='allocating' AND t.state='running')",params![id,token],|r|r.get(0)).map_err(err)?;
        if !valid {
            return Err("Attempt to allocate material completed".into());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn prepare(
    lib: &mut Library,
    id: i64,
    token: &str,
    profile: Profile,
    group: i64,
    user: &str,
    job: usize,
    platform: Platform,
) -> Result<Batch, String> {
    prepare_owned(lib,id,token,profile,group,user,job,platform,None)
}
pub(super) fn prepare_owned(
    lib: &mut Library,
    id: i64,
    token: &str,
    mut profile: Profile,
    group: i64,
    user: &str,
    job: usize,
    platform: Platform,
    session: Option<&str>,
) -> Result<Batch, String> {
    let exists = lib
        .db
        .query_row(
            "SELECT files,caption,phase FROM publication_attempt WHERE task=?",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    if let Some((files, caption, phase)) = exists {
        if phase != "retry" {
            return Err("Delivery awaits decision".into());
        }
        let changed=lib.db.execute("UPDATE publication_attempt SET phase='prepared',confirmation=0,token=? WHERE task=? AND phase='retry' AND (?3 IS NULL OR EXISTS(SELECT 1 FROM activity_session WHERE task=?2 AND token=?3))",params![token,id,session]).map_err(err)?;
        if changed != 1 {
            return Err("Sending status has changed".into());
        }
        return Ok(Batch::saved(
            serde_json::from_str(&files).map_err(err)?,
            caption,
        ));
    }
    let keep_used = profile.mark_material_used;
    profile.mark_material_used = true;
    let folder = lib
        .files
        .parent()
        .ok_or("No catalogue of materials found")?
        .join("publication-attempts")
        .join(uuid::Uuid::new_v4().to_string());
    let changed = lib
        .db
        .execute(
            "INSERT INTO publication_attempt(task,token,phase,files,caption,draft,keep_used,folder)
        SELECT id,?,'allocating','[]','',?,?,? FROM warmup_tasks WHERE id=?5 AND state='running' AND (?6 IS NULL OR EXISTS(SELECT 1 FROM activity_session WHERE task=?5 AND token=?6))",
            params![
                token,
                platform == Platform::Threads && profile.save_draft,
                keep_used,
                folder.to_string_lossy(),
                id,session
            ],
        )
        .map_err(err)?;
    if changed != 1 {
        return Err("The task has already stopped".into());
    }
    let batch = profile.claim_for(lib, group, user, job, platform, Some((id, token)))?;
    let saved = (|| {
        let mut paths = Vec::new();
        for (index, source) in batch.files.iter().enumerate() {
            let dir = folder.join(index.to_string());
            std::fs::create_dir_all(&dir).map_err(err)?;
            let target = dir.join(source.file_name().ok_or("No file name")?);
            std::fs::copy(source, &target).map_err(err)?;
            std::fs::File::open(&target)
                .and_then(|f| f.sync_all())
                .map_err(err)?;
            paths.push(target);
        }
        let tx=lib.db.transaction().map_err(err)?;
        let sources=match &batch.release {
            Some(super::media::Release::Folder(_,sources))=>sources,
            _=>&batch.files,
        };
        let parent=sources.first().and_then(|p|p.parent()).filter(|dir|sources.iter().all(|p|p.parent()==Some(dir)));
        let files=sources.iter().map(|p|parent.and_then(|dir|p.strip_prefix(dir).ok()).unwrap_or(p).to_string_lossy()).collect::<Vec<_>>();
        let operation=match platform {
            Platform::Threads if profile.save_draft=>"threads_draft",
            Platform::Threads=>"threads_post",
            Platform::Instagram if profile.is_story()=>"story",
            Platform::Instagram if profile.is_reel() && super::reels::schedule_time(&profile).is_some()=>"reel_schedule",
            Platform::Instagram if profile.is_reel()=>"reel",
            Platform::Instagram=>"feed",
        };
        let payload=serde_json::json!({"operation":operation,"username":user,"material_source":profile.material_source,"files":files,"folder":parent.unwrap_or(Path::new("")).to_string_lossy()});
        tx.execute("INSERT OR REPLACE INTO activity_post_source VALUES(?,?)",params![id,payload.to_string()]).map_err(err)?;
        let n=tx.execute("UPDATE publication_attempt SET phase='prepared',files=?,caption=? WHERE task=? AND token=? AND phase='allocating'",
            params![serde_json::to_string(&paths).map_err(err)?,batch.caption,id,token]).map_err(err)?;
        if n != 1 {
            return Err("Attempt aborted".into());
        }
        tx.commit().map_err(err)?;
        Ok::<_, String>(Batch::saved(paths, batch.caption.clone()))
    })();
    if saved.is_err() {
        remove_folder(&folder);
    }
    saved
}

fn remove_folder(folder: &Path) {
    if folder.is_dir() {
        if let Err(e) = std::fs::remove_dir_all(folder) {
            log::warn!("Publication cache: {e}");
        }
    }
}

pub(crate) fn arm(db: &Connection, id: i64, token: &str) -> Result<(), String> {
    arm_kind(db, id, token, false)
}
fn arm_kind(db: &Connection, id: i64, token: &str, draft: bool) -> Result<(), String> {
    let changed=db.execute("UPDATE publication_attempt SET phase='armed' WHERE task=? AND token=? AND phase='prepared' AND draft=?
      AND EXISTS(SELECT 1 FROM warmup_tasks WHERE id=task AND state='running')",params![id,token,draft]).map_err(err)?;
    if changed != 1 {
        return Err("Consignment permit is invalid".into());
    }
    Ok(())
}
async fn record(change: fn(&Connection, i64, &str) -> Result<(), String>) -> Result<(), String> {
    let attempt = ATTEMPT.try_with(Clone::clone).map_err(err)?;
    tokio::task::spawn_blocking(move || {
        let db = Connection::open_with_flags(
            attempt.database,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(err)?;
        db.busy_timeout(std::time::Duration::from_secs(15))
            .map_err(err)?;
        change(&db, attempt.id, &attempt.token)
    })
    .await
    .map_err(err)?
}
pub(crate) async fn permit() -> Result<(), String> {
    record(arm).await
}
pub(crate) async fn permit_draft() -> Result<(), String> {
    record(|db, id, token| arm_kind(db, id, token, true)).await
}
pub(crate) async fn confirmation() -> Result<(), String> {
    record(|db,id,token|{
        let n=db.execute("UPDATE publication_attempt SET confirmation=1 WHERE task=? AND token=? AND phase='armed' AND confirmation=0 AND EXISTS(SELECT 1 FROM warmup_tasks WHERE id=task AND state='running')",params![id,token]).map_err(err)?;
        if n!=1{return Err("Additional confirmation not available".into());}
        Ok(())
    }).await
}
pub(crate) async fn acknowledge() -> Result<(), String> {
    record(|db,id,token|{
        let n=db.execute("UPDATE publication_attempt SET phase='received' WHERE task=? AND token=? AND phase='armed'",params![id,token]).map_err(err)?;
        if n!=1{return Err("The answer does not apply to an active attempt to send".into());}
        Ok(())
    }).await
}
fn discharge(db: &Connection, id: i64, consume: bool) -> Result<(), String> {
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM publication_material WHERE task=?",
            [id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if count > 0 {
        db.execute("UPDATE material SET used=? WHERE id IN (SELECT material FROM publication_material WHERE task=?)",params![consume,id]).map_err(err)?;
    }
    super::folder::settle_reserved(db, id, consume)?;
    db.execute("DELETE FROM publication_material WHERE task=?", [id])
        .map_err(err)?;
    db.execute("DELETE FROM publication_file WHERE task=?", [id])
        .map_err(err)?;
    db.execute("INSERT OR IGNORE INTO publication_cache_gc SELECT folder FROM publication_attempt WHERE task=? AND folder<>''",[id]).map_err(err)?;
    db.execute("DELETE FROM publication_attempt WHERE task=?", [id])
        .map_err(err)?;
    Ok(())
}
pub(crate) fn settle(
    tx: &rusqlite::Transaction,
    id: i64,
    token: &str,
    state: &str,
) -> Result<String, String> {
    let record = tx
        .query_row(
            "SELECT token,phase,keep_used,pinned FROM publication_attempt WHERE task=?",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let Some((owner, phase, keep, pinned)) = record else {
        return Ok(state.into());
    };
    if owner != token && phase != "retry" {
        return Err("Another owner of the attempt".into());
    }
    if matches!(phase.as_str(), "armed" | "legacy") {
        crate::activity::publication(tx,id,token,"uncertain","No response to the delivery received")?;
        return Ok("uncertain".into());
    }
    let final_state = if phase == "received" {
        let draft:bool=tx.query_row("SELECT draft FROM publication_attempt WHERE task=?",[id],|r|r.get(0)).map_err(err)?;
        crate::activity::publication(tx,id,token,if draft {"draft"}else{"success"},if draft {"Agent confirms keeping draft"} else {"Sending confirmed by agent"})?;
        "completed"
    } else {
        state
    };
    if final_state != "completed" && pinned {
        tx.execute(
            "UPDATE publication_attempt SET phase='retry' WHERE task=?",
            [id],
        )
        .map_err(err)?;
    } else {
        discharge(tx, id, final_state == "completed" && keep)?;
    }
    Ok(final_state.into())
}
pub(crate) fn cleanup(lib: &mut Library) -> Result<(), String> {
    let dirs = lib
        .db
        .prepare("SELECT folder FROM publication_cache_gc")
        .map_err(err)?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    for folder in dirs {
        let path = Path::new(&folder);
        let cache_root = lib
            .files
            .parent()
            .ok_or("No publication catalogue")?
            .join("publication-attempts");
        if path.parent() != Some(cache_root.as_path())
            || !path
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|name| uuid::Uuid::parse_str(name).is_ok())
        {
            log::warn!(
                "Skipped cleaning catalogue outside of current profile: {}",
                path.display()
            );
            lib.db
                .execute("DELETE FROM publication_cache_gc WHERE folder=?", [folder])
                .map_err(err)?;
            continue;
        }
        remove_folder(path);
        if !path.exists() {
            lib.db
                .execute("DELETE FROM publication_cache_gc WHERE folder=?", [folder])
                .map_err(err)?;
        }
    }
    Ok(())
}

pub(crate) fn recover(lib: &mut Library, active: &[i64]) -> Result<(), String> {
    let pending=lib.db.prepare("SELECT task,token FROM publication_attempt JOIN warmup_tasks ON id=task WHERE state IN ('running','cancelling') OR phase='received' OR (state='uncertain' AND phase IN ('armed','legacy') AND NOT EXISTS(SELECT 1 FROM activity_receipts r WHERE r.token=publication_attempt.token))").map_err(err)?.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
    for (id, token) in pending {
        if active.contains(&id) {
            continue;
        }
        let result = (|| {
            let tx = lib
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            let held:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM publication_attempt a JOIN warmup_tasks t ON t.id=a.task WHERE a.task=? AND a.token=? AND t.state='uncertain' AND a.phase IN ('armed','legacy'))",params![id,token],|r|r.get(0)).map_err(err)?;
            if held{
                crate::activity::publication(&tx,id,&token,"uncertain","No response to the delivery received")?;
                return tx.commit().map_err(err);
            }
            let phase:Option<String>=tx.query_row("SELECT phase FROM publication_attempt a JOIN warmup_tasks t ON t.id=a.task WHERE a.task=? AND token=? AND (t.state IN ('running','cancelling') OR phase='received')",params![id,token],|r|r.get(0)).optional().map_err(err)?;
            let Some(phase) = phase else { return Ok(()) };
            let state = settle(&tx, id, &token, "failed")?;
            let message = match phase.as_str() {
                "received" => "Sending confirmed by agent",
                "armed" => "Delivery unconfirmed",
                _ => "Execution interrupted before dispatch",
            };
            tx.execute(
                "UPDATE warmup_tasks SET state=?,finished=unixepoch(),message=? WHERE id=?",
                params![state, message, id],
            )
            .map_err(err)?;
            tx.commit().map_err(err)
        })();
        if let Err(error) = result {
            log::warn!("Restoration of publication #{id}: {error}");
        }
    }
    cleanup(lib)
}
#[tauri::command]
pub async fn resolve_publication(
    app: AppHandle,
    id: i64,
    token: String,
    retry: bool,
) -> Result<(), String> {
    library(app, move |lib| resolve(lib, id, &token, retry)).await
}
fn resolve(lib: &mut Library, id: i64, token: &str, retry: bool) -> Result<(), String> {
    let tx = lib
        .db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let (draft,legacy):(bool,bool) = tx
        .query_row(
            "SELECT draft,phase='legacy' FROM publication_attempt a JOIN warmup_tasks t ON t.id=a.task
            WHERE a.task=? AND a.token=? AND a.phase IN ('armed','legacy') AND t.state='uncertain'",
            params![id, token],
            |r| Ok((r.get(0)?,r.get(1)?)),
        )
        .map_err(|_| "Sending status changed. Update the list.".to_string())?;
    crate::activity::publication(&tx,id,token,if retry {"unconfirmed"}else if draft {"draft"}else{"success"},if retry {"Operator allowed a replay"}else{"Confirmed by the operator"})?;
    if retry {
        if legacy {
            discharge(&tx, id, false)?;
        } else {
            tx.execute(
                "UPDATE publication_attempt SET phase='retry',pinned=1 WHERE task=?",
                [id],
            )
            .map_err(err)?;
        }
        tx.execute("DELETE FROM warmup_retries WHERE task=?", [id])
            .map_err(err)?;
        tx.execute("UPDATE warmup_tasks SET state='pending',due=0,finished=NULL,message='Manual re-sending' WHERE id=?",[id]).map_err(err)?;
    } else {
        discharge(&tx, id, true)?;
        tx.execute(
            "UPDATE warmup_tasks SET state='completed',finished=unixepoch(),message=? WHERE id=?",
            params![
                if draft {
                    "Marked as saved draft"
                } else {
                    "Noted as published"
                },
                id
            ],
        )
        .map_err(err)?;
    }
    tx.execute("INSERT INTO warmup_task_log(task_id,message) SELECT id,message FROM warmup_tasks WHERE id=?",[id]).map_err(err)?;
    tx.commit().map_err(err)?;
    cleanup(lib)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("matrih-publication-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn open(&self) -> Library {
            let db = Connection::open(self.0.join("queue.sqlite")).unwrap();
            db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
            crate::warmup::queue::initialize(&db).unwrap();
            Library {
                db,
                files: self.0.join("materials"),
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn start(lib: &mut Library, token: &str) {
        lib.db.execute("INSERT INTO warmup_tasks(serial,config,due,state) VALUES('local','{}',0,'running')",[]).unwrap();
        let p = Profile {
            content_type: 2,
            captions: "Preserved text".into(),
            ..Default::default()
        };
        prepare(lib, 1, token, p, 0, "", 1, Platform::Threads).unwrap();
    }
    fn state(lib: &Library) -> String {
        lib.db
            .query_row("SELECT state FROM warmup_tasks WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap()
    }
    #[test]
    fn lost_reply_never_grants_again_including_after_restart() {
        for clicked in [false, true] {
            let fixture = Fixture::new();
            let mut lib = fixture.open();
            start(&mut lib, "one");
            arm(&lib.db, 1, "one").unwrap();
            let mut clicks = usize::from(clicked);
            assert!(arm(&lib.db, 1, "one").is_err());
            drop(lib);
            let mut lib = fixture.open();
            recover(&mut lib, &[]).unwrap();
            assert_eq!(state(&lib), "uncertain");
            assert!(lib
                .db
                .execute("UPDATE warmup_tasks SET state='pending' WHERE id=1", [])
                .is_err());
            assert!(resolve(&mut lib, 1, "stale", true).is_err());
            assert!(arm(&lib.db, 1, "one").is_err());
            assert_eq!(clicks, usize::from(clicked));
            resolve(&mut lib, 1, "one", true).unwrap();
            assert!(resolve(&mut lib, 1, "one", true).is_err());
            lib.db
                .execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
                .unwrap();
            let batch = prepare(
                &mut lib,
                1,
                "two",
                Profile::default(),
                0,
                "",
                1,
                Platform::Threads,
            )
            .unwrap();
            assert_eq!(batch.caption, "Preserved text");
            assert!(arm(&lib.db, 1, "one").is_err());
            arm(&lib.db, 1, "two").unwrap();
            clicks += 1;
            assert_eq!(clicks, usize::from(clicked) + 1);
            recover(&mut lib, &[]).unwrap();
            resolve(&mut lib, 1, "two", false).unwrap();
            assert_eq!(state(&lib), "completed");
        }
    }
    #[test]
    fn clearing_activity_history_keeps_delivery_locked() {
        let fixture = Fixture::new();
        let mut lib = fixture.open();
        start(&mut lib,"guard");
        arm(&lib.db,1,"guard").unwrap();
        recover(&mut lib,&[]).unwrap();
        let (event,status):(i64,String)=lib.db.query_row("SELECT id,status FROM activity_log WHERE task_id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(status,"uncertain");
        lib.db.execute("DELETE FROM activity_log WHERE id=?",[event]).unwrap();
        drop(lib);
        let mut lib=fixture.open();
        assert!(arm(&lib.db,1,"guard").is_err());
        resolve(&mut lib,1,"guard",false).unwrap();
        assert_eq!(lib.db.query_row("SELECT count(*) FROM activity_log",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(state(&lib),"completed");
    }
    #[test]
    fn receipt_survives_final_transaction_rollback() {
        let fixture = Fixture::new();
        let mut lib = fixture.open();
        start(&mut lib, "one");
        arm(&lib.db, 1, "one").unwrap();
        lib.db
            .execute(
                "UPDATE publication_attempt SET phase='received' WHERE task=1",
                [],
            )
            .unwrap();
        let tx = lib.db.transaction().unwrap();
        assert_eq!(settle(&tx, 1, "one", "failed").unwrap(), "completed");
        tx.rollback().unwrap();
        assert!(prepare(
            &mut lib,
            1,
            "two",
            Profile::default(),
            0,
            "",
            1,
            Platform::Threads
        )
        .is_err());
        assert!(arm(&lib.db, 1, "two").is_err());
        recover(&mut lib, &[]).unwrap();
        assert_eq!(state(&lib), "completed");
        recover(&mut lib, &[]).unwrap();
        assert_eq!(state(&lib), "completed");
    }
    #[tokio::test]
    async fn disconnect_after_editor_click_cannot_replay_any_publish_rpc() {
        use serde_json::json;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        for step in [
            "draft",
            "share",
            "reel_share",
            "reel_schedule",
            "reel_schedule_controls",
            "story_share",
            "threads",
        ] {
            let fixture = Fixture::new();
            let mut lib = fixture.open();
            start(&mut lib, "first");
            if step == "draft" {
                lib.db
                    .execute("UPDATE publication_attempt SET draft=1", [])
                    .unwrap();
            }
            let rpc = if matches!(step, "threads" | "draft") {
                json!({"action":"threads_publish_guarded","draft":step=="draft"})
            } else {
                json!({"action":"instagram_publish_guarded","step":step})
            };
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let editor = tokio::spawn(async move {
                let mut clicks = 0;
                for _ in 0..2 {
                    let (socket, _) = listener.accept().await.unwrap();
                    let (reader, mut writer) = socket.into_split();
                    let mut lines = BufReader::new(reader).lines();
                    assert!(lines.next_line().await.unwrap().is_some());
                    writer
                        .write_all(if step == "draft" {
                            b"{\"event\":\"draft_permit\"}\n"
                        } else {
                            b"{\"event\":\"publication_permit\"}\n"
                        })
                        .await
                        .unwrap();
                    if lines.next_line().await.unwrap().as_deref() == Some("permit") {
                        clicks += 1;
                    }
                    // Drop the stream after recording the effect, before writing a result.
                }
                clicks
            });
            for _ in 0..2 {
                let attempt = Attempt {
                    database: fixture.0.join("queue.sqlite"),
                    id: 1,
                    token: "first".into(),
                };
                let result = ATTEMPT
                    .scope(
                        attempt,
                        crate::warmup::rpc_response(port, rpc.clone(), Some(3)),
                    )
                    .await;
                assert!(result.is_err());
                drop(lib);
                lib = fixture.open();
                recover(&mut lib, &[]).unwrap();
                assert_eq!(state(&lib), "uncertain");
            }
            assert_eq!(editor.await.unwrap(), 1, "{step}");
        }
    }
    #[test]
    fn folder_reservations_belong_to_task_and_content_survives_manual_retry() {
        let fixture = Fixture::new();
        let mut lib = fixture.open();
        let root = fixture.0.join("source");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.mp4"), b"original A").unwrap();
        std::fs::write(root.join("b.mp4"), b"original B").unwrap();
        let profile = Profile {
            material_source: "localFolder".into(),
            material_path: root.clone(),
            content_type: 0,
            mark_material_used: false,
            ..Default::default()
        };
        let mut paths = vec![];
        for (id, token) in [(1, "a"), (2, "b")] {
            lib.db.execute("INSERT INTO warmup_tasks(serial,config,due,state) VALUES('local','{}',0,'running')",[]).unwrap();
            let batch = prepare(
                &mut lib,
                id,
                token,
                profile.clone(),
                0,
                "",
                1,
                Platform::Instagram,
            )
            .unwrap();
            paths.push(batch.files[0].clone());
        }
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"original A");
        assert_eq!(std::fs::read(&paths[1]).unwrap(), b"original B");
        arm(&lib.db, 1, "a").unwrap();
        recover(&mut lib, &[]).unwrap();
        assert!(paths[0].is_file());
        assert!(!paths[1].exists());
        std::fs::write(root.join("a.mp4"), b"changed A").unwrap();
        resolve(&mut lib, 1, "a", true).unwrap();
        lib.db
            .execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        let retry = prepare(&mut lib, 1, "again", profile, 0, "", 1, Platform::Instagram).unwrap();
        assert_eq!(std::fs::read(&retry.files[0]).unwrap(), b"original A");
        arm(&lib.db, 1, "again").unwrap();
        recover(&mut lib, &[]).unwrap();
        resolve(&mut lib, 1, "again", false).unwrap();
        assert!(!paths[0].exists());
    }
    #[test]
    fn upgrade_v11_preserves_an_unanswered_permit_and_accepts_new_drafts() {
        let fixture = Fixture::new();
        let mut lib = fixture.open();
        lib.db.execute_batch("DROP TABLE publication_attempt;
            CREATE TABLE publication_attempt(task INTEGER PRIMARY KEY,token TEXT NOT NULL,phase TEXT NOT NULL,files TEXT NOT NULL,caption TEXT NOT NULL,allocation TEXT NOT NULL,keep_used INTEGER NOT NULL,folder TEXT NOT NULL,pinned INTEGER DEFAULT 0,confirmation INTEGER DEFAULT 0);
            DROP TABLE publication_file;
            CREATE TABLE publication_file(path TEXT PRIMARY KEY,task INTEGER NOT NULL,registry TEXT NOT NULL);
            INSERT INTO warmup_tasks(serial,config,due,state) VALUES('local','{}',0,'running');
            PRAGMA user_version=11;").unwrap();
        let cache = fixture
            .0
            .join("publication-attempts")
            .join(uuid::Uuid::new_v4().to_string());
        lib.db.execute("INSERT INTO publication_attempt VALUES(1,'saved','armed','[]','caption','null',1,?,0,0)",[cache.to_string_lossy()]).unwrap();
        crate::tasks::migrate(&mut lib.db).unwrap();
        recover(&mut lib, &[]).unwrap();
        assert_eq!(state(&lib), "uncertain");
        assert!(arm(&lib.db, 1, "saved").is_err());
        resolve(&mut lib, 1, "saved", false).unwrap();
        lib.db.execute("INSERT INTO warmup_tasks(serial,config,due,state) VALUES('local','{}',0,'running')",[]).unwrap();
        let p = Profile {
            content_type: 2,
            captions: "draft".into(),
            save_draft: true,
            ..Default::default()
        };
        prepare(&mut lib, 2, "new", p, 0, "", 1, Platform::Threads).unwrap();
        assert!(arm(&lib.db, 2, "new").is_err());
        arm_kind(&lib.db, 2, "new", true).unwrap();
        assert!(arm_kind(&lib.db, 2, "new", true).is_err());
    }
    #[test]
    fn migration_quarantines_previously_executed_posts_and_pre_guard_drafts() {
        let fixture = Fixture::new();
        let lib = fixture.open();
        for (state, started) in [("failed", Some(1)), ("pending", Some(2)), ("pending", None)] {
            lib.db
                .execute(
                    "INSERT INTO warmup_tasks(serial,config,due,state,started) VALUES('A',?,0,?,?)",
                    params![r#"{"script":"post"}"#, state, started],
                )
                .unwrap();
        }
        hold_prejournal_posts(&lib.db, false).unwrap();
        let states = lib
            .db
            .prepare("SELECT state FROM warmup_tasks ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(states, ["uncertain", "uncertain", "pending"]);
        lib.db
            .execute(
                "INSERT INTO warmup_tasks(serial,config,due,state) VALUES('A',?,0,'running')",
                [r#"{"script":"post","platform":"threads","profile":{"save_draft":true}}"#],
            )
            .unwrap();
        lib.db.execute("INSERT INTO publication_attempt(task,token,phase,files,caption,draft,keep_used,folder) VALUES(4,'old','prepared','[]','draft',0,1,'')",[]).unwrap();
        hold_prejournal_posts(&lib.db, true).unwrap();
        assert_eq!(
            lib.db
                .query_row(
                    "SELECT phase,draft FROM publication_attempt WHERE task=4",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
                )
                .unwrap(),
            ("armed".into(), true)
        );
        assert!(arm_kind(&lib.db, 4, "old", true).is_err());
    }
}
