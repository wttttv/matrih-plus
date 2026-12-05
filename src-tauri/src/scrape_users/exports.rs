use super::{err, Mode, Settings};
use crate::{activity, warmup::assignment::normalized_handle};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

const EXPORT_LAYOUT: i64 = 3;

pub(crate) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS scrape_export(
            task INTEGER PRIMARY KEY REFERENCES warmup_tasks(id) ON DELETE CASCADE,
            file TEXT NOT NULL,
            layout INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS scrape_name(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            task INTEGER NOT NULL REFERENCES scrape_export(task) ON DELETE CASCADE,
            name TEXT NOT NULL,
            UNIQUE(task,name)
        );
        CREATE INDEX IF NOT EXISTS scrape_export_file ON scrape_export(file);
        CREATE TABLE IF NOT EXISTS scrape_pending_export(
            task INTEGER PRIMARY KEY REFERENCES scrape_export(task) ON DELETE CASCADE
        );",
    )
    .map_err(err)?;
    let has_layout = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('scrape_export') WHERE name='layout')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(err)?;
    if !has_layout {
        db.execute(
            "ALTER TABLE scrape_export ADD COLUMN layout INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(err)?;
    }
    Ok(())
}

pub(super) fn filename(settings: &Settings) -> String {
    if settings.mode != Mode::Keyword {
        return format!("{}_{}.txt", settings.term, settings.mode.key());
    }
    let raw = &settings.term;
    let stripped = raw.trim().trim_matches('.');
    let mut stem = String::new();
    for c in stripped.chars() {
        if stem.len() + c.len_utf8() > 180 {
            break;
        }
        if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
            stem.push(c);
        } else {
            stem.push('_');
        }
    }
    let stem = stem.trim().trim_matches('.');
    let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
    format!(
        "{}~{}~users.txt",
        if stem.is_empty() { "keyword" } else { stem },
        &digest[..16]
    )
}

pub(super) fn collection_folder(data: &Path) -> PathBuf {
    data.join("download").join("matrih-users")
}

pub(super) fn ensure_directory(folder: &Path) -> Result<(), String> {
    let parent = folder.parent().ok_or("Undefined unloading folder")?;
    fs::create_dir_all(parent).map_err(err)?;
    if !fs::symlink_metadata(parent).map_err(err)?.is_dir() {
        return Err("The unloading folder should be in the regular directory".into());
    }
    fs::create_dir_all(folder).map_err(err)?;
    if !fs::symlink_metadata(folder).map_err(err)?.is_dir() {
        return Err("Download folder should be a regular directory".into());
    }
    Ok(())
}

pub(super) fn count(db: &Connection, task: i64) -> Result<u32, String> {
    db.query_row(
        "SELECT count(*) FROM scrape_name WHERE task=?",
        [task],
        |row| row.get(0),
    )
    .map_err(err)
}

