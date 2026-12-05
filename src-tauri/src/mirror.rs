use crate::{adb, control};
use futures_util::{SinkExt, StreamExt};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tauri::{path::BaseDirectory, AppHandle, Manager};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    process::{Child, Command},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        handshake::server::{ErrorResponse, Request, Response},
        Message,
    },
    WebSocketStream,
};
use uuid::Uuid;

fn valid_mode(large: bool, size: u16, fps: u8) -> bool {
    if large {
        [360, 480, 720, 1080].contains(&size) && [15, 24, 30, 60].contains(&fps)
    } else {
        [240, 360, 480, 720].contains(&size) && [5, 10, 15, 20, 30].contains(&fps)
    }
}
type Error = Box<dyn std::error::Error + Send + Sync>;
type Socket = WebSocketStream<TcpStream>;
const SCRCPY_VERSION: &str = "3.1";

#[tauri::command]
pub async fn mirror(
    app: AppHandle,
    serial: String,
    large: bool,
    size: u16,
    fps: u8,
) -> Result<String, String> {
    if !valid_mode(large, size, fps) {
        return Err("Inadmissible screen parameters".into());
    }
    if adb::run(Some(&serial), &["get-state"]).await? != "device" {
        return Err("The phone is disabled or waiting for USB debugging permission".into());
    }
    let jar = app
        .path()
        .resolve(
            format!("resources/scrcpy-server-v{SCRCPY_VERSION}"),
            BaseDirectory::Resource,
        )
        .map_err(|e| e.to_string())?;
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let ticket = Uuid::new_v4().simple().to_string();
    let url = format!("ws://127.0.0.1:{port}/{ticket}");
    let sessions = app.state::<crate::Sessions>();
    let closing = sessions.closing.clone();
    if closing.is_cancelled() {
        return Err("Appendix closes".into());
    }
    sessions.tasks.spawn(async move {
        let incoming = async {
            loop {
                let (tcp, _) = listener.accept().await.ok()?;
                let check = |req: &Request, response: Response| {
                    if req.uri().path().strip_prefix('/') == Some(&ticket) {
                        Ok(response)
                    } else {
                        let mut error = ErrorResponse::new(None);
                        *error.status_mut() = 403u16.try_into().unwrap();
                        Err(error)
                    }
                };
                if let Ok(Ok(ws)) =
                    timeout(Duration::from_secs(2), accept_hdr_async(tcp, check)).await
                {
                    return Some(ws);
                }
            }
        };
        let accepted = tokio::select! {
            _ = closing.cancelled() => return,
            result = timeout(Duration::from_secs(12), incoming) => result,
        };
        if let Ok(Some(mut ws)) = accepted {
            drop(listener);
            if let Err(error) = run_session(&mut ws, &serial, large, size, fps, jar, closing).await
            {
                let _ = ws
                    .send(Message::text(
                        serde_json::json!({"error":error.to_string()}).to_string(),
                    ))
                    .await;
            }
            let _ = ws.close(None).await;
        }
    });
    Ok(url)
}

