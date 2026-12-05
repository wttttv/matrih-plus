use crate::materials::library;
use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};
use tauri::AppHandle;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn media(path: &Path, image: bool) -> bool {
    let Some(ext) = path.extension().and_then(|x| x.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if image {
        matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tiff" | "svg"
        )
    } else {
        matches!(
            ext.as_str(),
            "mp4" | "mov" | "avi" | "mkv" | "webm" | "3gp" | "flv" | "wmv" | "m4v"
        )
    }
}

fn grouped(path: &Path) -> Option<(&str, i32)> {
    let stem = path.file_stem()?.to_str()?.strip_prefix("sort_")?;
    let (position, group) = stem.split_once('_')?;
    Some((group, position.parse().ok()?))
}

fn select_images(files: Vec<PathBuf>, count: usize) -> Vec<PathBuf> {
    let mut groups: BTreeMap<String, Vec<(i32, PathBuf)>> = BTreeMap::new();
    let mut loose = Vec::new();
    for file in files {
        if let Some((group, position)) = grouped(&file) {
            groups
                .entry(group.to_owned())
                .or_default()
                .push((position, file));
        } else {
            loose.push(file);
        }
    }
    loose.sort();
    let mut group = groups.into_values().next().unwrap_or_default();
    group.sort_by_key(|(position, _)| *position);
    group
        .into_iter()
        .map(|(_, file)| file)
        .chain(loose)
        .take(count)
        .collect()
}

fn files(dir: &Path, image: bool) -> Result<Vec<PathBuf>, String> {
    let mut result = Vec::new();
    for entry in fs::read_dir(dir).map_err(err)? {
        let entry = entry.map_err(err)?;
        if entry.file_type().map_err(err)?.is_file() && media(&entry.path(), image) {
            result.push(entry.path());
        }
    }
    Ok(result)
}

fn user_dir(root: &Path, username: &str) -> PathBuf {
    let stripped = username.trim_start_matches('@');
    let prefixed = if username.starts_with('@') {
        username.to_owned()
    } else {
        format!("@{username}")
    };
    for name in [username, stripped, &prefixed] {
        if username.is_empty() {
            break;
        }
        let mut parts = Path::new(name).components();
        if !matches!(parts.next(), Some(Component::Normal(_))) || parts.next().is_some() {
            continue;
        }
        let dir = root.join(name);
        if dir.exists() {
            return dir;
        }
    }
    root.to_owned()
}

pub(super) fn registry(root: &Path, dir: &Path) -> PathBuf {
    let name = if dir == root {
        "_root_shared"
    } else {
        dir.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("_root_shared")
    };
    root.join(".used_files").join(format!("{name}.txt"))
}
fn read_used(path: &Path) -> Result<BTreeSet<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(err(e)),
    }
}
fn write_used(path: &Path, names: &BTreeSet<String>) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("There is no registry catalogue")?;
    fs::create_dir_all(parent).map_err(err)?;
    let tmp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        for name in names {
            writeln!(f, "{name}")?;
        }
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(err)
}
pub(super) fn release(db: &mut Connection, root: &Path, files: &[PathBuf]) -> Result<(), String> {
    let Some(dir) = files.first().and_then(|p| p.parent()) else {
        return Ok(());
    };
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let path = registry(root, dir);
    let mut names = read_used(&path)?;
    let mut changed = false;
    for file in files {
        if let Some(name) = file.file_name().and_then(|s| s.to_str()) {
            changed |= names.remove(name);
        }
    }
    if changed {
        write_used(&path, &names)?;
    }
    tx.commit().map_err(err)
}

