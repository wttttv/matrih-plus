use serde::Deserialize;
use serde_json::{json, Value};
use std::process::Stdio;
use tokio::{io::AsyncWriteExt, process::Command};

#[derive(Default, serde::Serialize)]
pub struct Config {
    url: String,
    api_key: String,
    model: String,
    system_prompt: String,
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(decoder)?;
        let string = |names: &[&str]| {
            names
                .iter()
                .find_map(|k| raw[*k].as_str())
                .unwrap_or("")
                .to_owned()
        };
        Ok(Self {
            url: if raw["base_url"].is_string() || raw["url"].is_string() {
                string(&["base_url", "url"])
            } else {
                "https://api.openai.com/v1/chat/completions".into()
            },
            api_key: string(&["api_key"]),
            model: raw["model"].as_str().unwrap_or("gpt-4o-mini").into(),
            system_prompt: string(&["prompt", "system_prompt"]),
        })
    }
}

pub(crate) fn quoted(value: &str) -> String {
    // curl's config format accepts quoted strings with these escapes.
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub async fn generate(config: &Config, caption: &str) -> Result<String, String> {
    if config.api_key.is_empty() {
        return Err("Specify the API key".into());
    }
    if config.api_key.chars().any(char::is_control) || config.url.chars().any(char::is_control) {
        return Err("Inadmissible character in API settings".into());
    }
    let body = json!({"model":config.model,"messages":[
        {"role":"system","content":config.system_prompt},
        {"role":"user","content":caption}
    ]});
    let response = request_json(
        &config.url,
        &[format!("Authorization: Bearer {}", config.api_key)],
        &body,
        60,
    )
    .await?;
    response["choices"][0]["message"]["content"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "The generation service did not return a comment".into())
}

pub(super) async fn request_json(
    url: &str,
    headers: &[String],
    body: &Value,
    timeout_secs: u32,
) -> Result<Value, String> {
    if url.chars().any(char::is_control) || headers.iter().any(|v| v.chars().any(char::is_control))
    {
        return Err("Inadmissible character in API settings".into());
    }
    let mut input = format!("url = \"{}\"\n", quoted(url));
    for header in headers {
        input.push_str(&format!("header = \"{}\"\n", quoted(header)));
    }
    input.push_str(&format!(
        "header = \"Content-Type: application/json\"\ndata-binary = \"{}\"\n",
        quoted(&body.to_string())
    ));
    let mut transport = Command::new("/usr/bin/curl");
    transport.arg("-q");
    if timeout_secs != 60 {
        transport.args(["--write-out", "\n%{http_code}"]);
    }
    let mut child = transport
        .args([
            "--proto",
            "=http,https",
            "--silent",
            "--max-time",
            &timeout_secs.to_string(),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("There's no request channel")?;
    stdin
        .write_all(input.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    drop(stdin);
    let out = child.wait_with_output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("The generation service is not available".into());
    }
    let payload = if timeout_secs != 60 {
        let index = out
            .stdout
            .iter()
            .rposition(|b| *b == b'\n')
            .ok_or("There is no HTTP status in the response")?;
        let status = std::str::from_utf8(&out.stdout[index + 1..])
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or("Unknown status of HTTP")?;
        if !(200..300).contains(&status) {
            let fixed = match status {
                401 | 403 => {
                    Some("Model API authentication failed. Check the API key and account access.")
                }
                404 => {
                    Some("Model or API endpoint not found. Check the model name and endpoint URL.")
                }
                429 => Some("The model provider rate limit was reached. Try again later."),
                _ => None,
            };
            if let Some(message) = fixed {
                return Err(message.to_owned());
            }
            let bytes = &out.stdout[..index];
            let decoded = serde_json::from_slice::<Value>(bytes).ok();
            let plain = String::from_utf8_lossy(bytes);
            let reason = decoded
                .as_ref()
                .and_then(|v| v["error"]["message"].as_str())
                .unwrap_or(&plain);
            let reason: String = reason.chars().take(300).collect();
            let name = axum::http::StatusCode::from_u16(status)
                .ok()
                .and_then(|v| v.canonical_reason())
                .unwrap_or("<unknown status code>");
            return Err(format!("Model API HTTP {status} {name}: {reason}"));
        }
        &out.stdout[..index]
    } else {
        out.stdout.as_slice()
    };
    let response: Value =
        serde_json::from_slice(payload).map_err(|_| "Incorrect response of the generation service")?;
    if let Some(error) = response.get("error") {
        let detail = if timeout_secs != 60 {
            error["message"].as_str().or_else(|| error.as_str())
        } else {
            error.as_str()
        };
        return Err(detail.unwrap_or("Unknown error").to_owned());
    }
    Ok(response)
}

#[tauri::command]
pub async fn warmup_completion_test(config: Config) -> Result<String, String> {
    generate(&config, "This is a test post caption for TikTok.").await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::Json, http::HeaderMap, routing::post, Router};

    #[tokio::test]
    async fn test_button_uses_configured_endpoint_and_literal_caption() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = Router::new().route("/completion", post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert_eq!(headers["authorization"], "Bearer fixture");
            assert_eq!(body, json!({"model":"test-model","messages":[{"role":"system","content":"First.\nSecond"},{"role":"user","content":"This is a test post caption for TikTok."}]}));
            Json(json!({"choices":[{"message":{"content":"Test response"}}]}))
        }));
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let config = Config {
            url: format!("http://{address}/completion"),
            api_key: "fixture".into(),
            model: "test-model".into(),
            system_prompt: "First.\nSecond".into(),
        };
        assert_eq!(
            warmup_completion_test(config).await.unwrap(),
            "Test response"
        );
        task.abort();
    }
}
