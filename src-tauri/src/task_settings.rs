use serde_json::{Map, Value};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};

static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[tauri::command]
pub(crate) fn load_super_marketing_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "super_marketing")?)
}

#[tauri::command]
pub(crate) fn save_super_marketing_settings(app: AppHandle, settings: crate::device_ops::switch_account::super_marketing::Preferences) -> Result<(), String> {
    let _lock = WRITE_LOCK.lock().map_err(|error| error.to_string())?;
    let values = serde_json::to_value(settings).map_err(|error|error.to_string())?;
    write(&profile_path(&app,None,"super_marketing")?, values.as_object().ok_or("Campaign settings are not available")?)
}

#[tauri::command]
pub fn load_scrape_users_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "scrape_users")?)
}

#[tauri::command]
pub fn load_follow_back_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "follow_back")?)
}

#[tauri::command]
pub fn save_follow_back_settings(app: AppHandle, settings: crate::device_ops::switch_account::follow_back::Settings) -> Result<(), String> {
    let _lock = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let fields = serde_json::to_value(settings).map_err(|e|e.to_string())?;
    write(&profile_path(&app, None, "follow_back")?, fields.as_object().ok_or("No response follow settings")?)
}

#[tauri::command]
pub fn save_scrape_users_settings(app: AppHandle, mut settings: Map<String, Value>) -> Result<(), String> {
    let _lock=WRITE_LOCK.lock().map_err(|e|e.to_string())?;
    settings.retain(|name,value|match name.as_str() {
        "scrape_mode" => value.as_str().is_some_and(|mode|matches!(mode,"followers"|"following"|"keyword")),
        "target_username"|"search_keyword" => value.is_string(),
        "max_scrape_count" => value.as_u64().is_some_and(|limit|(1..=1000).contains(&limit)),
        _ => false,
    });
    write(&profile_path(&app,None,"scrape_users")?,&settings)
}

#[tauri::command]
pub fn load_delete_reel_settings(app: AppHandle) -> Result<i32, String> {
    let file = path(&app)?.with_file_name("delete_reel_settings.json");
    let settings = read(&file).unwrap_or_default();
    let read_threshold = |key| {
        let value = settings.get(key)?;
        crate::delete_reels::threshold(value).ok()
            .or_else(||value.as_str()?.parse::<i32>().ok())
    };
    let native = read_threshold("max_views");
    let form = read_threshold("maxViews");
    Ok(native.filter(|n|*n != -1).or(form).or(native).unwrap_or(0))
}

#[tauri::command]
pub fn save_delete_reel_settings(app: AppHandle, max_views: i32) -> Result<(), String> {
    let _lock = WRITE_LOCK.lock().map_err(|e|e.to_string())?;
    let file = path(&app)?.with_file_name("delete_reel_settings.json");
    write(&file,&Map::from_iter([("maxViews".into(),Value::from(max_views))]))
}

#[tauri::command]
pub fn load_boost_comment_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "boost_comments")?)
}

#[tauri::command]
pub fn save_boost_comment_settings(app: AppHandle, mut settings: Map<String, Value>) -> Result<(), String> {
    let _lock = WRITE_LOCK.lock().map_err(|e|e.to_string())?;
    settings.retain(|key,_|crate::boost_comments::field(key));
    write(&profile_path(&app, None, "boost_comments")?, &settings)
}

#[tauri::command]
pub fn load_threads_message_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "mass_dm")?)
}

#[tauri::command]
pub fn save_threads_message_settings(app: AppHandle, mut settings: Map<String, Value>) -> Result<(), String> {
    let _lock = WRITE_LOCK.lock().map_err(|error|error.to_string())?;
    settings.retain(|key,value| matches!(key.as_str(),"target_users"|"message_content") && value.is_string()
        || key=="recipient_file" && value.is_boolean());
    write(&profile_path(&app, None, "mass_dm")?, &settings)
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("data/before_run_script_settings.json"))
}

