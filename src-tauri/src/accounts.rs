use crate::materials::library;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn migrate(db: &mut Connection) -> Result<()> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS account(
        id INTEGER PRIMARY KEY AUTOINCREMENT,email TEXT NOT NULL,pwd TEXT NOT NULL,
        username TEXT, device TEXT, packagename TEXT, platform TEXT NOT NULL DEFAULT 'instagram',
        logined INTEGER NOT NULL DEFAULT 0,status INTEGER NOT NULL DEFAULT 0,
        register_time TEXT DEFAULT CURRENT_TIMESTAMP,last_login_time TEXT DEFAULT CURRENT_TIMESTAMP);
        CREATE TABLE IF NOT EXISTS account_tags(account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        tag TEXT NOT NULL, PRIMARY KEY(account_id,tag));
        CREATE TABLE IF NOT EXISTS account_extra_usernames(account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        username TEXT NOT NULL UNIQUE);
        CREATE TABLE IF NOT EXISTS account_analytics(platform TEXT NOT NULL,username TEXT NOT NULL,nickname TEXT,country TEXT,
        user_id TEXT,account_created TEXT,followers INTEGER,following INTEGER,hearts INTEGER,videos INTEGER,friends INTEGER,synced_at INTEGER,
        PRIMARY KEY(platform,username));").map_err(err)?;
    initialize_match_binding(&tx)?;
    if tx.table_exists(None, "accounts").map_err(err)? {
        tx.execute_batch(
            "INSERT INTO account(username,email,pwd) SELECT DISTINCT username,'','' FROM accounts;
            DROP TABLE accounts;",
        )
        .map_err(err)?;
    }
    tx.pragma_update(None, "user_version", 3).map_err(err)?;
    tx.commit().map_err(err)
}

pub(crate) fn initialize_match_binding(db: &Connection) -> Result<()> {
    if db.table_exists(None,"account").map_err(err)? {
        db.execute_batch("CREATE TABLE IF NOT EXISTS account_match_binding(
            account INTEGER PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
            serial TEXT NOT NULL, package TEXT NOT NULL, android_user INTEGER NOT NULL
        );
        CREATE TRIGGER IF NOT EXISTS account_match_manual_move AFTER UPDATE OF device,packagename,platform ON account
        WHEN OLD.device IS NOT NEW.device OR OLD.packagename IS NOT NEW.packagename OR OLD.platform IS NOT NEW.platform
        BEGIN DELETE FROM account_match_binding WHERE account=NEW.id; END;").map_err(err)?;
    }
    Ok(())
}

#[derive(Default, Deserialize, Serialize)]
pub struct Account {
    id: Option<i64>,
    email: Option<String>,
    pwd: Option<String>,
    username: Option<String>,
    device: Option<String>,
    packagename: Option<String>,
    platform: Option<String>,
    logined: Option<i64>,
    status: Option<i64>,
    analytics: Option<serde_json::Value>,
    tags: Option<Vec<String>>,
    aliases: Option<Vec<String>>,
    matched_android_user: Option<u32>,
}
fn list(db: &Connection) -> Result<Vec<Account>> {
    let mut stmt=db.prepare("SELECT a.id,a.email,a.pwd,a.username,a.device,a.packagename,a.platform,a.logined,a.status,b.android_user
        FROM account a LEFT JOIN account_match_binding b ON b.account=a.id AND b.serial IS a.device AND b.package IS a.packagename
        ORDER BY a.id ASC").map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Account {
                id: r.get(0)?,
                email: r.get(1)?,
                pwd: r.get(2)?,
                username: r.get(3)?,
                device: r.get(4)?,
                packagename: r.get(5)?,
                platform: r.get(6)?,
                logined: r.get(7)?,
                status: r.get(8)?,
                matched_android_user: r.get(9)?,
                ..Default::default()
            })
        })
        .map_err(err)?;
    let mut tags = db
        .prepare("SELECT tag FROM account_tags WHERE account_id=? ORDER BY tag")
        .map_err(err)?;
    let mut aliases = db
        .prepare("SELECT username FROM account_extra_usernames WHERE account_id=? ORDER BY rowid")
        .map_err(err)?;
    let mut analytics=db.prepare("SELECT json_object('nickname',nickname,'userId',user_id,'createdAt',account_created,'followers',followers,'following',following,'hearts',hearts,'videos',videos,'friends',friends) FROM account_analytics WHERE platform=? AND username=?").map_err(err)?;
    let mut result = Vec::new();
    for row in rows {
        let mut a = row.map_err(err)?;
        for (stmt, target) in [(&mut tags, &mut a.tags), (&mut aliases, &mut a.aliases)] {
            *target = Some(
                stmt.query_map([a.id], |r| r.get(0))
                    .map_err(err)?
                    .collect::<rusqlite::Result<_>>()
                    .map_err(err)?,
            );
        }
        let data: Option<String> = analytics
            .query_row(params![a.platform, a.username], |r| r.get(0))
            .optional()
            .map_err(err)?;
        a.analytics = data
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(err)?;
        result.push(a);
    }
    Ok(result)
}
#[tauri::command]
pub async fn accounts_list(app: AppHandle) -> Result<Vec<Account>> {
    library(app, |lib| list(&lib.db)).await
}

