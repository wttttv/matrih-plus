use super::{caption, folder};
use crate::materials::{self, Library};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Profile {
    #[serde(skip)]
    pub supplied: serde_json::Map<String,serde_json::Value>,
    pub content_type: u8,
    pub save_draft: bool,
    pub image_count: usize,
    pub material_source: String,
    pub material_path: PathBuf,
    pub materials_tags: String,
    pub material_list: Vec<String>,
    pub mark_material_used: bool,
    pub captions: String,
    pub caption_format: String,
    pub post_ratio: String,
    pub ai_label: bool,
    pub enable_setup_cover: bool,
    pub sound_wait_time: i64,
    pub sound_wait_time_min: u64,
    pub sound_wait_time_max: u64,
    pub upload_wait_time_min: u64,
    pub upload_wait_time_max: u64,
    pub upload_wait_time: i64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            supplied: Default::default(),
            content_type: 0,
            save_draft: false,
            image_count: 1,
            material_source: "materialLibrary".into(),
            material_path: PathBuf::new(),
            materials_tags: String::new(),
            material_list: Vec::new(),
            mark_material_used: true,
            captions: String::new(),
            caption_format: "multiline".into(),
            post_ratio: "default".into(),
            ai_label: false,
            enable_setup_cover: false,
            sound_wait_time: 10,
            sound_wait_time_min: 10,
            sound_wait_time_max: 15,
            upload_wait_time_min: 30,
            upload_wait_time_max: 60,
            upload_wait_time: 30,
            extra: Default::default(),
        }
    }
}

#[derive(serde::Serialize,serde::Deserialize)]
pub enum Release {
    Library(String),
    Folder(PathBuf, Vec<PathBuf>),
}
impl Release {
    pub fn apply(self, lib: &mut Library) -> Result<(), String> {
        match self {
            Self::Library(csv) => materials::api::release_files(lib, &csv),
            Self::Folder(root, files) => folder::release(&mut lib.db, &root, &files),
        }
    }
}
struct TemporaryFiles(Vec<PathBuf>);
impl Drop for TemporaryFiles {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = std::fs::remove_file(file);
        }
    }
}
pub struct Batch {
    _temporary: TemporaryFiles,
    pub files: Vec<PathBuf>,
    pub release: Option<Release>,
    pub caption: String,
}

impl Batch {pub(super) fn saved(files:Vec<PathBuf>,caption:String)->Self{Self{_temporary:TemporaryFiles(Vec::new()),files,release:None,caption}}}

