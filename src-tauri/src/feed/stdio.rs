use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    time::Duration,
};

fn forward(port: u16, body: &str) -> Result<Option<Value>, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| e.to_string())?;
    write!(stream,"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).map_err(|e|e.to_string())?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|e| e.to_string())?;
    let (headers, data) = response
        .split_once("\r\n\r\n")
        .ok_or("Incorrect MCP response")?;
    let status = headers.split_whitespace().nth(1).unwrap_or("");
    if status == "202" {
        return Ok(None);
    }
    if status != "200" {
        return Err(format!("MCP Matrih+ returns HTTP {status}"));
    }
    serde_json::from_str(data)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub fn run() -> Result<(), String> {
    let root = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("No home catalogue found")?;
    let file = root.join("Library/Application Support/local.matrih.plus/port.txt");
    let port = fs::read_to_string(file)
        .map_err(|e| format!("The Matrih+ application port was not found: {e}"))?
        .trim()
        .parse::<u16>()
        .map_err(|e| e.to_string())?;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        let reply = match forward(port, &line) {
            Ok(reply) => reply,
            Err(message) => request.get("id").map(
                |id| json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}}),
            ),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}")
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stdio_bridge_uses_loopback_and_handles_notifications() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            for reply in [Some(r#"{"id":10,"result":{}}"#), None] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut input = io::BufReader::new(&stream);
                let mut header = String::new();
                input.read_line(&mut header).unwrap();
                assert_eq!(header, "POST /mcp HTTP/1.1\r\n");
                let mut length = 0usize;
                loop {
                    header.clear();
                    input.read_line(&mut header).unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    if let Some(value) = header.strip_prefix("Content-Length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut payload = vec![0; length];
                input.read_exact(&mut payload).unwrap();
                assert!(serde_json::from_slice::<Value>(&payload).unwrap()["method"].is_string());
                let status = if reply.is_some() {
                    "200 OK"
                } else {
                    "202 Accepted"
                };
                let data = reply.unwrap_or("");
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{data}",
                    data.len()
                )
                .unwrap();
            }
        });
        assert_eq!(
            forward(port, r#"{"id":10,"method":"ping"}"#)
                .unwrap()
                .unwrap()["id"],
            10
        );
        assert!(forward(port, r#"{"method":"notifications/initialized"}"#)
            .unwrap()
            .is_none());
        peer.join().unwrap();
    }
}
