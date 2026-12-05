use crate::adb;
use tokio::time::{sleep, Duration};

#[cfg(test)]
const INSTAGRAM: &str = "com.instagram.android";

pub(crate) struct WarmupExit {
    transport: u64,
    user: u32,
}

impl WarmupExit {
    pub(crate) async fn capture(serial: &str, window_user: Option<u32>) -> Result<Self, String> {
        let devices = adb::run(None, &["devices", "-l"]).await?;
        let transport = adb::parse_transport_list(&devices)
            .into_iter()
            .find(|device| device.serial == serial && device.state == "device")
            .and_then(|device| device.transport_id.parse::<u64>().ok())
            .filter(|id| *id != 0)
            .ok_or("Cannot confirm the connection of the device")?;
        let user = match window_user {
            Some(user) => user,
            None => adb::run_on_transport(
                transport,
                &["shell", "am", "get-current-user"],
                Duration::from_secs(5),
            )
            .await?
            .parse()
            .map_err(|_| "Unable to identify active Android profile")?,
        };
        Ok(Self { transport, user })
    }

    pub(crate) async fn finish(self, package: &str, close_app: bool) -> Result<(), String> {
        if package.is_empty()
            || !package.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
        {
            return Err("The Incorrect Name of the Android Package".into());
        }
        // Check the focused window on the same transport, immediately before sending Home.
        let command = warmup_exit_command(package, self.user, close_app);
        adb::run_on_transport(self.transport, &["shell", &command], Duration::from_secs(5))
            .await
            .map(|_| ())
    }
}

fn warmup_exit_command(package: &str, user: u32, close_app: bool) -> String {
    let stop = if close_app {
        format!(" && am force-stop --user {user} '{package}'")
    } else {
        String::new()
    };
    format!(r#"
set -f
windows=$(dumpsys window) || exit 1
if printf '%s\n' "$windows" | grep -Eq '(isStatusBarKeyguard|mShowingLockscreen)=true([^[:alnum:]_]|$)'; then
    exit 0
fi
set -- $(printf '%s\n' "$windows" | grep -E '^[[:space:]]*mCurrentFocus=')
[ "$#" -eq 3 ] && [ "$2" = 'u{user}' ] || exit 0
case "$1" in mCurrentFocus=Window\{{*) ;; *) exit 0 ;; esac
case "$3" in '{package}/'?*\}}) input keyevent KEYCODE_HOME{stop} ;; esac
"#)
}

fn screen_size(output: &str) -> (i32, i32) {
    let token = output.split_whitespace().next_back().unwrap_or("");
    let Some((width, height)) = token.split_once('x') else {
        return (1080, 1920);
    };
    (
        width.parse().unwrap_or(1080),
        height.parse().unwrap_or(1920),
    )
}

async fn swipe(serial: &str, x: i32, y: i32, to_x: i32, to_y: i32, millis: &str) {
    if let Err(error) = adb::run(
        Some(serial),
        &[
            "shell",
            "input",
            "swipe",
            &x.to_string(),
            &y.to_string(),
            &to_x.to_string(),
            &to_y.to_string(),
            millis,
        ],
    )
    .await
    {
        eprintln!("Swipe Error in the Recent Menu: {error}");
    }
    sleep(Duration::from_millis(400)).await;
}

fn listed(stdout: &str, package: &str) -> bool {
    if package.is_empty() {
        return false;
    }
    let markers = [
        format!("{package}/"),
        format!("A={package}"),
        format!("realActivity={package}"),
        format!("origActivity={package}"),
        format!("affinity={package}"),
    ];
    stdout
        .lines()
        .any(|line| markers.iter().any(|marker| line.contains(marker)))
}

async fn instagram_in_recents(serial: &str, package: &str) -> Result<bool, String> {
    let stdout = adb::run(Some(serial), &["shell", "dumpsys", "activity", "recents"]).await?;
    Ok(listed(&stdout, package))
}