impl Profile {
    pub fn decode_for(
        mut value: serde_json::Value,
        platform: crate::warmup::Platform,
    ) -> Result<Self, String> {
        if !value.is_object() {
            return Err("Incorrect publication profile".into());
        }
        let kind = value["content_type"]
            .as_u64()
            .or_else(|| value["content_type"].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0);
        let threads = platform == crate::warmup::Platform::Threads;
        value["content_type"] = serde_json::json!(if kind == 1 || (threads && kind == 2) {
            kind
        } else {
            0
        });
        let reel = !threads && value["placement"] == "reel";
        let story = !threads && value["placement"] == "story";
        if threads || story || reel {
            for (key, default) in [
                ("material_path", ""),
                ("materials_tags", ""),
                ("captions", ""),
                ("material_source", "materialLibrary"),
                ("caption_format", "multiline"),
                ("post_ratio", "default"),
            ] {
                if !value[key].is_string() {
                    value[key] = serde_json::json!(default);
                }
            }
            for (key, default, min) in [
                ("upload_wait_time", 10, 0),
                ("upload_wait_time_min", 0, 0),
                ("upload_wait_time_max", 0, 0),
                ("image_count", 1, 1),
                ("sound_wait_time", 10, 0),
                ("sound_wait_time_min", if reel {0}else{10}, 0),
                ("sound_wait_time_max", if reel {0}else{15}, 0),
            ] {
                let parsed = value[key]
                    .as_i64()
                    .or_else(|| value[key].as_str()?.parse().ok())
                    .unwrap_or(default);
                value[key] = serde_json::json!(if reel && matches!(key,"sound_wait_time"|"upload_wait_time"){parsed}else{parsed.max(min)});
            }
            for (key, default) in [
                ("save_draft", false),
                ("mark_material_used", true),
                ("ai_label", false),
                ("enable_setup_cover", false),
            ] {
                let v = &value[key];
                let flag = v
                    .as_bool()
                    .or_else(|| v.as_i64().map(|n| n != 0))
                    .or_else(|| {
                        v.as_str()
                            .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
                    })
                    .unwrap_or(default);
                value[key] = serde_json::json!(flag);
            }
            if let Some(items) = value["material_list"].as_array() {
                value["material_list"] =
                    serde_json::json!(items.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>());
            } else {
                value["material_list"] = serde_json::json!([]);
            }
        } else {
            value["save_draft"] = serde_json::json!(false);
        }
        if let Some(ratio) = value["post_ratio"].as_str() {
            if !matches!(ratio, "default" | "square" | "portrait") {
                value["post_ratio"] = serde_json::json!("default");
            }
        }
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub fn is_reel(&self) -> bool { self.extra.get("placement").and_then(|v|v.as_str())==Some("reel") }
    pub fn is_story(&self) -> bool {
        self.extra.get("placement").and_then(|v| v.as_str()) == Some("story")
    }
    pub fn threads_wait(&self) -> u64 {
        let min = self.upload_wait_time_min;
        let max = self.upload_wait_time_max;
        if min > 0 && max > min {
            crate::warmup::choose(min, max)
        } else if min > 0 || max > 0 {
            min.max(max)
        } else {
            if self.is_reel(){u64::try_from(self.upload_wait_time).unwrap_or(946080000)}else{self.upload_wait_time.max(1) as u64}
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.is_story() || self.is_reel() {
            let field = |name| self.extra.get(name).and_then(|v| v.as_str()).unwrap_or("");
            if field("post_way") == "useSound" && field("sound_name").is_empty() {
                return Err("Specify the name of the sound or reference".into());
            }
            if field("add_sound") == "custom" && field("custom_sound_keyword").is_empty() {
                return Err("Specify the keyword for the sound".into());
            }
        }
        if self.content_type == 2 {
            return if self.captions.trim().is_empty() {
                Err("Text publication requires a signature".into())
            } else {
                Ok(())
            };
        }
        if self.content_type > 2 || (self.content_type == 1 && self.image_count == 0) {
            return Err("Check the type and quantity of materials".into());
        }
        if self.material_source == "localFolder"
            && self.material_list.is_empty()
            && self.material_path.as_os_str().is_empty()
        {
            return Err("Select the materials folder".into());
        }
        Ok(())
    }
    pub fn available(
        &self,
        db: &rusqlite::Connection,
        group: i64,
        username: &str,
    ) -> Result<usize, String> {
        if !self.material_list.is_empty() {
            return Ok(self
                .material_list
                .iter()
                .filter(|f| Path::new(f).is_file())
                .count());
        }
        if self.material_source == "localFolder" {
            return folder::remaining(&self.material_path, username, self.content_type == 1);
        }
        let tags: Vec<_> = self
            .materials_tags
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        db.query_row("SELECT count(*) FROM material m WHERE used=0 AND content_type=?1 AND group_id IN (0,?2) AND (?3='' OR username IS NULL OR username='' OR username=?3) AND (?4='[]' OR EXISTS(SELECT 1 FROM material_tags mt JOIN tags t ON t.id=mt.tag_id WHERE mt.material_id=m.id AND (t.name IN (SELECT value FROM json_each(?4)) OR CAST(t.id AS TEXT) IN (SELECT value FROM json_each(?4)))))",rusqlite::params![self.content_type,group,username.replace('@',""),serde_json::json!(tags).to_string()],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string()).and_then(|n|usize::try_from(n).map_err(|e|e.to_string()))
    }
    pub fn claim(
        &self,
        lib: &mut Library,
        group: i64,
        username: &str,
        job_count: usize,
        platform: crate::warmup::Platform,
    ) -> Result<Batch, String> {
        self.claim_for(lib,group,username,job_count,platform,None)
    }
    pub(super) fn claim_for(&self,lib:&mut Library,group:i64,username:&str,job_count:usize,platform:crate::warmup::Platform,owner:Option<(i64,&str)>)->Result<Batch,String>{
        if self.content_type == 2 {
            let caption = caption::from_profile(&self.captions, &self.caption_format, job_count);
            if caption.trim().is_empty() {
                return Err("Threads text-only posts require a non-empty caption".into());
            }
            return Ok(Batch {
                _temporary: TemporaryFiles(Vec::new()),
                files: Vec::new(),
                release: None,
                caption,
            });
        }
        let mut temporary = TemporaryFiles(Vec::new());
        let (files, title, release) = if !self.material_list.is_empty() {
            let files:Vec<PathBuf>=self.material_list.iter().map(PathBuf::from).collect();
            let title=if self.is_reel(){
                if self.material_source=="localFolder"{caption::reel_folder(&self.material_path,username,&files[0])}
                else if let Some(name)=self.material_list[0].split(',').next(){
                    use rusqlite::OptionalExtension;
                    lib.db.query_row("SELECT title FROM material WHERE name=? ORDER BY id LIMIT 1",[name],|r|r.get::<_,Option<String>>(0)).optional().map_err(|e|e.to_string())?.flatten()
                }else{None}
            }else{None};
            (files,title,None)
        } else if self.material_source == "localFolder" {
            let allocation_error = |error: String| {
                if platform == crate::warmup::Platform::Threads || self.is_story() || self.is_reel() {
                    folder::allocation_error(
                        &self.material_path,
                        username,
                        self.content_type == 1,
                        &error,
                    )
                } else {
                    error
                }
            };
            let root = self
                .material_path
                .canonicalize()
                .map_err(|e| allocation_error(e.to_string()))?;
            let selected = folder::allocate_for(
                &mut lib.db,
                &root,
                username,
                self.content_type == 1,
                self.image_count,
                self.mark_material_used, owner,
            )
            .map_err(allocation_error)?;
            let title = match if self.is_reel(){Ok(caption::reel_folder(&root,username,&selected[0]))}else{caption::from_folder(&root,&selected[0])} {
                Ok(v) => v,
                Err(e) => {
                    if self.mark_material_used && owner.is_none() {
                        folder::release(&mut lib.db, &root, &selected)?;
                    }
                    return Err(e);
                }
            };
            let release = Release::Folder(root, selected.clone());
            let staged: Result<Vec<_>, String> = selected
                .iter()
                .map(|source| {
                    let ext = source.extension().ok_or("The file does not have an extension")?;
                    let dir = lib.files.parent().ok_or("There is no upload directory")?;
                    let mut path = dir.join(uuid::Uuid::new_v4().to_string());
                    path.set_extension(ext);
                    temporary.0.push(path.clone());
                    std::fs::copy(source, &path)
                        .map_err(|e| format!("Failed to copy material file: {e}"))?;
                    Ok(path)
                })
                .collect();
            let staged = match staged {
                Ok(v) => v,
                Err(e) => {
                    if self.mark_material_used && owner.is_none() {
                        release.apply(lib)?;
                    }
                    return Err(e);
                }
            };
            (staged, title, Some(release))
        } else {
            let (files, title, release) = materials::api::claim_post_for(
                lib,
                self.content_type,
                self.image_count,
                group,
                username,
                &self.materials_tags,
                self.mark_material_used, owner,
            )
            .map_err(|error| {
                if platform == crate::warmup::Platform::Threads {
                    "Threads material request failed with code 1".to_owned()
                } else if self.is_story() || self.is_reel() {
                    "get_material failed: server returned code 1".to_owned()
                } else {
                    error
                }
            })?;
            (
                files,
                title,
                (platform == crate::warmup::Platform::Threads
                    || self.is_story() || self.is_reel()
                    || self.mark_material_used)
                    .then_some(Release::Library(release)),
            )
        };
        if files.is_empty() {
            return Err("[no_material] No material to publish".into());
        }
        let caption = title.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| {
            caption::from_profile(&self.captions, &self.caption_format, job_count)
        });
        Ok(Batch {
            _temporary: temporary,
            files,
            caption,
            release,
        })
    }
}

pub(crate) fn shell_arg(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn removable(name: &str) -> bool {
    let Some((prefix, _)) = name.split_once('-') else {
        return false;
    };
    let numbered = (1..=3).contains(&prefix.len())
        && !prefix.starts_with('0')
        && prefix.bytes().all(|c| c.is_ascii_digit());
    if !numbered && prefix != "avatar" && prefix != "comment" {
        return false;
    }
    let Some((_, extension)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "bmp"
            | "svg"
            | "webp"
            | "tiff"
            | "mp4"
            | "mov"
            | "avi"
            | "mkv"
            | "3gp"
            | "flv"
            | "wmv"
            | "m4v"
            | "webm"
    )
}

pub(crate) async fn scan(serial: &str, path: &str,user:Option<&str>) -> Result<(), String> {
    let uri = shell_arg(&format!("file://{path}"));
    crate::adb::run_as_user(
        Some(serial),
        &[
            "shell",
            "am",
            "broadcast",
            "-a",
            "android.intent.action.MEDIA_SCANNER_SCAN_FILE",
            "-d",
            &uri,
        ],user,
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
async fn clean_dcim(serial: &str) -> Result<Vec<String>, String> {
    clean_dcim_at(serial, "/sdcard/DCIM",None).await
}
pub async fn clean_dcim_at(serial: &str, dir: &str,user:Option<&str>) -> Result<Vec<String>, String> {
    // Read direct, nonhidden names with a NUL delimiter so a newline cannot split one entry into two.
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(12),
        tokio::process::Command::new(crate::adb::executable())
            .args([
                "-s",
                serial,
                "exec-out",
                &format!("cd {dir} && for f in *; do printf '%s\\0' \"$f\"; done"),
            ])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "DCIM didn't respond in 12 seconds".to_owned())?
    .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let mut warnings = Vec::new();
    for bytes in output.stdout.split(|&b| b == 0) {
        let Ok(name) = std::str::from_utf8(bytes) else {
            continue;
        };
        if !removable(name) || name.contains('/') {
            continue;
        }
        let path = format!("{dir}/{name}");
        let quoted = shell_arg(&path);
        let result = match crate::adb::run(Some(serial), &["shell", "rm", "-f", &quoted]).await {
            Ok(_) => scan(serial, &path,user).await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            warnings.push(format!("{name}: {error}"));
        }
    }
    Ok(warnings)
}

pub async fn push(serial: &str, files: &[PathBuf], dir: &str,user:Option<&str>) -> Result<Vec<String>, String> {
    let mut uploaded = Vec::new();
    for (index, path) in files.iter().rev().enumerate() {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Incorrect name of the material")?;
        if !Path::new(path).is_file() {
            return Err(format!("No material available: {}", path.display()));
        }
        let remote = format!("{dir}/{}-{}", index + 1, name);
        let output = tokio::process::Command::new(crate::adb::executable())
            .args(["-s", serial, "push"])
            .arg(path)
            .arg(&remote)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "Transfer error {}: {}",
                name,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let quoted = shell_arg(&remote);
        if let Err(error) = crate::adb::run(Some(serial), &["shell", "touch", &quoted]).await {
            eprintln!("Failed to update file time: {error}");
        }
        scan(serial, &remote,user).await?;
        uploaded.push(remote);
    }
    Ok(uploaded)
}

#[cfg(test)]
mod cleanup_tests {
    #[test]
    fn legacy_threads_fields_fall_back_independently() {
        let p=super::Profile::decode_for(serde_json::json!({"content_type":2,"captions":"ok","post_ratio":7,"material_path":null,"material_source":null,"materials_tags":{},"caption_format":null}), crate::warmup::Platform::Threads).unwrap();
        assert_eq!(
            (
                p.captions.as_str(),
                p.post_ratio.as_str(),
                p.caption_format.as_str()
            ),
            ("ok", "default", "multiline")
        );
        assert!(p.material_path.as_os_str().is_empty() && p.materials_tags.is_empty());
        assert_eq!(p.material_source, "materialLibrary");
    }

    use super::*;
    #[test]
    fn threads_allocation_failures_keep_source_specific_retry_behavior() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        let mut lib = Library {
            db: rusqlite::Connection::open_in_memory().unwrap(),
            files: root.clone(),
        };
        let platform = crate::warmup::Platform::Threads;
        let mut profile = Profile {
            material_source: "localFolder".into(),
            material_path: root.join("missing"),
            ..Default::default()
        };
        let error = profile.claim(&mut lib, 0, "", 0, platform).err().unwrap();
        assert_eq!(error,format!("Failed to allocate material files (code 1): [no_material] Material path not found: {:?}",profile.material_path));
        profile.material_path = root.clone();
        for (kind, label) in [(0, "video"), (1, "image")] {
            profile.content_type = kind;
            let error = profile.claim(&mut lib, 0, "", 0, platform).err().unwrap();
            assert_eq!(error,format!("Failed to allocate material files (code 1): [no_material] No available {label} files found in {root:?}: this task did not provide an account name, so only the root media folder was scanned. The folder holds 0 {label} file(s)"));
        }
        profile.material_source = "materialLibrary".into();
        assert_eq!(
            profile.claim(&mut lib, 0, "", 0, platform).err().unwrap(),
            "Threads material request failed with code 1"
        );
        std::fs::remove_dir(root).unwrap();
    }
    #[tokio::test]
    async fn simulated_partial_push_cleanup() {
        // This optional fixture supplies its own adb shim and an isolated DCIM directory.
        let Ok(root) = std::env::var("MATRIH_FEED_FAKE_DCIM") else {
            return;
        };
        let root = PathBuf::from(root);
        assert_eq!(crate::adb::executable(), root.join("bin/adb"));
        let dcim = root.join("DCIM");
        std::fs::write(dcim.join("1-FAMILY.JPG"), "fixture").unwrap();
        std::fs::write(dcim.join("01-trip.jpg"), "keep").unwrap();
        let warnings = clean_dcim("fixture-feed").await.unwrap();
        assert!(warnings.is_empty());
        assert!(!dcim.join("1-FAMILY.JPG").exists());
        let valid = root.join("one's photo.png");
        std::fs::write(&valid, "fixture").unwrap();
        let missing = root.join("missing.mp4");
        assert!(push("fixture-feed", &[missing, valid], "/sdcard/DCIM",None)
            .await
            .is_err());
        assert!(dcim.join("1-one's photo.png").exists());
        assert!(clean_dcim("fixture-feed").await.unwrap().is_empty());
        assert!(!dcim.join("1-one's photo.png").exists());
        assert!(dcim.join("01-trip.jpg").exists());
    }
    #[test]
    fn exact_name_filter() {
        assert!(removable("1-FAMILY.JPG"));
        assert!(removable("comment-cat.webp"));
        assert!(!removable("01-trip.jpg"));
        assert!(!removable("1000-trip.jpg"));
        if let Ok(path) = std::env::var("MATRIH_FEED_DCIM_VECTORS") {
            let cases: std::collections::HashMap<String, bool> =
                serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            for (name, expected) in cases {
                assert_eq!(removable(&name), expected, "{name}");
            }
        }
    }
}
