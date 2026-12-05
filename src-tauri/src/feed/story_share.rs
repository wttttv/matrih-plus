use crate::adb;
use std::time::Duration;
use tokio::time::sleep;

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
async fn shell(serial: &str, command: &str) -> Result<String, String> {
    adb::run(Some(serial), &["shell", command]).await
}
async fn resolve(
    serial: &str,
    path: &str,
    user: Option<&str>,
) -> Result<(String, &'static str), String> {
    let predicate = format!("_data='{}'", path.replace('\'', "''"));
    for _ in 0..10 {
        let effective = match user {
            Some(id) => Some(id.to_owned()),
            None => crate::task_settings::current_host_user(None).await?,
        };
        let option = effective
            .map(|id| format!(" --user {id}"))
            .unwrap_or_default();
        let query = format!(
        "content query{option} --uri content://media/external/file --projection _id:media_type --where {}",
        quote(&predicate)
    );
        let result = shell(serial, &query).await.unwrap_or_default();
        for line in result.lines() {
            let mut id = None;
            let mut kind = None;
            for field in line.split(|c: char| c.is_whitespace() || c == ',') {
                if let Some(raw) = field.strip_prefix("_id=") {
                    id = raw.parse::<u64>().ok();
                }
                if let Some(raw) = field.strip_prefix("media_type=") {
                    kind = raw.parse::<u32>().ok();
                }
            }
            if let (Some(id), Some(kind)) = (id, kind) {
                match kind {
                    1 => {
                        return Ok((
                            format!("content://media/external/images/media/{id}"),
                            "image/*",
                        ))
                    }
                    3 => {
                        return Ok((
                            format!("content://media/external/video/media/{id}"),
                            "video/mp4",
                        ))
                    }
                    _ => {}
                }
            }
        }
        sleep(Duration::from_millis(500)).await;
    }
    Ok((format!("file://{path}"), "video/mp4"))
}
pub(super) async fn launch(
    serial: &str,
    package: &str,
    files: &[String],
    user: Option<&str>,
    host_user: Option<&str>,
) -> Result<(), String> {
    let storage_user = user.as_deref().unwrap_or("0");
    let paths: Vec<_> = files
        .iter()
        .rev()
        .map(|file| {
            format!(
                "/storage/emulated/{storage_user}/DCIM/{}",
                file.rsplit('/').next().unwrap_or(file)
            )
        })
        .collect();
    let intent = match &paths[..] {
        [] => return Err("There's no material to send".into()),
        [only] => {
            let (uri, kind) = resolve(serial, only, user).await?;
            format!("-a android.intent.action.SEND -t {} --eu android.intent.extra.STREAM {} -p {}",quote(kind),quote(&uri),quote(package))
        }
        _ => format!("-a android.intent.action.SEND_MULTIPLE -t 'image/*' --es android.intent.extra.STREAM {} -p {} --grant-read-uri-permission",quote(&format!("{},{package}",paths.join(","))),quote(package)),
    };
    let scope = crate::task_settings::current_host_user(host_user)
        .await?
        .map(|id| format!(" --user {id}"))
        .unwrap_or_default();
    let command = format!("am start{scope} {intent}");
    let reply = shell(serial, &command).await?;
    if reply.contains("Error:") || reply.contains("Exception") {
        return Err(reply);
    }
    Ok(())
}
