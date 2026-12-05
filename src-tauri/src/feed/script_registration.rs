use crate::{materials::library, warmup::hooks};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registration {
    name: String,
    source: String,
    description: Option<String>,
    file_name: Option<String>,
    interpreter: Option<String>,
    platform: Option<String>,
    timeout_secs: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_preserves_the_approved_source_and_rejects_paths_and_unsupported_runtimes() {
        let fixture="print('fixture')\n";
        let request=serde_json::from_value::<Registration>(json!({"name":" Demo ","source":fixture})).unwrap().checked().unwrap();
        assert_eq!(request.name,"Demo");
        assert_eq!(request.source,fixture);
        assert_eq!(request.file_name.as_deref(),Some("Demo.py"));
        assert_eq!(request.platform.as_deref(),Some("generic"));
        assert_eq!(request.timeout_secs,Some(1800));
        for invalid in [json!({"file_name":"../escape.py"}),json!({"file_name":"/tmp/out.py"}),json!({"interpreter":"shell"})] {
            let mut value=json!({"name":"Demo","source":fixture});
            value.as_object_mut().unwrap().extend(invalid.as_object().unwrap().clone());
            assert!(serde_json::from_value::<Registration>(value).unwrap().checked().is_err());
        }
    }
}

impl Registration {
    pub(super) fn checked(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() || self.source.trim().is_empty() || self.source.contains('\0') {
            return Err("name and source are required".into());
        }
        let interpreter = self.interpreter.get_or_insert_with(|| "python".into());
        let extension = match interpreter.as_str() {
            "python" | "python3" => "py",
            "node" | "bun" | "deno" => "js",
            _ => return Err("Unsupported interpreter".into()),
        };
        let platform = self.platform.get_or_insert_with(|| "generic".into());
        if platform != "generic" && !super::api::supported_platforms().contains(&platform.as_str())
        {
            return Err("Unsupported script platform".into());
        }
        let timeout = self.timeout_secs.get_or_insert(1800);
        if *timeout < 1 {
            return Err("timeout_secs must be positive".into());
        }
        let file_name = self.file_name.get_or_insert_with(|| {
            let stem: String = self
                .name
                .chars()
                .take(80)
                .map(|character| {
                    if character.is_ascii_alphanumeric() || character == '-' {
                        character
                    } else {
                        '_'
                    }
                })
                .collect();
            format!("{stem}.{extension}")
        });
        if file_name.is_empty()
            || file_name.len() > 120
            || matches!(file_name.as_str(), "." | "..")
            || !file_name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_. ".contains(&byte))
        {
            return Err("file_name must be a plain file name".into());
        }
        Ok(self)
    }

    pub(super) async fn save(self, app: AppHandle) -> Result<Value, String> {
        let root = app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?
            .join("custom-scripts");
        let file_name = self.file_name.ok_or("file_name is required")?;
        let folder = root.join(uuid::Uuid::new_v4().to_string());
        let path = folder.join(&file_name);
        let interpreter = self.interpreter.ok_or("interpreter is required")?;
        let run = if interpreter == "deno" { " run" } else { "" };
        let command = format!(
            "{interpreter}{run} '{}'",
            path.to_string_lossy().replace('\'', "'\\''")
        );
        let script = hooks::Script {
            name: self.name,
            description: self.description.unwrap_or_default(),
            command,
            platform: self.platform.unwrap_or_else(|| "generic".into()),
            working_dir: folder.to_string_lossy().into(),
            timeout_secs: self.timeout_secs.unwrap_or(1800),
            ..Default::default()
        };
        let id = library(app.clone(), move |lib| {
            std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
            std::fs::create_dir(&folder).map_err(|error| error.to_string())?;
            let result = (|| {
                std::fs::write(&path, self.source).map_err(|error| error.to_string())?;
                hooks::save_script(&mut lib.db, script)
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_dir(&folder);
            }
            result
        })
        .await?;
        let _ = app.emit("custom_scripts_updated", ());
        Ok(json!({"id":id,"file_name":file_name}))
    }
}