async fn run_session(
    ws: &mut Socket,
    serial: &str,
    large: bool,
    size: u16,
    fps: u8,
    jar: PathBuf,
    closing: tokio_util::sync::CancellationToken,
) -> Result<(), Error> {
    let id = Uuid::new_v4();
    let scid = format!("{:08x}", id.as_u128() as u32 & 0x7fffffff);
    let remote = format!("/data/local/tmp/matrih-{scid}.jar");
    let dest = format!("localabstract:scrcpy_{scid}");
    let mut forward = None;
    let mut server = None;
    let result = async {
        adb::run(
            Some(serial),
            &[
                "push",
                jar.to_str().ok_or("The Wrong Way of Scrcpy")?,
                &remote,
            ],
        )
        .await?;
        let port = adb::run(Some(serial), &["forward", "tcp:0", &dest])
            .await?
            .parse::<u16>()?;
        forward = Some(port);
        let mut cmd = Command::new(adb::executable());
        cmd.args([
            "-s",
            serial,
            "shell",
            &format!("CLASSPATH={remote}"),
            "app_process",
            "/",
            "com.genymobile.scrcpy.Server",
            SCRCPY_VERSION,
            &format!("scid={scid}"),
            "audio=false",
            "video_codec=h264",
            "tunnel_forward=true",
            "cleanup=true",
            "clipboard_autosync=false",
            "power_on=true",
            "stay_awake=true",
            "control=true",
            &format!("max_size={size}"),
            &format!("max_fps={fps}"),
            &format!(
                "video_bit_rate={}",
                match size {
                    1080 => 6000000,
                    720 => 4000000,
                    480 => 1800000,
                    _ => 1000000,
                }
            ),
        ]);
        server = Some(
            cmd.kill_on_drop(true)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut video = timeout(
            Duration::from_secs(10),
            connect_video(port, server.as_mut().unwrap()),
        )
        .await??;
        let mut ctl = TcpStream::connect(("127.0.0.1", port)).await?;
        let mut header = [0u8; 76]; // 64-byte device name, codec ID, initial width and height
        timeout(Duration::from_secs(10), video.read_exact(&mut header)).await??;
        if &header[64..68] != b"h264" {
            return Err("Unknown screen codec".into());
        }
        ws.send(Message::text(
            serde_json::json!({"codec":"h264"}).to_string(),
        ))
        .await?;
        adb::run(
            Some(serial),
            &["forward", "--remove", &format!("tcp:{port}")],
        )
        .await?;
        forward = None;
        tokio::select! {
            _ = closing.cancelled() => Ok(()),
            result = relay(ws, video, &mut ctl,large) => result,
        }
    }
    .await;
    if let Some(mut child) = server {
        let _ = child.kill().await;
    }
    if let Some(port) = forward {
        let _ = adb::run(
            Some(serial),
            &["forward", "--remove", &format!("tcp:{port}")],
        )
        .await;
    }
    let _ = adb::run(Some(serial), &["shell", "rm", "-f", &remote]).await;
    result
}

async fn connect_video(port: u16, child: &mut Child) -> Result<TcpStream, Error> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Err(format!("The screen server is terminated ({status})").into());
        }
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)).await {
            if stream.read_u8().await.ok() == Some(0) {
                return Ok(stream);
            }
        }
        sleep(Duration::from_millis(60)).await;
    }
}

async fn relay(
    ws: &mut Socket,
    mut video: TcpStream,
    ctl: &mut TcpStream,
    large: bool,
) -> Result<(), Error> {
    let (output, mut input) = ws.split();
    let output = tokio::sync::Mutex::new(output);
    let (mut control_in, mut control_out) = ctl.split();
    let clipboard = async {
        loop {
            match control_in.read_u8().await? {
                0 => {
                    let len = control_in.read_u32().await? as usize;
                    if len > 256 * 1024 {
                        return Err("Too big an Android buffer".into());
                    }
                    let mut bytes = vec![0; len];
                    control_in.read_exact(&mut bytes).await?;
                    let text = String::from_utf8(bytes)?;
                    output
                        .lock()
                        .await
                        .send(Message::text(
                            serde_json::json!({"clipboard":text}).to_string(),
                        ))
                        .await?;
                }
                1 => {
                    control_in.read_u64().await?;
                }
                _ => return Err("Inadmissible management message".into()),
            }
        }
    };
    let frames = async {
        loop {
            let mut header = [0u8; 12];
            video.read_exact(&mut header).await?;
            let len = u32::from_be_bytes(header[8..12].try_into()?) as usize;
            if len == 0 || len > 16 * 1024 * 1024 {
                return Err("Incorrect video frame size".into());
            }
            let mut packet = Vec::from(header);
            packet.resize(12 + len, 0);
            video.read_exact(&mut packet[12..]).await?;
            output.lock().await.send(Message::binary(packet)).await?;
        }
    };
    let controls = async {
        while let Some(message) = input.next().await {
            match message? {
                Message::Close(_) => break,
                Message::Text(json) if large => {
                    let payload: serde_json::Value = serde_json::from_str(&json)?;
                    if payload["type"] == "copy" {
                        control_out.write_all(&[8, 0]).await?;
                    } else {
                        control_out
                            .write_all(&control::encode(serde_json::from_value(payload)?)?)
                            .await?;
                    }
                }
                _ => {}
            }
        }
        Ok::<(), Error>(())
    };
    tokio::select! { result = frames => result, result = controls => result, result=clipboard => result }
}
