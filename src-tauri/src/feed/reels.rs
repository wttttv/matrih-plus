use super::{log, media::Profile, step, story_ocr};
use serde_json::{json, Value};
use std::{fs, path::Path};
use tauri::AppHandle;

fn next_line(dir: &Path, name: &str) -> Option<String> {
    let contents = fs::read_to_string(dir.join(format!("{name}.txt"))).ok()?;
    let lines: Vec<_> = contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let state = dir.join(".sound_index");
    let file = state.join(format!("{name}.idx"));
    let index = fs::read_to_string(&file)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let _ = fs::create_dir_all(state)
        .and_then(|_| fs::write(file, index.saturating_add(1).to_string()));
    Some(lines[index % lines.len()].to_owned())
}

pub(super) fn folder_sound(profile: &Profile, username: Option<&str>) -> Option<String> {
    if profile.material_source != "localFolder" {
        return None;
    }
    static INDEX: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INDEX.lock().ok()?;
    let root = &profile.material_path;
    let mut dirs = Vec::new();
    if let Some(user) = username
        .filter(|s| !s.is_empty() && Path::new(s).file_name().and_then(|v| v.to_str()) == Some(*s))
    {
        let bare = user.trim_start_matches('@');
        for name in [user.to_owned(), bare.to_owned(), format!("@{bare}")] {
            dirs.push(root.join(name));
        }
    }
    dirs.push(root.to_owned());
    ["sound_urls", "sound_names"]
        .iter()
        .find_map(|name| dirs.iter().find_map(|dir| next_line(dir, name)))
}
pub(super) fn schedule_time(profile:&Profile)->Option<&str>{
    if !enabled(profile.extra.get("enable_schedule_reels")) {return None;}
    profile.extra.get("schedule_reels_time")?.as_str().filter(|time|!time.is_empty())
}

fn enabled(v: Option<&Value>) -> bool {
    v.is_some_and(|v| {
        v.as_bool().unwrap_or_else(|| {
            v.as_i64().is_some_and(|n| n != 0)
                || v.as_str()
                    .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
        })
    })
}
fn add_sound(v: Option<&Value>) -> i64 {
    match v.and_then(Value::as_str) {
        Some(s) => match s.trim() {
            "enable" | "custom" => 1,
            "disable" => 0,
            "default" => -1,
            _ => s.parse().unwrap_or(1),
        },
        None => v.and_then(Value::as_i64).unwrap_or(0),
    }
}
pub(super) fn sound_wait(p:&Profile)->u64{
    let min = p.sound_wait_time_min;
    let max = p.sound_wait_time_max;
    if min > 0 && max > min {
        crate::warmup::choose(min, max)
    } else if min > 0 {
        min
    } else if max > 0 {
        max
    } else {
        u64::try_from(p.sound_wait_time).unwrap_or(946080000)
    }
}
pub(super) async fn publish(
    app: &AppHandle,
    id: i64,
    serial: &str,
    port: u16,
    package: &str,
    p: &Profile,
    caption: &str,
    wait:u64,
) -> Result<(), String> {
    let trial = enabled(p.extra.get("trial_reel"));
    let date = p
        .extra
        .get("schedule_reels_time")
        .and_then(Value::as_str)
        .unwrap_or("");
    let delayed = schedule_time(p).is_some();
    let sound = add_sound(p.extra.get("add_sound")) > 0;
    step(port, package, "reel_setup", json!({})).await?;
    if sound {
        log(
            app,
            id,
            "Instagram skips automatic audio addition".into(),
        )
        .await?;
    } else {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
    }
    step(
        port,
        package,
        "reel_compose",
        json!({"caption":caption,"ai_label":p.ai_label,"cover":p.enable_setup_cover}),
    )
    .await?;
    if delayed {
        let next = step(
            port,
            package,
            "reel_schedule",
            json!({"serial":serial,"date":date,"trial":trial}),
        )
        .await?;
        if let Some(label) = next.as_str().and_then(|s| s.strip_prefix("ocr:")) {
            if crate::task_settings::load_launch_options(app.clone())?.get("ocr_fallback_enabled")
                != Some(&Value::Bool(true))
            {
                return Err("Failed to click More options".into());
            }
            let (x, y) = story_ocr::find(serial, label.into())
                .await
                .ok_or("Failed to click More options")?;
            step(
                port,
                package,
                "reel_schedule_controls",
                json!({"serial":serial,"date":date,"trial":trial,"x":x,"y":y}),
            )
            .await?;
        }
    } else {
        step(port, package, "reel_share", json!({"trial":trial})).await?;
    }
    Ok(())
}