fn upgrade_export(db: &Connection, task: i64, file: &str) -> Result<(), String> {
    let updated = db
        .execute(
            "UPDATE scrape_export SET file=?2,layout=?3 WHERE task=?1 AND layout<?3",
            params![task, file, EXPORT_LAYOUT],
        )
        .map_err(err)?;
    if updated > 0 {
        db.execute(
            "INSERT OR IGNORE INTO scrape_pending_export(task) VALUES(?)",
            [task],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn upgrade_from_snapshot(db: &Connection, task: i64) -> Result<(), String> {
    let config=db.query_row("SELECT t.config FROM warmup_tasks t JOIN scrape_export e ON e.task=t.id WHERE t.id=?1 AND e.layout<?2",
        params![task, EXPORT_LAYOUT],|row|row.get::<_,String>(0)).optional().map_err(err)?;
    if let Some(config) = config {
        let settings = Settings::read(&serde_json::from_str(&config).map_err(err)?)?;
        upgrade_export(db, task, &filename(&settings))?;
    }
    Ok(())
}

pub(super) fn accept(
    db: &mut Connection,
    task: i64,
    session: &str,
    settings: &Settings,
    names: Vec<String>,
    stop: &CancellationToken,
) -> Result<u32, String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let running=tx.query_row("SELECT EXISTS(SELECT 1 FROM warmup_tasks t JOIN activity_session s ON s.task=t.id
        WHERE t.id=?1 AND s.token=?2 AND t.state='running' AND json_extract(t.config,'$.script')='scrape_users')",
        params![task,session],|row|row.get::<_,bool>(0)).map_err(err)?;
    if stop.is_cancelled() || !running {
        return Err("Gathering stopped".into());
    }
    let mut total = count(&tx, task)?;
    let file = filename(settings);
    upgrade_export(&tx, task, &file)?;
    let prior = tx
        .query_row(
            "SELECT file FROM scrape_export WHERE task=?",
            [task],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    if prior.as_ref().is_some_and(|value| value != &file) {
        return Err("The name of the upload file has changed".into());
    }
    let before = total;
    for value in names {
        if total >= settings.limit {
            break;
        }
        let Some(name) = normalized_handle(&value) else {
            continue;
        };
        if total == 0 {
            tx.execute(
                "INSERT OR IGNORE INTO scrape_export(task,file,layout) VALUES(?1,?2,?3)",
                params![task, file, EXPORT_LAYOUT],
            )
            .map_err(err)?;
        }
        total += tx
            .execute(
                "INSERT OR IGNORE INTO scrape_name(task,name) VALUES(?1,?2)",
                params![task, name],
            )
            .map_err(err)? as u32;
    }
    if total > before {
        tx.execute(
            "INSERT OR IGNORE INTO scrape_pending_export(task) VALUES(?)",
            [task],
        )
        .map_err(err)?;
        activity::task_message(&tx, task, session, &format!("Names collected: {total}."))?;
    }
    if stop.is_cancelled() {
        return Err("Gathering stopped".into());
    }
    tx.commit().map_err(err)?;
    Ok(total)
}

pub(super) fn publish(
    db: &mut Connection,
    task: i64,
    folder: &Path,
) -> Result<Option<PathBuf>, String> {
    initialize(db)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    upgrade_from_snapshot(&tx, task)?;
    let filename = tx
        .query_row(
            "SELECT file FROM scrape_export WHERE task=?",
            [task],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?;
    let Some(filename) = filename else {
        return Ok(None);
    };
    if Path::new(&filename)
        .file_name()
        .and_then(|leaf| leaf.to_str())
        != Some(&filename)
        || !filename.ends_with(".txt")
    {
        return Err("Inadmissible name of the download file".into());
    }
    let mut stmt=tx.prepare("SELECT n.name FROM scrape_name n JOIN scrape_export e ON e.task=n.task WHERE e.file=?1 AND e.layout=?2 ORDER BY n.id")
        .map_err(err)?;
    let names = stmt
        .query_map(params![filename, EXPORT_LAYOUT], |row| {
            row.get::<_, String>(0)
        })
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    drop(stmt);
    if names.is_empty() {
        return Ok(None);
    }
    ensure_directory(folder)?;
    let file = folder.join(&filename);
    let mut previous = match fs::symlink_metadata(&file) {
        Ok(metadata) if metadata.is_file() && !metadata.permissions().readonly() => {
            fs::read_to_string(&file).map_err(err)?
        }
        Ok(_) => return Err("The upload file is protected or not a regular file".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(err(error)),
    };
    let mut existing: HashSet<_> = previous.lines().filter_map(normalized_handle).collect();
    let added: Vec<_> = names
        .into_iter()
        .filter(|name| existing.insert(name.clone()))
        .collect();
    if !added.is_empty() {
        if !previous.is_empty() && !previous.ends_with('\n') {
            previous.push('\n');
        }
        for name in added {
            previous.push_str(&name);
            previous.push('\n');
        }
        let tmp = folder.join(format!(".scrape-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> std::io::Result<()> {
            use std::os::unix::fs::OpenOptionsExt;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            output.write_all(previous.as_bytes())?;
            output.sync_all()?;
            drop(output);
            fs::rename(&tmp, &file)
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&tmp);
            return Err(err(error));
        }
    }
    tx.execute("DELETE FROM scrape_pending_export WHERE task IN (SELECT task FROM scrape_export WHERE file=?1 AND layout=?2)",
        params![filename, EXPORT_LAYOUT]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Some(file))
}

pub(crate) fn recover(db: &mut Connection, folder: &Path) -> Result<(), String> {
    initialize(db)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let mut legacy = tx
        .prepare("SELECT task FROM scrape_export WHERE layout<?")
        .map_err(err)?;
    let tasks = legacy
        .query_map([EXPORT_LAYOUT], |row| row.get::<_, i64>(0))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    drop(legacy);
    for task in tasks {
        if let Err(error) = upgrade_from_snapshot(&tx, task) {
            log::warn!("Settings of the old unloading task {task} : {error}");
        }
    }
    tx.commit().map_err(err)?;
    let mut statement=db.prepare("SELECT min(p.task) FROM scrape_pending_export p JOIN scrape_export e ON p.task=e.task WHERE e.layout=? GROUP BY e.file ORDER BY min(p.task)").map_err(err)?;
    let pending = statement
        .query_map([EXPORT_LAYOUT], |row| row.get::<_, i64>(0))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    drop(statement);
    for task in pending {
        if let Err(error) = publish(db, task, folder) {
            log::warn!("Restoration of unloading of the task {task} : {error}");
        }
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let interrupted=" FROM warmup_tasks t WHERE state IN ('running','cancelling') AND json_extract(CASE WHEN json_valid(config) THEN config ELSE '{}' END,'$.script')='scrape_users'";
    let detail="'Names collected: ' || (SELECT count(*) FROM scrape_name WHERE task=t.id) || '. Collection stopped when the app closed.' ||
        CASE WHEN EXISTS(SELECT 1 FROM scrape_pending_export WHERE task=t.id) THEN ' Export is pending.' ELSE '' END";
    tx.execute(
        &format!("INSERT INTO warmup_task_log(task_id,message) SELECT t.id,{detail}{interrupted}"),
        [],
    )
    .map_err(err)?;
    tx.execute(&format!("UPDATE warmup_tasks AS t SET
        message=CASE state WHEN 'cancelling' THEN 'cancel' ELSE {detail} END,
        state=CASE state WHEN 'cancelling' THEN 'cancelled' ELSE 'failed' END,finished=coalesce(finished,unixepoch())
        WHERE id IN (SELECT t.id{interrupted})"),[]).map_err(err)?;
    tx.commit().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixture {
        root: PathBuf,
        db: Connection,
    }

    impl Fixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("matrih-scrape-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let db = Self::open(&root);
            db.execute_batch("CREATE TABLE warmup_tasks(id INTEGER PRIMARY KEY,state TEXT,config TEXT,message TEXT,finished INTEGER);
                CREATE TABLE activity_session(task INTEGER,token TEXT);
                CREATE TABLE warmup_task_log(task_id INTEGER,message TEXT);
                INSERT INTO warmup_tasks(id,state,config) VALUES (1,'running','{\"script\":\"scrape_users\"}'), (2,'running','{\"script\":\"scrape_users\"}');
                INSERT INTO activity_session VALUES (1,'first'), (2,'second');").unwrap();
            initialize(&db).unwrap();
            Self { root, db }
        }

        fn open(root: &Path) -> Connection {
            let db = Connection::open(root.join("fixture.db")).unwrap();
            db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
            db
        }

        fn folder(&self) -> PathBuf {
            collection_folder(&self.root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|name| (*name).into()).collect()
    }

    #[test]
    fn publishes_each_committed_page_and_merges_old_bytes_and_retry() {
        let mut a = Fixture::new();
        let settings =
            Settings::read(&json!({"target_username":"@Alice","max_scrape_count":3})).unwrap();
        let stop = CancellationToken::new();
        let folder = a.folder();
        assert_eq!(publish(&mut a.db, 1, &folder).unwrap(), None);
        assert!(!folder.exists());
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(filename(&settings));
        fs::write(&path, b"@OLD\r\nlegacy").unwrap();
        assert_eq!(
            accept(
                &mut a.db,
                1,
                "first",
                &settings,
                names(&["@old", "New", "NEW", "bad name"]),
                &stop
            )
            .unwrap(),
            2
        );
        assert_eq!(publish(&mut a.db, 1, &folder).unwrap(), Some(path.clone()));
        assert_eq!(fs::read(&path).unwrap(), b"@OLD\r\nlegacy\nnew\n");
        a.db = Fixture::open(&a.root);
        assert_eq!(
            accept(
                &mut a.db,
                1,
                "first",
                &settings,
                names(&["new", "final", "over_limit"]),
                &stop
            )
            .unwrap(),
            3
        );
        assert_eq!(
            accept(
                &mut a.db,
                2,
                "second",
                &settings,
                names(&["final", "from_other"]),
                &stop
            )
            .unwrap(),
            2
        );
        publish(&mut a.db, 2, &folder).unwrap();
        assert_eq!(
            fs::read(path).unwrap(),
            b"@OLD\r\nlegacy\nnew\nfinal\nfrom_other\n"
        );
    }

    #[test]
    fn stop_and_session_reject_stale_pages_without_losing_already_accepted_names() {
        let mut a = Fixture::new();
        let settings =
            Settings::read(&json!({"mode":"keyword","search_keyword":"soccer"})).unwrap();
        let stop = CancellationToken::new();
        let folder = a.folder();
        assert!(accept(&mut a.db, 2, "first", &settings, names(&["wrong"]), &stop).is_err());
        assert_eq!(
            accept(&mut a.db, 1, "first", &settings, names(&["known"]), &stop).unwrap(),
            1
        );
        stop.cancel();
        assert!(accept(&mut a.db, 1, "first", &settings, names(&["late"]), &stop).is_err());
        let path = publish(&mut a.db, 1, &folder).unwrap().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"known\n");
    }

    #[test]
    fn file_conflict_does_not_destroy_data_and_republish_recovers_after_reopen() {
        let mut a = Fixture::new();
        let left = Settings::read(&json!({"mode":"keyword","search_keyword":"a/b"})).unwrap();
        let right = Settings::read(&json!({"mode":"keyword","search_keyword":"a\\b"})).unwrap();
        assert_ne!(filename(&left), filename(&right));
        let literal = filename(&left).trim_end_matches(".txt").to_owned();
        let literal = Settings::new(Mode::Keyword, &literal, 10).unwrap();
        assert_ne!(filename(&left), filename(&literal));
        let upper = Settings::new(Mode::Keyword, "CaseLower", 10).unwrap();
        let lower = Settings::new(Mode::Keyword, "caselower", 10).unwrap();
        assert_ne!(
            filename(&upper).to_lowercase(),
            filename(&lower).to_lowercase()
        );
        let relation_suffix = Settings::new(Mode::Keyword, "alice_followers", 10).unwrap();
        assert_ne!(filename(&relation_suffix), "alice_followers.txt");
        assert!(!filename(&left).contains('/'));
        let long = Settings::new(Mode::Keyword, &"𠮷".repeat(150), 10).unwrap();
        assert!(filename(&long).len() < 255);
        let folder = a.folder();
        let path = folder.join(filename(&left));
        fs::create_dir_all(&folder).unwrap();
        fs::write(&path, [0xff, 0x00]).unwrap();
        assert_eq!(
            accept(
                &mut a.db,
                1,
                "first",
                &left,
                names(&["first"]),
                &CancellationToken::new()
            )
            .unwrap(),
            1
        );
        assert!(publish(&mut a.db, 1, &folder).is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xff, 0x00]);
        a.db = Fixture::open(&a.root);
        fs::remove_file(&path).unwrap();
        recover(&mut a.db, &folder).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first\n");
        let (state, message, finish): (String, String, i64) =
            a.db.query_row(
                "SELECT state,message,finished FROM warmup_tasks WHERE id=1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "failed");
        assert!(message.starts_with("Names collected: 1."));
        assert!(finish > 0);
        assert_eq!(
            a.db.query_row("SELECT count(*) FROM scrape_pending_export", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
    }
    #[test]
    fn previous_layout_recovers_accepted_names_and_retry_uses_the_same_new_file() {
        let mut a = Fixture::new();
        let settings = Settings::read(&json!({"mode":"keyword","search_keyword":"Rain"})).unwrap();
        a.db.execute(
            "UPDATE warmup_tasks SET config=? WHERE id=1",
            [
                json!({"script":"scrape_users","mode":"keyword","search_keyword":"Rain"})
                    .to_string(),
            ],
        )
        .unwrap();
        a.db.execute(
            "INSERT INTO scrape_export(task,file) VALUES(1,'Rain.txt')",
            [],
        )
        .unwrap();
        a.db.execute("INSERT INTO scrape_name(task,name) VALUES(1,'before')", [])
            .unwrap();
        let folder = a.folder();
        fs::create_dir_all(&folder).unwrap();
        let legacy = folder.parent().unwrap().join("Rain.txt");
        fs::write(&legacy, b"older file\n").unwrap();
        a.db.execute_batch(
            "DROP TABLE scrape_pending_export; ALTER TABLE scrape_export DROP COLUMN layout;",
        )
        .unwrap();
        a.db = Fixture::open(&a.root);
        recover(&mut a.db, &folder).unwrap();
        assert_eq!(
            fs::read(folder.join(filename(&settings))).unwrap(),
            b"before\n"
        );
        assert_eq!(fs::read(&legacy).unwrap(), b"older file\n");
        a.db.execute("UPDATE warmup_tasks SET state='running' WHERE id=1", [])
            .unwrap();
        assert_eq!(
            accept(
                &mut a.db,
                1,
                "first",
                &settings,
                names(&["before", "after"]),
                &CancellationToken::new()
            )
            .unwrap(),
            2
        );
        let path = publish(&mut a.db, 1, &folder).unwrap().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"before\nafter\n");
    }
    #[test]
    fn casefolded_legacy_path_stays_untouched_when_both_queries_recover() {
        let mut a = Fixture::new();
        let folder = a.folder();
        fs::create_dir_all(&folder).unwrap();
        let legacy = folder.parent().unwrap().join("Rain.txt");
        fs::write(&legacy, b"legacy_upper\n").unwrap();
        for (id, query, name) in [(1, "Rain", "upper"), (2, "rain", "lower")] {
            a.db.execute(
                "UPDATE warmup_tasks SET config=?2 WHERE id=?1",
                params![
                    id,
                    json!({"script":"scrape_users","mode":"keyword","search_keyword":query})
                        .to_string()
                ],
            )
            .unwrap();
            a.db.execute(
                "INSERT INTO scrape_export(task,file) VALUES(?1,?2)",
                params![id, format!("{query}.txt")],
            )
            .unwrap();
            a.db.execute(
                "INSERT INTO scrape_name(task,name) VALUES(?1,?2)",
                params![id, name],
            )
            .unwrap();
        }
        recover(&mut a.db, &folder).unwrap();
        assert_eq!(fs::read(&legacy).unwrap(), b"legacy_upper\n");
        for (query, expected) in [("Rain", b"upper\n"), ("rain", b"lower\n")] {
            let settings = Settings::new(Mode::Keyword, query, 10).unwrap();
            assert_eq!(
                fs::read(folder.join(filename(&settings))).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn broken_legacy_row_does_not_block_current_pending_export_of_same_leaf() {
        let mut a = Fixture::new();
        let folder = a.folder();
        let settings = Settings::new(Mode::Keyword, "same query", 10).unwrap();
        a.db.execute("UPDATE warmup_tasks SET config='broken' WHERE id=1", [])
            .unwrap();
        a.db.execute(
            "INSERT INTO scrape_export(task,file) VALUES(1,?)",
            [filename(&settings)],
        )
        .unwrap();
        a.db.execute("INSERT INTO scrape_pending_export(task) VALUES(1)", [])
            .unwrap();
        accept(
            &mut a.db,
            2,
            "second",
            &settings,
            names(&["current"]),
            &CancellationToken::new(),
        )
        .unwrap();
        recover(&mut a.db, &folder).unwrap();
        assert_eq!(
            fs::read(folder.join(filename(&settings))).unwrap(),
            b"current\n"
        );
        let pending: i64 =
            a.db.query_row("SELECT task FROM scrape_pending_export", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(pending, 1);
    }
    #[test]
    fn previous_keyword_file_cannot_be_opened_as_current_relationship_export() {
        let mut a = Fixture::new();
        let folder = a.folder();
        fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let settings = Settings::new(Mode::Followers, "alice", 2).unwrap();
        let original = folder.parent().unwrap().join("alice_followers.txt");
        fs::write(&original, b"old_keyword\n").unwrap();
        accept(
            &mut a.db,
            2,
            "second",
            &settings,
            names(&["actual_follower"]),
            &CancellationToken::new(),
        )
        .unwrap();
        let path = publish(&mut a.db, 2, &folder).unwrap().unwrap();
        assert_ne!(path, original);
        assert_eq!(fs::read(path).unwrap(), b"actual_follower\n");
        assert_eq!(fs::read(original).unwrap(), b"old_keyword\n");
    }
}