fn read(path: &Path) -> Result<Map<String, Value>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub fn task_close_app(app: AppHandle) -> Result<bool, String> {
    Ok(read(&path(&app)?)?.get("close_app") != Some(&Value::Bool(false)))
}

#[tauri::command]
pub fn set_task_close_app(app: AppHandle, enabled: bool) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let path = path(&app)?;
    let mut values = read(&path)?;
    values.insert("close_app".into(), Value::Bool(enabled));
    write(&path, &values)
}

fn write(path: &Path, values: &Map<String, Value>) -> Result<(), String> {
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let bytes = serde_json::to_vec_pretty(values).map_err(|e| e.to_string())?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

fn profile_path(app: &AppHandle, group: Option<u64>, script: &str) -> Result<PathBuf, String> {
    let file = match group {
        Some(id) => format!("group_{id}_{script}_settings.json"),
        None => format!("{script}_settings.json"),
    };
    Ok(path(app)?.with_file_name(file))
}

pub(crate) fn load_threads_profile_group(app: &AppHandle, group: u64) -> Result<Map<String, Value>, String> {
    read(&profile_path(app, Some(group), "profile")?)
}

#[tauri::command]
pub fn load_threads_profile(app: AppHandle) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, None, "profile")?)
}

#[tauri::command]
pub fn save_threads_profile(app: AppHandle, mut changes: Map<String, Value>) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    changes.retain(|key, _| matches!(key.as_str(),
        "profile_order" | "nicknames" | "usernames" | "bios" | "link_urls" | "avatars_path" | "account_privacy"));
    write(&profile_path(&app, None, "profile")?, &changes)
}

#[tauri::command]
pub fn load_warmup_profile(
    app: AppHandle,
    group: Option<u64>,
) -> Result<Map<String, Value>, String> {
    read(&profile_path(&app, group, "account_warmup")?)
}

#[tauri::command]
pub fn save_warmup_profile(
    app: AppHandle,
    group: Option<u64>,
    changes: Map<String, Value>,
) -> Result<(), String> {
    merge_profile(profile_path(&app, group, "account_warmup")?, changes)
}

fn merge_profile(path: PathBuf, changes: Map<String, Value>) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let mut values = read(&path)?;
    values.extend(changes);
    write(&path, &values)
}

pub(crate) fn read_post(path: &Path) -> Result<Map<String, Value>, String> {
    match fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice::<Value>(&data)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e.to_string()),
    }
}
#[tauri::command]
pub fn load_post_profile(app: AppHandle, group: Option<u64>) -> Result<Map<String, Value>, String> {
    read_post(&profile_path(&app, group, "post")?)
}

pub(crate) fn group_post_overlay(
    app: &AppHandle,
    group: u64,
) -> Result<Map<String, Value>, String> {
    let file = profile_path(app, Some(group), "post")?;
    if !file.try_exists().map_err(|e| e.to_string())? {
        return Err(format!(
            "There is no file settings of the publication group {group}"
        ));
    }
    read(&file).map_err(|e| format!("group_config_unavailable: {e}"))
}

#[tauri::command]
pub fn save_post_profile(
    app: AppHandle,
    group: Option<u64>,
    changes: Map<String, Value>,
) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let path = profile_path(&app, group, "post")?;
    let mut values = read_post(&path)?;
    values.extend(changes);
    write(&path, &values)
}

#[tauri::command]
pub fn assistant_settings(app: AppHandle) -> Result<Map<String, Value>, String> {
    read(&path(&app)?.with_file_name("assistant_settings.json"))
}

#[tauri::command]
pub fn save_assistant_settings(app: AppHandle, changes: Map<String, Value>) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let file = path(&app)?.with_file_name("assistant_settings.json");
    let mut values = read(&file)?;
    values.extend(changes);
    write(&file, &values)
}

#[tauri::command]
pub fn load_launch_options(app: AppHandle) -> Result<Map<String, Value>, String> {
    read(&path(&app)?)
}

#[tauri::command]
pub fn save_launch_options(app: AppHandle, changes: Map<String, Value>) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let path = path(&app)?;
    let mut values = read(&path)?;
    values.extend(changes);
    write(&path, &values)
}