pub(super) fn remaining(root: &Path, username: &str, image: bool) -> Result<usize, String> {
    let root = root.canonicalize().map_err(err)?;
    let dir = user_dir(&root, username);
    let taken = read_used(&registry(&root, &dir))?;
    Ok(files(&dir, image)?
        .into_iter()
        .filter(|f| {
            f.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| !taken.contains(s))
        })
        .count())
}
pub(super) fn allocation_error(root: &Path, user: &str, image: bool, error: &str) -> String {
    let detail = if root.exists() && !user_dir(root, user).is_dir() {
        "Failed to read material folder".to_owned()
    } else if !root.exists() {
        format!("[no_material] Material path not found: {root:?}")
    } else if error.starts_with("[no_material]") {
        let dir = user_dir(root, user);
        let kind = if image { "image" } else { "video" };
        let mut why = format!("[no_material] No available {kind} files found in {dir:?}");
        if user.is_empty() {
            why.push_str(": this task did not provide an account name, so only the root media folder was scanned");
        }
        if !user.is_empty() && dir == root {
            let plain = user.trim_start_matches('@');
            let prefixed = if user.starts_with('@') {
                user.to_owned()
            } else {
                format!("@{user}")
            };
            why.push_str(&format!(": no account folder matched (tried {plain:?}, {prefixed:?}), so only the root media folder was scanned"));
        }
        let entries = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>();
        let total = entries
            .iter()
            .filter(|p| p.is_file() && media(p, image))
            .count();
        if total > 0 {
            why.push_str(&format!(". All {total} {kind} file(s) here are already marked as used — add new files or reset the usage record for this folder"));
        } else {
            why.push_str(&format!(". The folder holds 0 {kind} file(s)"));
            let unsupported = entries
                .iter()
                .filter(|p| p.is_file() && !media(p, image))
                .count();
            if unsupported > 0 {
                why.push_str(&format!(
                    ", {unsupported} file(s) with an unsupported extension"
                ));
            }
        }
        let subfolders = entries.iter().filter(|p| p.is_dir()).count();
        if total == 0 && subfolders > 0 {
            why.push_str(&format!(" and {subfolders} subfolder(s) that were not scanned (material is only read one level deep)"));
        }
        if dir == root && entries.iter().any(|p| p.is_dir()) {
            why.push_str(&format!(". If the {kind}s live in those per-account subfolders, enable multi-account mode so the account name reaches this task, or point the media path directly at the folder that holds the files"));
        }
        why
    } else {
        error.to_owned()
    };
    format!("Failed to allocate material files (code 1): {detail}")
}

pub(super) fn allocate(
    db: &mut Connection,
    root: &Path,
    username: &str,
    image: bool,
    count: usize,
    mark: bool,
) -> Result<Vec<PathBuf>, String> {
    allocate_for(db,root,username,image,count,mark,None)
}
pub(super) fn allocate_for(db:&mut Connection,root:&Path,username:&str,image:bool,count:usize,mark:bool,owner:Option<(i64,&str)>)->Result<Vec<PathBuf>,String>{
    let root = root.canonicalize().map_err(err)?;
    let dir = user_dir(&root, username);
    let candidates = files(&dir, image)?;
    let registry = registry(&root, &dir);
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    super::delivery::verify_allocation(&tx,owner)?;
    let mut taken = read_used(&registry)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS publication_file(path TEXT PRIMARY KEY,task INTEGER NOT NULL,registry TEXT NOT NULL,legacy_used INTEGER NOT NULL DEFAULT 0)").map_err(err)?;
    let held=tx.prepare("SELECT path FROM publication_file WHERE registry=?").map_err(err)?.query_map([registry.to_string_lossy().as_ref()],|r|r.get::<_,String>(0)).map_err(err)?.collect::<Result<BTreeSet<_>,_>>().map_err(err)?;
    let mut available: Vec<_> = candidates
        .into_iter().filter(|p|!held.contains(p.to_string_lossy().as_ref()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !taken.contains(n))
        })
        .collect();
    let selected = if image {
        select_images(available, count)
    } else {
        available.sort();
        available.into_iter().take(1).collect()
    };
    if selected.is_empty() {
        return Err("[no_material] There are no files available in the folder".into());
    }
    if let Some((task,_))=owner{
        for path in &selected{
            tx.execute("INSERT INTO publication_file(path,task,registry) VALUES(?,?,?)",rusqlite::params![path.to_string_lossy(),task,registry.to_string_lossy()]).map_err(err)?;
        }
    }else if mark {
        for file in &selected {
            taken.insert(
                file.file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("Unreadable name of material")?
                    .to_owned(),
            );
        }
        write_used(&registry, &taken)?;
    }
    tx.commit().map_err(err)?;
    Ok(selected)
}

#[derive(Serialize)]
pub struct Counts {
    name: String,
    total: usize,
    used: usize,
    remaining: usize,
}
#[derive(Serialize)]
pub struct Stats {
    total: usize,
    used: usize,
    remaining: usize,
    folders: Vec<Counts>,
}

