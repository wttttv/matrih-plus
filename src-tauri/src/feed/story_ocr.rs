use crate::adb;
use serde::Deserialize;
use std::{ffi::CStr, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

extern "C" {
    fn matrih_story_lines(bytes: *const u8, length: usize) -> *mut libc::c_char;
}
#[derive(Deserialize)]
struct Line {
    text: String,
    confidence: f32,
    x: i32,
    y: i32,
}
fn normalize(text: &str) -> String {
    text.chars()
        .filter_map(|ch| match ch {
            c if c.is_whitespace() => None,
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' => None,
            '‘' | '’' => Some("\'".to_owned()),
            '“' | '”' => Some("\"".to_owned()),
            '‐' | '‑' | '–' | '—' => Some("-".to_owned()),
            '…' => Some("...".to_owned()),
            c => Some(c.to_string()),
        })
        .collect()
}
fn locate(png: &[u8], label: &str) -> Option<(i32, i32)> {
    let ptr = unsafe { matrih_story_lines(png.as_ptr(), png.len()) };
    if ptr.is_null() {
        return None;
    }
    let lines = unsafe {
        let lines = serde_json::from_slice::<Vec<Line>>(CStr::from_ptr(ptr).to_bytes());
        libc::free(ptr.cast());
        lines.ok()?
    };
    let label = normalize(label);
    for fold in [false, true] {
        let mut matches = lines.iter().filter(|line| {
            let text = normalize(&line.text);
            line.confidence >= 0.6
                && if fold {
                    text.to_lowercase() == label.to_lowercase()
                } else {
                    text == label
                }
        });
        if let Some(line) = matches.next() {
            return matches.next().is_none().then_some((line.x, line.y));
        }
    }
    None
}
pub(super) async fn find(serial: &str, label: String) -> Option<(i32, i32)> {
    timeout(Duration::from_secs(15), read_screen(serial, label))
        .await
        .ok()
        .flatten()
}
async fn read_screen(serial: &str, label: String) -> Option<(i32, i32)> {
    let output = timeout(
        Duration::from_secs(15),
        Command::new(adb::executable())
            .args(["-s", serial, "exec-out", "screencap", "-p"])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    tokio::task::spawn_blocking(move || locate(&output.stdout, &label))
        .await
        .ok()?
}