fn save(db: &Connection, a: &Account) -> Result<i64> {
    let email = a.email.as_deref().unwrap_or("");
    let pwd = a.pwd.as_deref().unwrap_or("");
    let platform = a.platform.as_deref().unwrap_or("instagram");
    let values = params![
        email,
        pwd,
        a.username,
        a.device,
        a.packagename,
        platform,
        a.logined.unwrap_or(0),
        a.status.unwrap_or(0)
    ];
    if let Some(id) = a.id {
        if db.execute("UPDATE account SET email=?1,pwd=?2,username=?3,device=?4,packagename=?5,platform=?6,logined=?7,status=?8 WHERE id=?9",
            rusqlite::params_from_iter(values.iter().copied().chain(std::iter::once(&id as &dyn rusqlite::ToSql)))).map_err(err)?==0{return Err("Account deleted".into());}
        Ok(id)
    } else {
        db.execute("INSERT INTO account(email,pwd,username,device,packagename,platform,logined,status) VALUES(?,?,?,?,?,?,?,?)",values).map_err(err)?;
        Ok(db.last_insert_rowid())
    }
}
#[tauri::command]
pub async fn account_save(app: AppHandle, mut account: Account) -> Result<i64> {
    library(app,move|lib|{
    let name=account.username.as_deref().unwrap_or("").trim().trim_start_matches('@');
    if name.is_empty(){return Err("Enter the username".into());}
    let tx=lib.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
    let duplicate:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM account WHERE lower(username)=lower(?) AND platform=coalesce(?,'instagram') AND id<>coalesce(?,-1))",params![name,account.platform,account.id],|r|r.get(0)).map_err(err)?;
    if duplicate{return Err("This account already exists on this platform".into());}
    account.username=Some(name.to_owned());let id=save(&tx,&account)?;tx.commit().map_err(err)?;Ok(id)
}).await
}