#[tauri::command]
pub async fn post_folder_stats(
    app: AppHandle,
    folder_path: PathBuf,
    content_type: u8,
) -> Result<Stats, String> {
    library(app, move |_lib| {
        let root = folder_path.canonicalize().map_err(err)?;

        let mut dirs = vec![root.clone()];
        for entry in fs::read_dir(&root).map_err(err)? {
            let entry = entry.map_err(err)?;
            if entry.file_type().map_err(err)?.is_dir()
                && !entry.file_name().to_string_lossy().starts_with('.')
            {
                dirs.push(entry.path());
            }
        }
        dirs.sort();
        let mut stats = Stats {
            total: 0,
            used: 0,
            remaining: 0,
            folders: Vec::new(),
        };
        for dir in dirs {
            let list = files(&dir, content_type == 1)?;
            let total = list.len();
            let taken = read_used(&registry(&root, &dir))?;
            let used = list
                .iter()
                .filter(|file| {
                    file.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| taken.contains(n))
                })
                .count();
            stats.total += total;
            stats.used += used;
            stats.folders.push(Counts {
                name: dir.strip_prefix(&root).map_err(err)?.display().to_string(),
                total,
                used,
                remaining: total - used,
            });
        }
        stats.remaining = stats.total - stats.used;
        Ok(stats)
    })
    .await
}

#[tauri::command]
pub async fn post_folder_reset(app: AppHandle, folder_path: PathBuf) -> Result<(), String> {
    library(app, move |lib| {
        let tx = lib
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        let dir = folder_path.join(".used_files");
        match fs::remove_dir_all(dir) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(err(e)),
        }
        tx.commit().map_err(err)?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn post_folder_pick() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .pick_folder()
        .await
        .map(|f| f.path().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_unmarks_the_source_in_its_own_directory() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(uuid::Uuid::new_v4().to_string());
        let user = root.join("alice");
        fs::create_dir_all(&user).unwrap();
        fs::write(user.join("video.mp4"), b"named").unwrap();
        fs::write(root.join("video.mp4"), b"shared").unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        let unmarked = allocate(&mut db, &root, "alice", false, 1, false).unwrap();
        let marked = allocate(&mut db, &root, "alice", false, 1, true).unwrap();
        assert_eq!(unmarked, marked);
        allocate(&mut db, &root, "missing", false, 1, true).unwrap();
        assert!(allocate(&mut db, &root, "alice", false, 1, true).is_err());
        release(&mut db, &root, &unmarked).unwrap();
        assert!(read_used(&registry(&root, &user)).unwrap().is_empty());
        assert!(read_used(&registry(&root, &root))
            .unwrap()
            .contains("video.mp4"));
        assert_eq!(fs::read(user.join("video.mp4")).unwrap(), b"named");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn picks_first_group_and_fills_only_from_loose_files() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(uuid::Uuid::new_v4().to_string());
        let account = root.join("@alice");
        fs::create_dir_all(&account).unwrap();
        for name in [
            "sort_3_B.jpg",
            "sort_2_A.png",
            "sort_-1_A.jpg",
            "x.SVG",
            "else.heic",
        ] {
            fs::write(account.join(name), []).unwrap();
        }
        let mut db = Connection::open_in_memory().unwrap();
        let first = allocate(&mut db, &root, "alice", true, 5, true).unwrap();
        assert_eq!(
            first,
            ["sort_-1_A.jpg", "sort_2_A.png", "x.SVG"].map(|n| account.join(n))
        );
        assert_eq!(
            allocate(&mut db, &root, "alice", true, 5, false).unwrap(),
            [account.join("sort_3_B.jpg")]
        );
        fs::remove_dir_all(root).unwrap();
    }
}


pub(super) fn settle_reserved(db:&Connection,task:i64,consume:bool)->Result<(),String>{
    let mut stmt=db.prepare("SELECT registry,path FROM publication_file WHERE task=? AND (? OR legacy_used)").map_err(err)?;
    let rows=stmt.query_map(rusqlite::params![task,consume],|r|Ok((PathBuf::from(r.get::<_,String>(0)?),PathBuf::from(r.get::<_,String>(1)?)))).map_err(err)?;
    for row in rows{
        let (registry,path)=row.map_err(err)?;
        let mut used=read_used(&registry)?;
        let name=path.file_name().ok_or("No file name")?.to_string_lossy();
        let changed=if consume{used.insert(name.into_owned())}else{used.remove(name.as_ref())};
        if changed{write_used(&registry,&used)?;}
    }
    Ok(())
}