tokio::task_local! {pub(crate) static STORY_DEVICE:(AppHandle,String);}
type UserMap = std::collections::HashMap<String, String>;

pub(crate) fn work_users_snapshot(app: &AppHandle) -> Result<UserMap, String> {
    read_users(&path(app)?.with_file_name("work_profile_user.json"))
}

pub(crate) fn scheduled_work_users(db: &rusqlite::Connection) -> Result<UserMap, String> {
    match db.path().filter(|path| !path.is_empty()).and_then(|path| Path::new(path).parent()) {
        Some(root) => read_users(&root.join("data/work_profile_user.json")),
        None => Ok(UserMap::new()),
    }
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit())
}

fn read_users(file: &Path) -> Result<UserMap, String> {
    let mut users: UserMap = match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == ErrorKind::NotFound => UserMap::new(),
        Err(e) => return Err(e.to_string()),
    };
    users.retain(|_, id| {
        *id = id.trim().to_owned();
        digits(id) && id != "0"
    });
    Ok(users)
}

#[derive(Default)]
struct HostUsers {
    checked: Option<std::time::Instant>,
    modified: Option<std::time::SystemTime>,
    users: UserMap,
}
static HOST_USERS: std::sync::OnceLock<Mutex<HostUsers>> = std::sync::OnceLock::new();

pub(crate) fn remember_alias(app: &AppHandle, serial: &str, physical: &str) -> Result<(), String> {
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let file = path(app)?.with_file_name("device_aliases.json");
    let mut aliases = read(&file)?;
    if aliases.get(serial).and_then(Value::as_str) != Some(physical) {
        aliases.insert(serial.into(), Value::String(physical.into()));
        write(&file, &aliases)?;
    }
    Ok(())
}
fn saved_alias(app: &AppHandle, serial: &str) -> Result<Option<String>, String> {
    let file = path(app)?.with_file_name("device_aliases.json");
    Ok(read(&file)?
        .get(serial)
        .and_then(Value::as_str)
        .map(str::to_owned))
}
async fn physical_serial(app: &AppHandle, serial: &str) -> Option<String> {
    app.state::<crate::adb::DeviceCache>()
        .0
        .lock()
        .await
        .iter()
        .find(|((s, _), _)| s == serial)
        .map(|(_, id)| id.clone())
}

fn host_user(file: &Path, serial: &str, physical: Option<&str>) -> Result<Option<String>, String> {
    let mut cache = HOST_USERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|e| e.to_string())?;
    if cache
        .checked
        .is_none_or(|last| last.elapsed() >= std::time::Duration::from_secs(2))
    {
        let modified = fs::metadata(file).and_then(|m| m.modified()).ok();
        if cache.checked.is_none() || modified != cache.modified {
            if let Ok(users) = read_users(file) {
                cache.users = users;
                cache.modified = modified;
            }
        }
        cache.checked = Some(std::time::Instant::now());
    }
    Ok(cache
        .users
        .get(serial)
        .or_else(|| physical.and_then(|id| cache.users.get(id)))
        .cloned())
}

pub(crate) async fn current_host_user(fallback: Option<&str>) -> Result<Option<String>, String> {
    if let Ok((app, serial)) = STORY_DEVICE.try_with(Clone::clone) {
        let file = path(&app)?.with_file_name("work_profile_user.json");
        host_user(
            &file,
            &serial,
            physical_serial(&app, &serial).await.as_deref(),
        )
    } else {
        Ok(fallback.map(str::to_owned))
    }
}