#[tauri::command]
pub async fn accounts_change(
    app: AppHandle,
    ids: Vec<i64>,
    action: String,
    value: String,
) -> Result<()> {
    library(app, move |lib| {
        let tx = lib.db.transaction().map_err(err)?;
        if action == "clear_analytics" {
            tx.execute("DELETE FROM account_analytics", [])
                .map_err(err)?;
        } else if action == "clear_tags" {
            tx.execute("DELETE FROM account_tags", []).map_err(err)?;
        } else {
            for id in ids {
                match action.as_str() {
                    "delete" => tx.execute("DELETE FROM account WHERE id=?", [id]),
                    "enable" | "disable" => tx.execute(
                        "UPDATE account SET status=? WHERE id=?",
                        params![(action == "disable") as i64, id],
                    ),
                    "login" => tx.execute("UPDATE account SET logined=CASE WHEN logined=1 THEN 0 ELSE 1 END WHERE id=?", [id]),
                    "tag_add" => tx.execute(
                        "INSERT OR IGNORE INTO account_tags VALUES(?,?)",
                        params![id, value],
                    ),
                    "tag_remove" => tx.execute(
                        "DELETE FROM account_tags WHERE account_id=? AND tag=?",
                        params![id, value],
                    ),
                    "alias_add" => tx.execute(
                        "INSERT INTO account_extra_usernames VALUES(?,?)",
                        params![id, value],
                    ),
                    "alias_remove" => tx.execute(
                        "DELETE FROM account_extra_usernames WHERE account_id=? AND username=?",
                        params![id, value],
                    ),
                    _ => return Err("Unknown action".into()),
                }
                .map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    })
    .await
}
#[derive(Default, Serialize)]
pub struct ImportReport {
    added: usize,
    updated: usize,
    skipped: usize,
    failed: Vec<String>,
}
#[tauri::command]
pub async fn accounts_import(
    app: AppHandle,
    rows: Vec<Account>,
    mode: String,
    default_platform: String,
) -> Result<ImportReport> {
    use tauri::Emitter;
    let handle = app.clone();
    library(app, move |lib| {
        import_rows(
            &mut lib.db,
            rows,
            &mode,
            &default_platform,
            |current, total| {
                let _ = handle.emit(
                    "account_import_progress",
                    serde_json::json!({"current":current,"total":total}),
                );
            },
        )
    })
    .await
}
fn import_rows(
    db: &mut Connection,
    rows: Vec<Account>,
    mode: &str,
    default_platform: &str,
    progress: impl Fn(usize, usize),
) -> Result<ImportReport> {
    let total = rows.len();

    let mut report = ImportReport::default();
    let mut tx = db.transaction().map_err(err)?;
    let mut by_platform = std::collections::HashMap::new();
    let mut by_name = std::collections::HashMap::new();
    let normalize = |s: &str| {
        s.replace('@', "")
            .trim_matches([' ', '\t', '\r', '\n'])
            .to_ascii_lowercase()
    };
    {
        let mut stmt = tx
            .prepare("SELECT id,username,platform FROM account WHERE username IS NOT NULL")
            .map_err(err)?;
        let stored = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(err)?;
        for row in stored {
            let (id, username, platform) = row.map_err(err)?;
            let key = normalize(&username);
            if !key.is_empty() {
                by_platform.entry((key.clone(), platform)).or_insert(id);
                by_name.entry(key).or_insert(id);
            }
        }
    }
    for (n, mut a) in rows.into_iter().enumerate() {
        let sp = tx.savepoint().map_err(err)?;
        let result = (|| -> Result<&str> {
            if a.username.is_none() && a.email.is_none() {
                return Ok("skipped");
            }
            let key = normalize(a.username.as_deref().unwrap_or(""));
            let platform = a.platform.as_deref().unwrap_or(default_platform).to_owned();
            a.id = by_platform.get(&(key.clone(), platform.clone())).copied();
            if a.id.is_none() && a.platform.is_none() {
                a.id = by_name.get(&key).copied();
            }
            if a.id.is_some() && mode == "incremental" {
                return Ok("skipped");
            }
            let id = if let Some(id) = a.id {
                sp.execute("UPDATE account SET email=coalesce(?1,email),pwd=coalesce(?2,pwd),username=coalesce(?3,username),device=coalesce(?4,device),packagename=coalesce(?5,packagename),platform=coalesce(?6,platform),logined=coalesce(?7,logined),status=coalesce(?8,status) WHERE id=?9",params![a.email,a.pwd,a.username,a.device,a.packagename,a.platform,a.logined,a.status,id]).map_err(err)?;
                id
            } else {
                a.platform = Some(platform.clone());
                save(&sp, &a)?
            };
            if let Some(tags) = a.tags {
                sp.execute("DELETE FROM account_tags WHERE account_id=?", [id])
                    .map_err(err)?;
                for tag in tags {
                    sp.execute(
                        "INSERT OR IGNORE INTO account_tags VALUES(?,?)",
                        params![id, tag],
                    )
                    .map_err(err)?;
                }
            }
            if a.id.is_none() && !key.is_empty() {
                by_platform.entry((key.clone(), platform)).or_insert(id);
                by_name.entry(key).or_insert(id);
            }
            Ok(if a.id.is_some() { "updated" } else { "added" })
        })();
        match result {
            Ok(kind) => {
                sp.commit().map_err(err)?;
                match kind {
                    "added" => report.added += 1,
                    "updated" => report.updated += 1,
                    _ => report.skipped += 1,
                }
            }
            Err(e) => report.failed.push(format!("{} — {}", n + 2, e)),
        }
        progress(n + 1, total);
    }
    tx.commit().map_err(err)?;
    Ok(report)
}
#[tauri::command]
pub async fn accounts_pick_workbook() -> Result<Option<Vec<u8>>> {
    let Some(f) = rfd::AsyncFileDialog::new()
        .add_filter("Excel", &["xlsx"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    tokio::fs::read(f.path()).await.map(Some).map_err(err)
}
#[derive(Default)]
pub struct ExportDestination(std::sync::Mutex<Option<(String, std::path::PathBuf)>>);
#[tauri::command]
pub async fn accounts_export_destination(
    state: tauri::State<'_, ExportDestination>,
) -> Result<Option<String>> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .add_filter("Excel", &["xlsx"])
        .set_file_name("accounts.xlsx")
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let token = uuid::Uuid::new_v4().to_string();
    *state.0.lock().map_err(err)? = Some((token.clone(), file.path().into()));
    Ok(Some(token))
}
async fn replace_workbook(path: &std::path::Path, bytes: Vec<u8>) -> Result<()> {
    let temp = path.with_file_name(format!(".matrih-{}.tmp", uuid::Uuid::new_v4()));
    let result = async {
        tokio::fs::write(&temp, bytes).await?;
        tokio::fs::rename(&temp, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result.map_err(err)
}
#[tauri::command]
pub async fn accounts_save_workbook(
    state: tauri::State<'_, ExportDestination>,
    token: String,
    bytes: Vec<u8>,
) -> Result<()> {
    let path = {
        let mut destination = state.0.lock().map_err(err)?;
        destination
            .take_if(|(key, _)| *key == token)
            .ok_or("Select the file again")?
            .1
    };
    replace_workbook(&path, bytes).await
}
#[tauri::command]
pub async fn account_profile(platform: String, username: String) -> Result<()> {
    let mut url = tauri::Url::parse(match platform.as_str() {
        "threads" => "https://www.threads.com",
        "instagram" => "https://www.instagram.com",
        _ => "https://www.tiktok.com",
    })
    .map_err(err)?;
    let name = username.strip_prefix('@').unwrap_or(&username);
    url.path_segments_mut()
        .unwrap()
        .push(&if platform != "instagram" {
            format!("@{name}")
        } else {
            name.into()
        });
    tokio::process::Command::new("open")
        .arg(url.as_str())
        .status()
        .await
        .map_err(err)?
        .success()
        .then_some(())
        .ok_or_else(|| "I was unable to open the profile".into())
}

#[tauri::command]
pub async fn account_current_package(serial: String) -> Result<String> {
    let result = crate::adb::run(Some(&serial), &["shell", "dumpsys", "window", "windows"]).await?;
    for line in result
        .lines()
        .filter(|l| l.contains("mCurrentFocus") || l.contains("mFocusedApp"))
    {
        for word in line.split_whitespace() {
            if let Some((package, _)) = word.split_once('/') {
                if package.contains('.')
                    && package
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
                {
                    return Ok(package.into());
                }
            }
        }
    }
    Err("It was not possible to identify the active package".into())
}

#[tauri::command]
pub async fn analytics_export(app: AppHandle, bytes: Vec<u8>) -> Result<String> {
    use tauri::Manager;
    let dir = app.path().app_data_dir().map_err(err)?.join("download");
    tokio::fs::create_dir_all(&dir).await.map_err(err)?;
    let path = dir.join("account_analytics.xlsx");
    replace_workbook(&path, bytes).await?;
    Ok(path.display().to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricSnapshot {
    username: String,
    nickname: Option<String>,
    user_id: Option<String>,
    created_at: Option<String>,
    followers: Option<i64>,
    following: Option<i64>,
    hearts: Option<i64>,
    videos: Option<i64>,
    friends: Option<i64>,
}
#[tauri::command]
pub async fn analytics_import(app: AppHandle, records: Vec<MetricSnapshot>) -> Result<usize> {
    library(app,move |lib|{
        let tx=lib.db.transaction().map_err(err)?;
        let mut imported=0;
        for r in records{
            // Legacy exports omit platform. Only an unambiguous owner can receive these metrics.
            let platform:Option<String>=tx.query_row("SELECT min(platform) FROM account WHERE username=? HAVING count(DISTINCT platform)=1",[&r.username],|row|row.get(0)).optional().map_err(err)?;
            if let Some(platform)=platform{
                tx.execute("INSERT OR REPLACE INTO account_analytics(platform,username,nickname,user_id,account_created,followers,following,hearts,videos,friends,synced_at) VALUES(?,?,?,?,?,?,?,?,?,?,unixepoch()*1000)",params![platform,r.username,r.nickname,r.user_id,r.created_at,r.followers,r.following,r.hearts,r.videos,r.friends]).map_err(err)?;
                imported+=1;
            }
        }
        tx.commit().map_err(err)?;Ok(imported)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(username: &str) -> Account {
        Account {
            username: Some(username.into()),
            platform: Some("instagram".into()),
            ..Default::default()
        }
    }
    #[test]
    fn import_identity_uses_platform_before_name_and_allows_email_only() {
        let mut db = Connection::open_in_memory().unwrap();
        migrate(&mut db).unwrap();
        let instagram = fixture("a@LiCe");
        let mut threads = fixture("alice");
        threads.platform = Some("threads".into());
        let email_only = || Account {
            email: Some("fixture@example.test".into()),
            ..Default::default()
        };
        let report = import_rows(
            &mut db,
            vec![
                instagram,
                threads,
                email_only(),
                email_only(),
                Account::default(),
            ],
            "incremental",
            "instagram",
            |_, _| {},
        )
        .unwrap();
        assert_eq!((report.added, report.skipped), (4, 1));
        let sparse = Account {
            username: Some("@alice".into()),
            status: Some(1),
            ..Default::default()
        };
        let report =
            import_rows(&mut db, vec![sparse], "overwrite", "instagram", |_, _| {}).unwrap();
        assert_eq!(report.updated, 1);
        let rows = list(&db).unwrap();
        assert_eq!(rows[0].status, Some(1));
        assert_eq!(rows[1].status, Some(0));
        assert!(rows[2].username.is_none());
    }
    #[test]
    fn upgrades_references_and_round_trips_sparse_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;CREATE TABLE accounts(username TEXT NOT NULL);INSERT INTO accounts VALUES('legacy');").unwrap();
        migrate(&mut db).unwrap();
        migrate(&mut db).unwrap();
        assert_eq!(list(&db).unwrap().len(), 1);
        let mut a = fixture("fixture");
        a.pwd = Some("fixture-value".into());
        a.tags = Some(vec!["a".into(), "a".into()]);
        let report = import_rows(&mut db, vec![a], "overwrite", "instagram", |_, _| {}).unwrap();
        assert_eq!(report.added, 1);
        let mut sparse = fixture("fixture");
        sparse.status = Some(1);
        let result =
            import_rows(&mut db, vec![sparse], "overwrite", "instagram", |_, _| {}).unwrap();
        assert_eq!(result.updated, 1);
        let record = list(&db).unwrap().pop().unwrap();
        assert_eq!(record.pwd.as_deref(), Some("fixture-value"));
        assert_eq!(record.tags.unwrap(), vec!["a"]);
        assert_eq!(record.status, Some(1));
        assert_eq!(
            import_rows(
                &mut db,
                vec![fixture("fixture")],
                "incremental",
                "instagram",
                |_, _| {}
            )
            .unwrap()
            .skipped,
            1
        );
        let mut clear = fixture("fixture");
        clear.tags = Some(vec![]);
        import_rows(&mut db, vec![clear], "overwrite", "instagram", |_, _| {}).unwrap();
        assert!(list(&db).unwrap().pop().unwrap().tags.unwrap().is_empty());
    }
}