async fn remove_from_recents(serial: &str, package: &str) -> Result<(), String> {
    adb::run(
        Some(serial),
        &["shell", "input", "keyevent", "KEYCODE_APP_SWITCH"],
    )
    .await?;
    sleep(Duration::from_millis(800)).await;
    let verify = instagram_in_recents(serial, package).await.unwrap_or(false);
    let size = adb::run(Some(serial), &["shell", "wm", "size"])
        .await
        .unwrap_or_default();
    let (width, height) = screen_size(&size);
    let adjustment = if height as f32 / width as f32 > 1.90 {
        0.05
    } else {
        0.0
    };
    for (move_left, start, end) in [
        (false, 0.72_f32, 0.08_f32),
        (true, 0.75, 0.05),
        (false, 0.65, 0.05),
        (true, 0.60, 0.05),
    ] {
        if move_left {
            swipe(
                serial,
                (0.67 * width as f32) as i32,
                height / 2,
                0,
                height / 2,
                "300",
            )
            .await;
        }
        swipe(
            serial,
            width / 2,
            ((start + adjustment).min(0.90) * height as f32) as i32,
            width / 2,
            (end * height as f32) as i32,
            "150",
        )
        .await;
        if !verify || matches!(instagram_in_recents(serial, package).await, Ok(false)) {
            break;
        }
    }
    adb::run(
        Some(serial),
        &["shell", "input", "keyevent", "KEYCODE_HOME"],
    )
    .await?;
    Ok(())
}

pub(crate) async fn instagram(serial: &str, package: &str) -> Result<(), String> {
    instagram_for_user(serial,package,None).await
}
pub(crate) async fn instagram_for_user(serial:&str,package:&str,user:Option<&str>)->Result<(),String>{
    if let Err(error) = remove_from_recents(serial, package).await {
        eprintln!("Recent menu: {error}");
    }
    adb::run_as_user(Some(serial), &["shell", "am", "force-stop", package],user).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_uses_last_token_and_independent_defaults() {
        assert_eq!(
            screen_size("Physical size: 1080x2248\nOverride size: 720x1280"),
            (720, 1280)
        );
        assert_eq!(screen_size("720x1280\nNote"), (1080, 1920));
        assert_eq!(screen_size("badx1234"), (1080, 1234));
        assert_eq!(screen_size("720xbad"), (720, 1920));
    }

    #[test]
    fn recent_task_markers_match_the_original() {
        for entry in [
            "com.instagram.android/.Main",
            "A=com.instagram.android.extra",
            "realActivity=com.instagram.android",
            "origActivity=com.instagram.android",
            "affinity=com.instagram.android",
        ] {
            assert!(listed(entry, INSTAGRAM));
        }
        assert!(!listed(
            "prefix com.instagram.android\nA=COM.INSTAGRAM.ANDROID",
            INSTAGRAM
        ));
        assert!(!listed("A=", ""));
    }

    #[cfg(unix)]
    #[test]
    fn warmup_exit_checks_the_focused_package_and_profile() {
        use std::process::Command;

        for package in [INSTAGRAM, "com.instagram.barcelona"] {
            let own_window = format!("  mCurrentFocus=Window{{1 u10 {package}/.Feed}}");
            let another_user = own_window.replace("u10", "u0");
            let other_package = own_window.replace(package, &format!("{package}.other"));
            let keyguard = format!("{own_window}\n  isStatusBarKeyguard=true");
            let ambiguous = format!("{own_window}\n{own_window}");
            let resumed_only = own_window.replace("mCurrentFocus", "mResumedActivity");
            for close in [false, true] {
                let command = format!(
                    "dumpsys() {{ printf '%s\\n' \"$DUMP\"; }}\ninput() {{ printf '%s\\n' \"$*\"; }}\nam() {{ printf '%s\\n' \"$*\"; }}\n{}",
                    warmup_exit_command(package, 10, close)
                );
                let mut expected = "keyevent KEYCODE_HOME\n".to_owned();
                if close {
                    expected.push_str(&format!("force-stop --user 10 {package}\n"));
                }
                for (window, output) in [
                    (&own_window, expected.as_str()),
                    (&another_user, ""),
                    (&other_package, ""),
                    (&keyguard, ""),
                    (&ambiguous, ""),
                    (&resumed_only, ""),
                ] {
                    let result = Command::new("/bin/sh")
                        .args(["-c", &command])
                        .env("DUMP", window)
                        .output()
                        .unwrap();
                    assert!(result.status.success());
                    assert_eq!(String::from_utf8_lossy(&result.stdout), output, "{window}");
                }
            }
        }
    }
}