pub(crate) async fn work_users(
    app: &AppHandle,
    serial: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let file = path(app)?.with_file_name("work_profile_user.json");
    let physical = physical_serial(app, serial).await;
    let users = read_users(&file).unwrap_or_default();
    let worker = physical
        .as_deref()
        .and_then(|id| users.get(id))
        .or_else(|| users.get(serial))
        .cloned();
    Ok((worker, host_user(&file, serial, physical.as_deref())?))
}
#[tauri::command]
pub async fn get_work_profile_user(
    app: AppHandle,
    serial: String,
) -> Result<Option<String>, String> {
    Ok(work_users(&app, &serial).await?.0)
}
#[tauri::command]
pub async fn set_work_profile_user(
    app: AppHandle,
    serials: Vec<String>,
    user_id: String,
) -> Result<(), String> {
    let mut keys = Vec::with_capacity(serials.len());
    for serial in serials {
        let physical = match physical_serial(&app, &serial).await {
            Some(id) => Some(id),
            None => saved_alias(&app, &serial)?,
        };
        keys.push((serial, physical));
    }
    let _guard = WRITE_LOCK.lock().map_err(|e| e.to_string())?;
    let file = path(&app)?.with_file_name("work_profile_user.json");
    let mut users = read_users(&file).unwrap_or_default();
    let value = user_id.trim();
    if !value.is_empty() && !digits(value) {
        return Err("Incorrect Android user number".into());
    }
    for (serial, physical) in keys {
        users.remove(&serial);
        let key = physical.unwrap_or(serial);
        if value.is_empty() || value == "0" {
            users.remove(&key);
        } else {
            users.insert(key, value.to_owned());
        }
    }
    let values = users
        .into_iter()
        .map(|(key, id)| (key, Value::String(id)))
        .collect();
    write(&file, &values)?;
    *HOST_USERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|e| e.to_string())? = HostUsers::default();
    Ok(())
}

#[derive(serde::Serialize)]
pub struct DeviceUser {
    id: String,
    name: String,
    running: bool,
    is_primary: bool,
    is_work_profile: bool,
}
#[tauri::command]
pub async fn list_device_users(serial: String) -> Result<Vec<DeviceUser>, String> {
    let output = crate::adb::run(Some(&serial), &["shell", "pm", "list", "users"]).await?;
    let users: Vec<DeviceUser> = output
        .lines()
        .filter_map(|line| {
            let (info, tail) = line.split_once("UserInfo{")?.1.split_once('}')?;
            let (id, rest) = info.split_once(':')?;
            let id = id.trim();
            if !digits(id) {
                return None;
            }
            let (name, flags) = rest.rsplit_once(':')?;
            Some(DeviceUser {
                id: id.into(),
                name: name.trim().into(),
                running: tail.contains("running"),
                is_primary: id == "0",
                is_work_profile: u32::from_str_radix(flags.trim(), 16).unwrap_or(0) & 32 != 0,
            })
        })
        .collect();
    if users.is_empty() {
        Err("I couldn’t read the list of Android users".into())
    } else {
        Ok(users)
    }
}
#[tauri::command]
pub async fn probe_work_profile_user(
    serial: String,
    user_id: String,
    platform: String,
) -> Result<Value, String> {
    if !digits(&user_id) {
        return Err("Incorrect Android user number".into());
    }
    if !list_device_users(serial.clone())
        .await?
        .iter()
        .any(|u| u.id == user_id)
    {
        return Ok(serde_json::json!({"user_exists":false,"packages":[]}));
    }
    let raw = crate::adb::run(
        Some(&serial),
        &["shell", "pm", "list", "packages", "--user", &user_id],
    )
    .await?;
    let present: std::collections::HashSet<_> = raw
        .lines()
        .filter_map(|s| s.trim().strip_prefix("package:"))
        .collect();
    let target = match platform.as_str() {
        "threads" => "com.instagram.barcelona",
        "instagram" => "com.instagram.android",
        _ => return Err("Unknown platform".into()),
    };
    let packages: Vec<_> = [
        ("local.matrih.plus", "agent"),
        ("local.matrih.plus.test", "agent-test"),
        (target, platform.as_str()),
    ]
    .into_iter()
    .map(|(package, label)| {
        serde_json::json!({
            "package":package, "label":label, "present":present.contains(package)
        })
    })
    .collect();
    Ok(serde_json::json!({"user_exists":true,"packages":packages}))
}
