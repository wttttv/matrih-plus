use super::{issue_confirmation, scoped_selection, use_confirmation, with_device, ScopedTarget};
use crate::{materials::library, warmup::assignment::Created};
use futures_util::StreamExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const TCP: &str = "tcpip 5555";
const HOME: &str = "shell input keyevent 3";
const BACK: &str = "shell input keyevent 4";
const FAST_INPUT: &str = "shell ime set local.matrih.plus/.FastInputIME";
const GALLERY: &str = "shell am start -a android.intent.action.VIEW -t image/*";
const SETTINGS: &str = "shell am start -a android.settings.SETTINGS";
const CLEAR:&str="shell rm -f /storage/emulated/{user}/DCIM/*.mp4 /storage/emulated/{user}/DCIM/*.jpg /storage/emulated/{user}/DCIM/*.jpeg /storage/emulated/{user}/DCIM/*.png\nshell rm -f /storage/emulated/{user}/DCIM/Camera/*.mp4 /storage/emulated/{user}/DCIM/Camera/*.jpg /storage/emulated/{user}/DCIM/Camera/*.jpeg /storage/emulated/{user}/DCIM/Camera/*.png\nshell rm -f /storage/emulated/{user}/*.mp4 /storage/emulated/{user}/*.jpg /storage/emulated/{user}/*.jpeg /storage/emulated/{user}/*.png";

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Command {
    id: i64,
    name: String,
    args: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Args {
    Text(String),
    Words(Vec<String>),
}
impl Args {
    fn text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Words(words) => words
                .iter()
                .map(|word| quote(word))
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

fn seed(db: &Connection, include_input: bool) -> Result<(), String> {
    for (name, args) in [
        ("Home", HOME),
        ("Back", BACK),
        ("Enable TCP", TCP),
        ("Enable Fast Input", FAST_INPUT),
        ("Open Gallery", GALLERY),
        ("Open Settings", SETTINGS),
        ("Clear Gallery", CLEAR),
    ] {
        if include_input || name != "Enable Fast Input" {
            db.execute(
                "INSERT INTO device_quick_commands(name,args) VALUES(?,?)",
                params![name, args],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

fn initialize(db: &mut Connection) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(err)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS device_quick_commands(
        id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE COLLATE NOCASE,args TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS device_quick_presets(id INTEGER PRIMARY KEY CHECK(id=1));").map_err(err)?;
    if tx
        .execute("INSERT OR IGNORE INTO device_quick_presets VALUES(1)", [])
        .map_err(err)?
        == 1
    {
        seed(&tx, true)?;
    }
    tx.commit().map_err(err)
}

fn list(db: &Connection) -> Result<Vec<Command>, String> {
    let mut statement = db
        .prepare("SELECT id,name,args FROM device_quick_commands ORDER BY id")
        .map_err(err)?;
    let rows = statement
        .query_map([], |row| {
            Ok(Command {
                id: row.get(0)?,
                name: row.get(1)?,
                args: row.get(2)?,
            })
        })
        .map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

#[tauri::command]
pub async fn list_device_commands(app: AppHandle) -> Result<Vec<Command>, String> {
    library(app, |lib| {
        initialize(&mut lib.db)?;
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub async fn save_device_command(
    app: AppHandle,
    id: Option<i64>,
    name: String,
    args: Args,
) -> Result<Vec<Command>, String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err("Give me the team name".into());
    }
    let args = args.text();
    parse_lines(&args)?;
    library(app, move |lib| {
        initialize(&mut lib.db)?;
        if let Some(id) = id {
            if lib
                .db
                .execute(
                    "UPDATE device_quick_commands SET name=?,args=? WHERE id=?",
                    params![name, args, id],
                )
                .map_err(err)?
                == 0
            {
                return Err("The team doesn't exist anymore".into());
            }
        } else {
            lib.db
                .execute(
                    "INSERT INTO device_quick_commands(name,args) VALUES(?,?)",
                    params![name, args],
                )
                .map_err(err)?;
        }
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub async fn delete_device_command(app: AppHandle, id: i64) -> Result<Vec<Command>, String> {
    library(app, move |lib| {
        initialize(&mut lib.db)?;
        lib.db
            .execute("DELETE FROM device_quick_commands WHERE id=?", [id])
            .map_err(err)?;
        list(&lib.db)
    })
    .await
}

#[tauri::command]
pub async fn reset_device_commands(app: AppHandle) -> Result<Vec<Command>, String> {
    library(app, |lib| {
        initialize(&mut lib.db)?;
        let tx = lib
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(err)?;
        tx.execute("DELETE FROM device_quick_commands", [])
            .map_err(err)?;
        seed(&tx, false)?;
        tx.commit().map_err(err)?;
        list(&lib.db)
    })
    .await
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\"'\"'"))
}

fn split(line: &str) -> Result<Vec<String>, String> {
    let mut quote = None;
    let mut escaped = false;
    let mut word = String::new();
    let mut started = false;
    let mut out = Vec::new();
    for ch in line.chars() {
        if escaped {
            word.push(ch);
            escaped = false;
        } else if ch == '\\' && quote != Some('\'') {
            escaped = true;
            started = true;
        } else if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else {
                word.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            started = true;
        } else if ch.is_whitespace() {
            if started {
                out.push(std::mem::take(&mut word));
                started = false;
            }
        } else {
            started = true;
            word.push(ch);
        }
    }
    if escaped || quote.is_some() {
        return Err("Unclosed quote or dangling escape".into());
    }
    if started {
        out.push(word);
    }
    Ok(out)
}

fn parse_lines(input: &str) -> Result<Vec<Vec<String>>, String> {
    if input.len() > 32768 || input.contains('\0') {
        return Err("Invalid command arguments".into());
    }
    let mut result = Vec::new();
    for (number, line) in input
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
    {
        let words = split(line).map_err(|error| format!("Line {}: {error}", number + 1))?;
        validate(&words).map_err(|error| format!("Line {}: {error}", number + 1))?;
        result.push(words);
    }
    if result.is_empty() {
        return Err("Enter at least one ADB command".into());
    }
    if result.len() > 64 {
        return Err("Enter no more than 64 ADB commands".into());
    }
    Ok(result)
}

fn validate(words: &[String]) -> Result<(), String> {
    if words
        .iter()
        .any(|value| value == "--user" || value.starts_with("--user="))
    {
        return Err("The Android user is set by the confirmed assignment".into());
    }
    let mut parts: Vec<_> = words.iter().map(String::as_str).collect();
    if let ["shell" | "exec-out", command, ..] = parts.as_mut_slice() {
        *command = basename(command);
    }
    if matches!(
        parts.as_slice(),
        [
            "shell" | "exec-out",
            "am",
            "switch-user" | "start-user" | "stop-user" | "unlock-user" | "set-current-user",
            ..
        ] | [
            "shell" | "exec-out",
            "cmd",
            "activity" | "activity_task",
            "switch-user" | "start-user" | "stop-user" | "unlock-user" | "set-current-user",
            ..
        ] | ["shell" | "exec-out", "cmd", "user", ..]
    ) || matches!(parts.as_slice(),
        ["shell" | "exec-out", "pm", operation, ..]
        | ["shell" | "exec-out", "cmd", "package", operation, ..]
            if matches!(*operation, "create-user" | "remove-user" | "rename-user"
                | "get-user-restriction" | "set-user-restriction" | "set-user-icon" | "mark-guest-for-deletion")
    ) {
        return Err(
            "This command would change the confirmed Android user".into(),
        );
    }
    match parts.as_slice() {
        ["shell" | "exec-out", command, ..] if !command.is_empty() && !command.starts_with('-') => {
            if matches!(
                *command,
                "adb" | "sh" | "bash" | "zsh" | "su" | "run-as" | "toybox" | "busybox" | "env"
            ) {
                return Err("Specify the Android command directly".into());
            }
            if parts.windows(2).any(|pair| {
                pair[0] == "global"
                    && (pair[1] == "http_proxy"
                        || pair[1].starts_with("global_http_proxy_")
                        || pair[1] == "global_proxy_pac_url")
            }) {
                return Err(
                    "Global proxy settings are unavailable through device commands".into(),
                );
            }
            Ok(())
        }
        ["get-state" | "get-serialno" | "get-devpath" | "usb" | "reboot"] => Ok(()),
        ["tcpip", port] if port.parse::<u16>().is_ok_and(|number| number > 0) => Ok(()),
        _ => Err(
            "Enter an ADB command for the selected device, such as shell input keyevent 3".into(),
        ),
    }
}

fn basename(command: &str) -> &str {
    command.rsplit('/').next().unwrap_or(command)
}

fn arguments(words: &[String], user: u32) -> Vec<String> {
    if !matches!(words[0].as_str(), "shell" | "exec-out") {
        return words.to_vec();
    }
    let mut remote: Vec<_> = words[1..]
        .iter()
        .map(|arg| arg.replace("{user}", &user.to_string()))
        .collect();
    let mut parts: Vec<_> = remote.iter().map(String::as_str).collect();
    parts[0] = basename(parts[0]);
    let gallery_clear = matches!(parts.as_slice(), ["rm", "-f", ..])
        && words
            .iter()
            .skip(3)
            .all(|word| word.starts_with("/storage/emulated/{user}/"));
    let index = match parts.as_slice() {
        ["am", "start" | "start-activity" | "force-stop" | "broadcast" | "startservice"
        | "stopservice", ..]
        | ["ime", "set" | "enable" | "disable", ..]
        | ["pm", "clear" | "uninstall" | "path" | "enable" | "disable" | "disable-user"
        | "install-existing", ..] => Some(2),
        ["pm", "list", "packages", ..] => Some(3),
        ["settings", "get" | "put" | "delete" | "list", ..] => Some(1),
        ["cmd", "activity" | "activity_task", "start" | "start-activity" | "force-stop" | "broadcast" | "startservice"
        | "stopservice", ..]
        | ["cmd", "package", "clear" | "uninstall" | "path" | "enable" | "disable" | "disable-user"
        | "install-existing", ..]
        | ["cmd", "input_method", "set" | "enable" | "disable", ..] => Some(3),
        ["cmd", "package", "list", "packages", ..] => Some(4),
        ["cmd", "settings", "get" | "put" | "delete" | "list", ..] => Some(2),
        _ => None,
    };
    if let Some(index) = index {
        remote.splice(index..index, ["--user".into(), user.to_string()]);
    }
    let media_root = format!("/storage/emulated/{user}");
    let args = remote
        .iter()
        .map(|arg| {
            if gallery_clear && arg.starts_with(&media_root) {
                if let Some((folder, extension)) = arg.rsplit_once("*.") {
                    if [
                        format!("{media_root}/"),
                        format!("{media_root}/DCIM/"),
                        format!("{media_root}/DCIM/Camera/"),
                    ]
                    .contains(&folder.to_owned())
                        && ["mp4", "jpg", "jpeg", "png"].contains(&extension)
                    {
                        return format!("{}*.{extension}", quote(folder));
                    }
                }
            }
            quote(arg)
        })
        .collect::<Vec<_>>()
        .join(" ");
    vec![words[0].clone(), args]
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Plan {
    command: Command,
    targets: Vec<ScopedTarget>,
}

#[derive(Serialize)]
pub struct Preview {
    plan: Plan,
    issues: Created,
    token: String,
}

#[derive(Serialize)]
struct LineResult {
    line: usize,
    status: &'static str,
    message: String,
}
#[derive(Serialize)]
struct DeviceResult {
    serial: String,
    lines: Vec<LineResult>,
}
#[derive(Serialize)]
pub struct Outcome {
    results: Vec<DeviceResult>,
    issues: Created,
}

async fn plan(app: &AppHandle, id: i64, serials: &[String]) -> Result<(Plan, Created), String> {
    let command = library(app.clone(), move |lib| {
        initialize(&mut lib.db)?;
        lib.db
            .query_row(
                "SELECT id,name,args FROM device_quick_commands WHERE id=?",
                [id],
                |row| {
                    Ok(Command {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        args: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(err)?
            .ok_or("The command no longer exists".into())
    })
    .await?;
    parse_lines(&command.args)?;
    let (targets, issues) = scoped_selection(app, serials).await?;
    Ok((Plan { command, targets }, issues))
}

#[tauri::command]
pub async fn preview_device_command(
    app: AppHandle,
    id: i64,
    serials: Vec<String>,
) -> Result<Preview, String> {
    let (plan, issues) = plan(&app, id, &serials).await?;
    let token = issue_confirmation(&app, "commands", &plan)?;
    Ok(Preview {
        plan,
        issues,
        token,
    })
}

#[tauri::command]
pub async fn run_device_command(
    app: AppHandle,
    id: i64,
    serials: Vec<String>,
    expected: Plan,
    token: String,
) -> Result<Outcome, String> {
    let (plan, issues) = plan(&app, id, &serials).await?;
    if plan != expected {
        return Err("The command or assignments changed. Refresh the preview.".into());
    }
    use_confirmation(&app, "commands", &token, &plan)?;
    let steps = parse_lines(&plan.command.args)?;
    let tracker = app.state::<crate::Sessions>().tasks.clone();
    tracker
        .spawn(async move {
            let results = futures_util::stream::iter(plan.targets.into_iter().map(|target| {
                let app = app.clone();
                let steps = steps.clone();
                async move {
                    let serial = target.device.serial.clone();
                    let lines = with_device(&app, target.device.clone(), |_| {
                        run_lines(&app, &target, &steps)
                    })
                    .await
                    .unwrap_or_else(|message| {
                        vec![LineResult {
                            line: 0,
                            status: "failed",
                            message,
                        }]
                    });
                    DeviceResult { serial, lines }
                }
            }))
            .buffered(6)
            .collect()
            .await;
            Ok(Outcome { results, issues })
        })
        .await
        .map_err(err)?
}

fn rejected_output(words: &[String], output: &str) -> bool {
    let mut argv: Vec<_> = words.iter().map(String::as_str).collect();
    if let ["shell" | "exec-out", command, ..] = argv.as_mut_slice() {
        *command = basename(command);
    }
    match argv.as_slice() {
        ["shell" | "exec-out", "pm", "clear" | "uninstall" | "install-existing" | "enable" | "disable" | "disable-user", ..]
        | ["shell" | "exec-out", "cmd", "package", "clear" | "uninstall" | "install-existing" | "enable" | "disable" | "disable-user", ..] => {
            output.lines().any(|line| {
                line.trim_start().starts_with("Failure [")
                    || line.trim_start().starts_with("Error:")
            })
        }
        ["shell" | "exec-out", "am", "start" | "start-activity" | "force-stop" | "broadcast", ..]
        | ["shell" | "exec-out", "cmd", "activity" | "activity_task", "start" | "start-activity" | "force-stop" | "broadcast", ..] => {
            output.lines().any(|line| {
                line.trim_start().starts_with("Error:") || line.trim() == "Status: timeout"
            })
        }
        _ => false,
    }
}

async fn run_lines(
    app: &AppHandle,
    target: &ScopedTarget,
    steps: &[Vec<String>],
) -> Result<Vec<LineResult>, String> {
    let mut results = Vec::new();
    for (index, words) in steps.iter().enumerate() {
        if index != 0 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        if let Err(message) = target.verify(app).await {
            results.push(LineResult {
                line: index + 1,
                status: "skipped",
                message,
            });
            break;
        }
        let args = arguments(words, target.android_user);
        let argv: Vec<_> = args.iter().map(String::as_str).collect();
        let (status, message) = match target.device.adb(&argv, Duration::from_secs(30)).await {
            Ok(output) if output.is_empty() => ("ok", "Command completed".into()),
            Ok(output) if rejected_output(words, &output) => {
                ("failed", output.chars().take(4096).collect())
            }
            Ok(output) => ("ok", output.chars().take(4096).collect()),
            Err(error) => ("failed", error.chars().take(4096).collect()),
        };
        results.push(LineResult {
            line: index + 1,
            status,
            message,
        });
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_preserves_arguments_and_freezes_profile() {
        let lines=parse_lines("  shell am start -a example.view --es note \"two words\"\n\n shell getprop ro.serialno").unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].last().unwrap(), "two words");
        assert_eq!(
            arguments(&lines[0], 10)[1],
            "'am' 'start' '--user' '10' '-a' 'example.view' '--es' 'note' 'two words'"
        );
        assert!(parse_lines("shell pm clear --user 0 example.app").is_err());
        assert!(parse_lines("shell am switch-user 0").is_err());
        assert!(parse_lines("shell cmd activity switch-user 0").is_err());
        assert!(parse_lines("shell /system/bin/am switch-user 0").is_err());
        assert!(parse_lines("shell cmd package remove-user 0").is_err());
        assert_eq!(
            arguments(
                &parse_lines("shell cmd package clear example.app").unwrap()[0],
                10
            )[1],
            "'cmd' 'package' 'clear' '--user' '10' 'example.app'"
        );
        assert!(parse_lines("-s other shell echo bad").is_err());
        assert!(parse_lines("kill-server").is_err());
        assert!(parse_lines("shell sh -c 'command'").is_err());
        assert!(!rejected_output(
            &parse_lines("shell echo 'Error budget'").unwrap()[0],
            "Error budget"
        ));
        assert!(rejected_output(
            &parse_lines("shell pm clear example.app").unwrap()[0],
            "Failure [cause]"
        ));
        assert!(parse_lines("shell echo 'unterminated").is_err());
        assert!(arguments(&parse_lines(CLEAR).unwrap()[0], 10)[1]
            .contains("'/storage/emulated/10/DCIM/'*.jpg"));
        assert_eq!(
            parse_lines(&Args::Words(vec!["shell".into(), "echo".into(), "a'b".into()]).text())
                .unwrap()[0][2],
            "a'b"
        );
    }

    #[test]
    fn defaults_are_seeded_once_and_reset_keeps_original_static_set() {
        let mut db = Connection::open_in_memory().unwrap();
        initialize(&mut db).unwrap();
        assert_eq!(list(&db).unwrap().len(), 7);
        db.execute("DELETE FROM device_quick_commands WHERE name='Home'", [])
            .unwrap();
        initialize(&mut db).unwrap();
        assert_eq!(list(&db).unwrap().len(), 6);
        db.execute("DELETE FROM device_quick_commands", []).unwrap();
        seed(&db, false).unwrap();
        assert!(!list(&db)
            .unwrap()
            .iter()
            .any(|command| command.name == "Enable Fast Input"));
    }
}
