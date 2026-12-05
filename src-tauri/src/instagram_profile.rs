use crate::{adb, materials::library, threads_profile as shared, warmup};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::AppHandle;
use tokio_util::sync::CancellationToken;

pub(crate) struct Context<'a> {
    pub app: &'a AppHandle,
    pub serial: &'a str,
    pub package: &'a str,
    pub port: u16,
    pub work_user: Option<&'a str>,
    pub host_user: Option<&'a str>,
    pub settings: &'a Value,
    pub stop: &'a CancellationToken,
}

impl Context<'_> {
    async fn step(&self, name: &str) -> Result<Value, String> {
        self.request(name, Value::Null).await
    }

    async fn request(&self, name: &str, value: Value) -> Result<Value, String> {
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err("cancel".into()),
            reply = warmup::rpc_with_timeout(self.port, json!({
                "action":"instagram_profile_edit","package":self.package,"step":name,"value":value
            }), 110) => reply,
        }
    }

    async fn type_text(&self, action: &str, value: &str) -> Result<(), String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let data = STANDARD.encode(value.as_bytes());
        let mut args = vec![
            "shell",
            "am",
            "broadcast",
            "-a",
            action,
            "-p",
            "local.matrih.plus",
        ];
        if action != "ADB_CLEAR_TEXT" {
            args.extend(["--es", "text", if data.is_empty() { "''" } else { &data }]);
        }
        adb::run_as_user_timeout(
            Some(self.serial),
            &args,
            self.host_user,
            Duration::from_secs(30),
        )
        .await
        .map(|_| ())
        .map_err(|error| {
            if error.is_empty() {
                "adb exec failed".into()
            } else {
                error
            }
        })
    }

    async fn read_username(&self, step: &str) -> String {
        self.step(step)
            .await
            .ok()
            .and_then(|reply| reply.as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    async fn change_username(&self, value: &str, report: &impl Fn(&str)) -> Result<(), String> {
        let mut old = self.read_username("read_username").await;
        if old.is_empty() {
            old = self.read_username("read_username_fallback").await;
        }
        if old.is_empty() {
            report("[profile] Failed to read old username; skip updating the local account");
        }
        shared::prepare_ime(self.serial, self.host_user).await?;
        self.step("open_username").await?;
        self.type_text("ADB_SET_TEXT", value).await?;
        tokio::time::sleep(Duration::from_secs(10)).await;
        let mut candidate = value.to_owned();
        let mut done = self.step("save_username").await? == true;
        for _ in 0..5 {
            if done {
                break;
            }
            let digit = (rand::random::<u8>() % 10).to_string();
            candidate = format!("{value}{digit}");
            self.type_text("ADB_INPUT_TEXT", &digit).await?;
            tokio::time::sleep(Duration::from_secs(5)).await;
            done = self.step("save_username").await? == true;
        }
        report("[profile] ✅ Username setup completed");
        self.rename_local(old, candidate).await
    }

    async fn change_avatar(
        &self,
        path: &std::path::Path,
        report: &impl Fn(&str),
    ) -> Result<(), String> {
        shared::upload_avatar(self.serial, path, self.work_user, self.host_user, report).await?;
        self.step("open_avatar").await?;
        tokio::time::sleep(Duration::from_secs(5)).await;
        self.step("save_avatar").await?;
        Ok(())
    }

    async fn change_name(&self, value: &str) -> Result<(), String> {
        shared::prepare_ime(self.serial, self.host_user).await?;
        self.step("open_name").await?;
        self.type_text("ADB_SET_TEXT", value).await?;
        tokio::time::sleep(Duration::from_secs(3)).await;
        self.step("save_name").await?;
        self.step("confirm_name").await?;
        tokio::time::sleep(Duration::from_secs(10)).await;
        Ok(())
    }

    async fn change_bio(&self, value: &str) -> Result<(), String> {
        shared::prepare_ime(self.serial, self.host_user).await?;
        self.step("open_bio").await?;
        self.type_text("ADB_CLEAR_TEXT", "").await?;
        let bio = value.replace("\\n", "\n");
        for token in bio.split(' ').filter(|token| !token.is_empty()) {
            if token.contains('@') {
                self.type_text("ADB_INPUT_TEXT", "@").await?;
                if let Some(mention) = token.strip_prefix('@') {
                    if !mention.is_empty() {
                        self.type_text("ADB_INPUT_TEXT", mention).await?;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    self.step("select_bio_mention").await?;
                }
            } else {
                for (index, line) in token.split('\n').enumerate() {
                    if index > 0 {
                        self.type_text("ADB_INPUT_TEXT", "\n").await?;
                    }
                    if !line.is_empty() {
                        self.type_text("ADB_INPUT_TEXT", line).await?;
                    }
                }
            }
            if !token.ends_with('\n') {
                self.type_text("ADB_INPUT_TEXT", " ").await?;
            }
        }
        self.step("save_bio").await?;
        Ok(())
    }

    async fn change_link(&self, value: &str) -> Result<(), String> {
        shared::prepare_ime(self.serial, self.host_user).await?;
        self.step("open_link").await?;
        self.type_text("ADB_CLEAR_TEXT", "").await?;
        self.type_text("ADB_INPUT_TEXT", value).await?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.step("save_link").await?;
        Ok(())
    }

    async fn change_privacy(&self, private: bool, report: &impl Fn(&str)) -> Result<(), String> {
        self.step("open_settings").await?;
        let mut opened = self.step("find_privacy").await? == true;
        for _ in 0..6 {
            if opened {
                break;
            }
            warmup::swipe_profile_settings(self.serial, self.port).await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
            opened = self.step("find_privacy").await? == true;
        }
        if !opened {
            return Err("Account privacy was not found in Settings and activity".into());
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let mut initial = None;
        for attempt in 0..10 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let value = self.step("read_privacy").await?;
            if let Some(checked) = value.as_bool() {
                initial = Some(checked);
                break;
            }
        }
        let initial =
            initial.ok_or("The Private account switch was not found on the privacy page")?;
        if initial != private {
            self.request("toggle_privacy", json!(initial)).await?;
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.request("confirm_privacy", json!(private)).await?;
            let mut applied = false;
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if self.step("read_privacy").await?.as_bool() == Some(private) {
                    applied = true;
                    break;
                }
            }
            if !applied {
                return Err(if private {
                    "The app did not make the account private. Instagram professional and TikTok business accounts must switch to a personal account first"
                } else {
                    "The app did not make the account public"
                }.into());
            }
        }
        let state = if private { "private" } else { "public" };
        if initial == private {
            report(&format!(
                "👤 [profile] ✅ Account is already {state}, nothing to change"
            ));
        } else {
            report(&format!("👤 [profile] ✅ Account privacy is now {state}"));
        }
        for _ in 0..2 {
            self.back().await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Ok(())
    }

    async fn back(&self) -> Result<(), String> {
        adb::run(Some(self.serial), &["shell", "input", "keyevent", "4"])
            .await
            .map(|_| ())
    }

    async fn rename_local(&self, old: String, new: String) -> Result<(), String> {
        if !old.is_empty() && old != new {
            library(self.app.clone(), move |lib| {
                replace_username(&lib.db, &old, &new.to_lowercase())
                    .map_err(|error| error.to_string())
            })
            .await?;
        }
        Ok(())
    }
}

fn replace_username(db: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    let mut lookup = db.prepare("SELECT id FROM account WHERE username=?")?;
    let mut ids = lookup
        .query_map([old], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(lookup);
    if ids.is_empty() {
        let normalized = old.replace('@', "").to_ascii_lowercase();
        let normalized = normalized.trim_matches([' ', '\t', '\n', '\r']);
        let fallback = db.query_row(
            "SELECT id FROM account WHERE trim(replace(lower(username),'@',''),' '||char(9)||char(10)||char(13))=?
             ORDER BY username=? DESC,id DESC LIMIT 1",
            params![normalized,old], |row| row.get::<_,i64>(0),
        ).optional()?;
        ids.extend(fallback);
    }
    for id in ids {
        db.execute(
            "UPDATE account SET username=?1 WHERE id=?2",
            params![new, id],
        )?;
    }
    Ok(())
}

fn choose(settings: &Value, singular: &str, plural: &str) -> String {
    let one = shared::get_string(&settings[singular]);
    if !one.is_empty() {
        return one.to_owned();
    }
    let items = shared::get_string(&settings[plural])
        .lines()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>();
    if items.is_empty() {
        return String::new();
    }
    let index = match settings["profile_order"].as_str().unwrap_or("random") {
        "sequential" => (settings["job_count"].as_u64().unwrap_or(0) % items.len() as u64) as usize,
        "random" => rand::random_range(0..items.len()),
        _ => 0,
    };
    items[index].to_owned()
}

fn field_result(report: &impl Fn(&str), field: &str, result: Result<(), String>) {
    match result {
        Ok(()) => report(&format!("[profile] setup profile {field} success")),
        Err(err) => report(&format!("[profile] setup profile {field} failed: {err}")),
    }
}

pub(crate) async fn run(context: Context<'_>, report: &impl Fn(&str)) -> Result<(), String> {
    let settings = context.settings;
    let name = choose(settings, "nickname", "nicknames");
    let username = choose(settings, "username_to", "usernames");
    let bio = choose(settings, "bio", "bios");
    let link = choose(settings, "link_url", "link_urls");

    let avatar = match shared::avatar_file(settings) {
        Ok(path) => path,
        Err(error) => {
            report(&format!("[profile] avatar skipped: {error}"));
            None
        }
    };
    let desired_privacy = match settings["account_privacy"].as_str() {
        Some("private") => Some(true),
        Some("public") => Some(false),
        _ => None,
    };
    let privacy_only = desired_privacy.is_some()
        && avatar.is_none()
        && [
            name.as_str(),
            username.as_str(),
            bio.as_str(),
            link.as_str(),
        ]
        .iter()
        .all(|value| value.is_empty());
    if !privacy_only {
        context.step("open").await?;
        report("[profile] Entered Edit profile screen");
        if let Some(path) = avatar {
            field_result(report, "avatar", context.change_avatar(&path, report).await);
        }
        if !name.is_empty() {
            field_result(report, "name", context.change_name(&name).await);
            context.step("return_name").await?;
        }
        if !username.is_empty() {
            field_result(
                report,
                "username",
                context.change_username(&username, report).await,
            );
            context.step("return_username").await?;
        }
        if !bio.is_empty() {
            field_result(report, "bio", context.change_bio(&bio).await);
            if context.step("return_bio").await? == true {
                tokio::time::sleep(Duration::from_secs(2)).await;
                context.step("confirm_discard").await?;
            }
        }
        if !link.is_empty() {
            let result = context.change_link(&link).await;
            let saved = result.is_ok();
            field_result(report, "link URL", result);
            if saved {
                context.step("return_link").await?;
            } else {
                context.back().await?;
            }
        }
        context.back().await?;
        report("👤 [profile] ✅ Profile setup completed successfully");
    }
    if let Some(private) = desired_privacy {
        context.change_privacy(private, report).await?;
    }
    report("[profile] Waiting 15 seconds to ensure profile changes persist");
    tokio::time::sleep(Duration::from_secs(15)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_updates_all_exact_matches_then_only_one_normalized_fallback() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE account(id INTEGER PRIMARY KEY,username TEXT,platform TEXT);
            INSERT INTO account VALUES (1,'old','instagram'), (2,'old','threads'),
              (3,' @Old ','instagram'),(4,' @Old ','threads'),(5,'unrelated','instagram');",
        )
        .unwrap();
        replace_username(&db, "old", "new3").unwrap();
        replace_username(&db, "OLD", "fallback").unwrap();
        let mut select = db
            .prepare("SELECT username FROM account ORDER BY id")
            .unwrap();
        let usernames = select
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        assert_eq!(
            usernames,
            ["new3", "new3", " @Old ", "fallback", "unrelated"]
        );
    }
    #[test]
    fn instagram_preserves_blank_scalars_and_requires_numeric_index() {
        let mut settings = json!({"username_to":"  ","usernames":" one\n\n two  ","profile_order":"sequential","job_count":1});
        assert_eq!(choose(&settings, "username_to", "usernames"), "  ");
        settings["username_to"] = json!(false);
        assert_eq!(choose(&settings, "username_to", "usernames"), "two");
        settings["job_count"] = json!("1");
        assert_eq!(choose(&settings, "username_to", "usernames"), "one");
        settings["profile_order"] = json!("unknown");
        settings["job_count"] = json!(1);
        assert_eq!(choose(&settings, "username_to", "usernames"), "one");
    }
}
