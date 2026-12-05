mod task_api;
mod developer_api;
pub(crate) mod external_rpc;
pub mod api;
use md5::{Digest, Md5};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager, Emitter};

type Msg<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "avi", "mkv", "webm", "3gp", "flv", "wmv", "m4v",
];

pub(crate) struct Library {
    pub(crate) db: Connection,
    pub(crate) files: PathBuf,
}
impl Library {
    fn open(root: &Path) -> Msg<Self> {
        let files = root.join("upload/material");
        fs::create_dir_all(&files).map_err(err)?;
        let mut db = Connection::open(root.join("materials.sqlite3")).map_err(err)?;
        db.busy_timeout(std::time::Duration::from_secs(15))
            .map_err(err)?;
        db.execute_batch("PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS publication_material(material INTEGER PRIMARY KEY,task INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS material(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
            content_type INTEGER NOT NULL, title TEXT, username TEXT,
            no INTEGER NOT NULL DEFAULT 0, group_id INTEGER NOT NULL DEFAULT 0, used INTEGER NOT NULL DEFAULT 0,
            md5 TEXT NOT NULL, create_time TEXT DEFAULT CURRENT_TIMESTAMP);
          CREATE TABLE IF NOT EXISTS tags(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS material_tags(material_id INTEGER REFERENCES material(id) ON DELETE CASCADE,
            tag_id INTEGER REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY(material_id,tag_id));
          CREATE TABLE IF NOT EXISTS device_groups(id INTEGER PRIMARY KEY,name TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS group_platform(id INTEGER PRIMARY KEY REFERENCES device_groups(id) ON DELETE CASCADE,platform TEXT NOT NULL);").map_err(err)?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(err)?;
        if version < 2 {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(err)?;
            let legacy:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('material') WHERE name='title' AND [notnull]=1)",[],|r|r.get(0)).map_err(err)?;
            if legacy {
                // Preserve edited empty strings in earlier profiles. Fresh imports use NULL.
                tx.execute_batch(
                    "ALTER TABLE material RENAME COLUMN title TO old_title;
                    ALTER TABLE material RENAME COLUMN username TO old_username;
                    ALTER TABLE material ADD COLUMN title TEXT;
                    ALTER TABLE material ADD COLUMN username TEXT;
                    UPDATE material SET title=old_title, username=old_username;
                    ALTER TABLE material DROP COLUMN old_title;
                    ALTER TABLE material DROP COLUMN old_username;",
                )
                .map_err(err)?;
            }
            for ext in VIDEO_EXTENSIONS {
                tx.execute("UPDATE material SET content_type=0 WHERE content_type=1 AND lower(name) LIKE ?",[format!("%.{ext}")]).map_err(err)?;
            }
            tx.pragma_update(None, "user_version", 2).map_err(err)?;
            tx.commit().map_err(err)?;
        }
        if version < 3 {
            crate::accounts::migrate(&mut db)?;
        }
        if version < crate::tasks::SCHEMA_VERSION { crate::tasks::migrate(&mut db)?; }
        Ok(Self { db, files })
    }
}
pub(crate) async fn library<T: Send + 'static>(
    app: AppHandle,
    action: impl FnOnce(&mut Library) -> Msg<T> + Send + 'static,
) -> Msg<T> {
    let path = app.path().app_data_dir().map_err(err)?;
    tokio::task::spawn_blocking(move || {
        let mut lib=Library::open(&path)?;
        let revision=|db:&Connection|db.query_row("SELECT revision FROM task_revision WHERE id=1",[],|r|r.get::<_,i64>(0)).ok();
        let before=revision(&lib.db);
        let result=action(&mut lib);
        if revision(&lib.db)!=before {let _=app.emit("tasks_changed",());}
        result
    })
        .await
        .map_err(err)?
}
#[derive(Serialize)]
pub struct Item {
    id: i64,
    name: String,
    path: PathBuf,
    content_type: i64,
    title: Option<String>,
    username: Option<String>,
    no: i64,
    group_id: i64,
    used: i64,
    md5: String,
    create_time: String,
    tags: Vec<i64>,
}
#[derive(Serialize)]
pub struct Label {
    id: i64,
    name: String,
}
#[derive(Serialize)]
pub struct Snapshot {
    items: Vec<Item>,
    tags: Vec<Label>,
    groups: Vec<Label>,
    accounts: Vec<String>,
}
fn labels(db: &Connection, sql: &str) -> Msg<Vec<Label>> {
    let mut query = db.prepare(sql).map_err(err)?;
    let rows = query
        .query_map([], |r| {
            Ok(Label {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}
#[tauri::command]
pub async fn post_material_tags(app:AppHandle)->Msg<Vec<String>>{
    library(app,|lib|{
        let mut query=lib.db.prepare("SELECT name FROM tags ORDER BY id").map_err(err)?;
        let rows=query.query_map([],|r|r.get(0)).map_err(err)?;
        rows.collect::<Result<Vec<String>,_>>().map_err(err)
    }).await
}
#[tauri::command]
pub async fn material_groups(app: AppHandle) -> Msg<Vec<serde_json::Value>> {
    library(app, |lib| {
        let mut query=lib.db.prepare("SELECT g.*,p.platform FROM device_groups g LEFT JOIN group_platform p ON p.id=g.id ORDER BY g.id").map_err(err)?;
        let names:Vec<String>=query.column_names().map(|s|s.to_string()).collect();
        let groups=query.query_map([],|row|{
            let mut group=serde_json::Map::new();
            for (i,key) in names.iter().enumerate(){
                use rusqlite::types::ValueRef;
                let value=match row.get_ref(i)? {
                    ValueRef::Integer(n)=>serde_json::json!(n),ValueRef::Real(n)=>serde_json::json!(n),
                    ValueRef::Text(bytes)=>serde_json::json!(String::from_utf8_lossy(bytes)),
                    _=>serde_json::Value::Null
                };
                group.insert(key.clone(),value);
            }
            Ok(serde_json::Value::Object(group))
        }).map_err(err)?;
        groups.collect::<Result<_,_>>().map_err(err)
    })
    .await
}
#[tauri::command]
pub async fn material_group_create(app: AppHandle, name: String, platform: String) -> Msg<()> {
    library(app, move |lib| {
        if name.trim().is_empty() {
            return Err("Enter the group name".into());
        }
        let tx = lib.db.transaction().map_err(err)?;
        tx.execute("INSERT INTO device_groups(name) VALUES(?)", [name.trim()])
            .map_err(err)?;
        tx.execute(
            "INSERT INTO group_platform(id,platform) VALUES(?,?)",
            params![tx.last_insert_rowid(), platform],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    })
    .await
}
#[tauri::command]
pub async fn material_list(app: AppHandle) -> Msg<Snapshot> {
    library(app, |lib| {
        let db = lib.db.transaction().map_err(err)?;
        let mut links = std::collections::HashMap::<i64, Vec<i64>>::new();
        let mut stmt = db.prepare("SELECT material_id,tag_id FROM material_tags ORDER BY tag_id").map_err(err)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        for row in rows {
            let (material, tag) = row.map_err(err)?;
            links.entry(material).or_default().push(tag);
        }
        let mut stmt = db.prepare("SELECT id,name,content_type,title,username,no,group_id,used,md5,create_time FROM material ORDER BY id DESC").map_err(err)?;
        let items = stmt.query_map([], |r| {
            let id = r.get(0)?;
            let name: String = r.get(1)?;
            Ok(Item {
                id, path: material_path(&lib.files,&name), name,
                content_type: r.get(2)?, title: r.get(3)?, username: r.get(4)?,
                no: r.get(5)?, group_id: r.get(6)?, used: r.get(7)?,
                md5: r.get(8)?, create_time: r.get(9)?,
                tags: links.remove(&id).unwrap_or_default(),
            })
        }).map_err(err)?.collect::<Result<_,_>>().map_err(err)?;
        let accounts = db.prepare("SELECT DISTINCT username FROM account WHERE coalesce(username,'') <> '' ORDER BY username").map_err(err)?
            .query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_,_>>().map_err(err)?;
        Ok(Snapshot {
            items, tags: labels(&db, "SELECT id,name FROM tags ORDER BY id DESC")?,
            groups: labels(&db, "SELECT id,name FROM device_groups ORDER BY id")?, accounts,
        })
    }).await
}
#[tauri::command]
pub async fn material_pick(gallery: bool) -> Msg<Vec<PathBuf>> {
    let mut picker = rfd::AsyncFileDialog::new();
    if gallery {
        picker = picker.add_filter("Photos and videos", &["mp4", "jpg", "png", "jpeg"]);
    }
    Ok(picker
        .pick_files()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|f| f.path().to_owned())
        .collect())
}
#[tauri::command]
pub async fn material_field(
    app: AppHandle,
    ids: Vec<i64>,
    field: String,
    value: String,
    single: Option<bool>,
) -> Msg<()> {
    library(app, move |lib| {
        let v = match field.as_str() {
            "title" => value,
            "username" => value.trim().trim_start_matches('@').trim().into(),
            "group_id" | "no" => value.parse::<i64>().unwrap_or_default().max(0).to_string(),
            _ => return Err("Unknown field".into()),
        };
        let sql = format!("UPDATE material SET {field}=? WHERE id=?");
        let tx = lib.db.transaction().map_err(err)?;
        for id in ids {
            if tx.execute(&sql, params![v, id]).map_err(err)? != 1 {
                return Err("The material has already been removed".into());
            }
            if single==Some(true){
                tx.execute("UPDATE material SET title=coalesce(title,''),username=coalesce(username,'') WHERE id=? AND (title IS NULL OR username IS NULL)",[id]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    })
    .await
}
#[tauri::command]
pub async fn material_tag(app: AppHandle, id: Option<i64>, name: Option<String>) -> Msg<()> {
    library(app, move |lib| {
        match (id, name) {
            (Some(id), None) => lib.db.execute("DELETE FROM tags WHERE id=?", [id]),
            (id, Some(name)) if !name.trim().is_empty() => match id {
                None => lib
                    .db
                    .execute("INSERT INTO tags(name) VALUES(?)", [name.trim()]),
                Some(i) => lib
                    .db
                    .execute("UPDATE tags SET name=? WHERE id=?", params![name.trim(), i]),
            },
            _ => return Err("Enter the name tag".into()),
        }
        .map_err(err)?;
        Ok(())
    })
    .await
}
#[tauri::command]
pub async fn material_tag_items(
    app: AppHandle,
    ids: Vec<i64>,
    tags: Vec<i64>,
    add: bool,
) -> Msg<()> {
    library(app, move |lib| {
        let tx = lib.db.transaction().map_err(err)?;
        for id in ids {
            for tag in &tags {
                let sql = if add {
                    "INSERT OR IGNORE INTO material_tags VALUES(?,?)"
                } else {
                    "DELETE FROM material_tags WHERE material_id=? AND tag_id=?"
                };
                tx.execute(sql, params![id, tag]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    })
    .await
}
#[derive(Serialize)]
pub struct Cleanup {
    count: usize,
    files: usize,
    bytes: u64,
}

fn removal_candidates(
    db: &Connection,
    scope: &str,
    id: Option<i64>,
    group: i64,
) -> Msg<Vec<(i64, String)>> {
    let filter = match scope {
        "used" => "used<>0",
        "one" => "id=?1",
        "all" => "(?1=0 OR group_id=?1)",
        _ => return Err("Unknown operation".into()),
    };
    let mut q = db
        .prepare(&format!("SELECT id,name FROM material WHERE {filter} AND NOT EXISTS(SELECT 1 FROM publication_material WHERE material=id)"))
        .map_err(err)?;
    let input = if scope == "one" {
        id.unwrap_or(-1)
    } else {
        group
    };
    let mut rows = if scope == "used" {
        q.query([])
    } else {
        q.query([input])
    }
    .map_err(err)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        result.push((row.get(0).map_err(err)?, row.get(1).map_err(err)?));
    }
    Ok(result)
}
fn material_path(folder: &Path, name: &str) -> PathBuf {
    // Older Matrih+ records store the basename, newer records use material/<uuid>.<ext>.
    folder.join(Path::new(name).file_name().unwrap_or_default())
}
fn orphan_files(db: &Connection, folder: &Path, rows: &[(i64, String)]) -> Msg<Vec<PathBuf>> {
    let mut names = std::collections::BTreeMap::new();
    for (_, name) in rows {
        *names.entry(name).or_insert(0_i64) += 1;
    }
    let mut orphans = Vec::new();
    for (name, n) in names {
        let refs: i64 = db
            .query_row("SELECT COUNT(*) FROM material WHERE name=?", [name], |r| {
                r.get(0)
            })
            .map_err(err)?;
        let path = material_path(folder, name);
        if refs == n && path.try_exists().map_err(err)? {
            orphans.push(path)
        }
    }
    Ok(orphans)
}
#[tauri::command]
pub async fn material_cleanup_preview(app: AppHandle) -> Msg<Cleanup> {
    library(app, |lib| {
        let tx = lib.db.transaction().map_err(err)?;
        let rows = removal_candidates(&tx, "used", None, 0)?;
        let paths = orphan_files(&tx, &lib.files, &rows)?;
        let mut bytes = 0;
        for p in &paths {
            bytes += p.metadata().map_err(err)?.len()
        }
        Ok(Cleanup {
            count: rows.len(),
            files: paths.len(),
            bytes,
        })
    })
    .await
}
#[tauri::command]
pub async fn material_remove(
    app: AppHandle,
    scope: String,
    id: Option<i64>,
    group_id: i64,
) -> Msg<()> {
    library(app, move |lib| {
        let tx = lib
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        let rows = removal_candidates(&tx, &scope, id, group_id)?;
        let paths = orphan_files(&tx, &lib.files, &rows)?;
        let mut moved = Vec::new();
        let result = (|| {
            for p in paths {
                let tmp = lib
                    .files
                    .join(format!(".deleting-{}", uuid::Uuid::new_v4()));
                fs::rename(&p, &tmp).map_err(err)?;
                moved.push((p, tmp));
            }
            for (id, _) in rows {
                tx.execute("DELETE FROM material WHERE id=?", [id])
                    .map_err(err)?;
            }
            tx.commit().map_err(err)
        })();
        if let Err(e) = result {
            for (p, tmp) in moved {
                fs::rename(tmp, p).map_err(err)?
            }
            return Err(e);
        }
        for (_, tmp) in moved {
            fs::remove_file(tmp).map_err(err)?
        }
        Ok(())
    })
    .await
}
struct Staged(PathBuf);
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn import_slot(path: &Path, previous: i32) -> i32 {
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match filename.strip_prefix("sort_") {
        Some(rest) => rest
            .split('_')
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0),
        None => previous,
    }
}
fn import_file(lib: &mut Library, path: &Path, group: i64, tags: &[i64], slot: i32) -> Msg<bool> {
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    let kind = i64::from(!VIDEO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()));
    let mut src = fs::File::open(path).map_err(err)?;
    let temp = Staged(lib.files.join(format!(".import-{}", uuid::Uuid::new_v4())));
    let mut out = fs::File::create_new(&temp.0).map_err(err)?;
    let mut hash = Md5::new();
    let mut buffer = [0; 65536];
    loop {
        let n = src.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(err)?;
    }
    out.sync_all().map_err(err)?;
    drop(out);
    let md5: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mut name = format!("material/{}", uuid::Uuid::new_v4());
    if !extension.is_empty() {
        name.push('.');
        name.push_str(extension);
    }
    let target = material_path(&lib.files, &name);
    let tx = lib
        .db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    let fresh = !target.try_exists().map_err(err)?;
    if fresh {
        fs::rename(&temp.0, &target).map_err(err)?
    }
    let result = (|| {
        tx.execute(
            "INSERT INTO material(name,group_id,content_type,md5,no) VALUES(?,?,?,?,?)",
            params![name, group, kind, md5, slot],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        for t in tags {
            tx.execute(
                "INSERT OR IGNORE INTO material_tags VALUES(?,?)",
                params![id, t],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    })();
    if result.is_err() && fresh {
        fs::remove_file(&target).map_err(err)?
    }
    result.map(|_| true)
}
#[tauri::command]
pub async fn material_import(
    app: AppHandle,
    paths: Vec<PathBuf>,
    group_id: i64,
    tags: Vec<i64>,
) -> Msg<String> {
    library(app, move |lib| {
        let mut added = 0;
        let mut failures = Vec::new();
        let mut slot = 0;
        for p in paths {
            slot = import_slot(&p, slot);
            match import_file(lib, &p, group_id, &tags, slot) {
                Ok(true) => added += 1,
                Ok(false) => (),
                Err(e) => failures.push(format!(
                    "{} — {e}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        let mut msg = format!("Added: {added} .");
        if !failures.is_empty() {
            msg.push_str(&format!("Mistakes: {}", failures.join(", ")))
        }
        Ok(msg)
    })
    .await
}

async fn push_to_gallery(serial: &str, path: &Path) -> Msg<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if !["mp4", "jpg", "jpeg", "png"].contains(&ext.as_str()) {
        return Err("Select MP4, JPG, JPEG or PNG".into());
    }
    if !path.is_file() {
        return Err("Source file unavailable".into());
    }
    let name = format!("{}.{}", uuid::Uuid::new_v4(), ext);
    let remote = format!("/sdcard/DCIM/{name}");
    let stage = format!("/sdcard/DCIM/.{name}.part");
    let output = tokio::process::Command::new(crate::adb::executable())
        .args(["-s", serial, "push"])
        .arg(path)
        .arg(&stage)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(err)?;
    if !output.status.success() {
        let _ = crate::adb::run(Some(serial), &["shell", "rm", "-f", &stage]).await;
        return Err(format!(
            "Transmission error: {} {}",
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    if let Err(e) = crate::adb::run(Some(serial), &["shell", "mv", &stage, &remote]).await {
        let _ = crate::adb::run(Some(serial), &["shell", "rm", "-f", &stage]).await;
        return Err(e);
    }
    let uri = format!("file://{remote}");
    crate::adb::run(
        Some(serial),
        &[
            "shell",
            "am",
            "broadcast",
            "-a",
            "android.intent.action.MEDIA_SCANNER_SCAN_FILE",
            "-d",
            &uri,
        ],
    )
    .await
    .map_err(|e| format!("File saved in {remote} . Gallery update error: {e}"))?;
    Ok(remote)
}
#[tauri::command]
pub async fn gallery_push(serial: String, path: PathBuf) -> Msg<String> {
    push_to_gallery(&serial, &path).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_v7_upgrades_manual_snapshot_trigger() {
        let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        {
            let lib=Library::open(&root).unwrap();
            crate::warmup::queue::initialize(&lib.db).unwrap();
            lib.db.execute_batch("DROP TRIGGER task_native_params;
                CREATE TRIGGER task_native_params AFTER INSERT ON warmup_tasks BEGIN
                    INSERT INTO api_task_params(task_id,script_config) VALUES(NEW.id,NEW.config); END;
                PRAGMA user_version=7;").unwrap();
        }
        let lib=Library::open(&root).unwrap();
        crate::warmup::queue::initialize(&lib.db).unwrap();
        lib.db.execute_batch("CREATE TRIGGER snapshot_failure BEFORE INSERT ON api_task_params BEGIN SELECT RAISE(ABORT,'snapshot unavailable'); END;").unwrap();
        lib.db.execute("INSERT INTO warmup_tasks(serial,config,due) VALUES('A',?,0)",
            [r#"{"settings_group_id":null,"start_time":""}"#]).unwrap();
        assert_eq!(lib.db.pragma_query_value(None,"user_version",|row|row.get::<_,i64>(0)).unwrap(),crate::tasks::SCHEMA_VERSION);
        drop(lib);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migration_recovers_video_type_and_preserves_metadata_and_links() {
        let root = std::env::temp_dir().join(format!("matrih-upgrade-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let db = Connection::open(root.join("materials.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE material(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
           content_type INTEGER NOT NULL, title TEXT NOT NULL DEFAULT '', username TEXT NOT NULL DEFAULT '',
           no INTEGER DEFAULT 0,group_id INTEGER DEFAULT 0,used INTEGER DEFAULT 0,md5 TEXT NOT NULL, create_time TEXT DEFAULT CURRENT_TIMESTAMP);
           INSERT INTO material(name,content_type,title,username,md5) VALUES('material/sample.WEBM',1,'Signed','','abc');
           CREATE TABLE tags(id INTEGER PRIMARY KEY,name TEXT NOT NULL);
           INSERT INTO tags VALUES(3,'Tag');
           CREATE TABLE material_tags(material_id INTEGER REFERENCES material(id) ON DELETE CASCADE,tag_id INTEGER REFERENCES tags(id) ON DELETE CASCADE,PRIMARY KEY(material_id,tag_id));
           INSERT INTO material_tags VALUES(1,3);").unwrap();
        drop(db);
        let lib = Library::open(&root).unwrap();
        let fields:(i64,String,String,i64)=lib.db.query_row("SELECT content_type,title,username,tag_id FROM material JOIN material_tags ON id=material_id WHERE id=1",[],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
        assert_eq!(fields, (0, "Signed".into(), String::new(), 3));
        lib.db
            .execute(
                "INSERT INTO material(name,content_type,md5) VALUES('new.png',1,'abc')",
                [],
            )
            .unwrap();
        assert!(lib
            .db
            .query_row(
                "SELECT title IS NULL AND username IS NULL FROM material WHERE id=2",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn used_cleanup_preserves_shared_file_and_import_rollback() {
        let root = std::env::temp_dir().join(format!("matrih-library-{}", uuid::Uuid::new_v4()));
        let mut lib = Library::open(&root).unwrap();
        let source = root.join("sort_7_fixture.png");
        fs::write(&source, b"fixture").unwrap();
        import_file(&mut lib, &source, 3, &[], import_slot(&source, 0)).unwrap();
        let (id, name, slot): (i64, String, i64) = lib
            .db
            .query_row("SELECT id,name,no FROM material", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(slot, 7);
        lib.db
            .execute("UPDATE material SET used=1 WHERE id=?", [id])
            .unwrap();
        lib.db.execute("INSERT INTO material(name,content_type,md5) SELECT name,content_type,md5 FROM material WHERE id=?",[id]).unwrap();
        let rows = removal_candidates(&lib.db, "used", None, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(orphan_files(&lib.db, &lib.files, &rows).unwrap().is_empty());
        assert_eq!(
            fs::read(material_path(&lib.files, &name)).unwrap(),
            b"fixture"
        );
        let other = root.join("other.png");
        fs::write(&other, b"new fixture").unwrap();
        assert!(import_file(&mut lib, &other, 0, &[999], 0).is_err());
        assert_eq!(fs::read_dir(&lib.files).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
