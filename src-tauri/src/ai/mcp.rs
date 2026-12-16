//! Local MCP server (Streamable HTTP, JSON responses only) that hands the race tools to the
//! Claude CLI. Bound to 127.0.0.1 on a free port; every request must carry a random bearer
//! token that only the CLI started by this app knows.

use std::sync::{Arc, OnceLock};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::core::Core;

const MAX_REQUEST: usize = 256 * 1024;
const PROTOCOL: &str = "2025-06-18";

/// Address and token of the running server.
#[derive(Debug, Clone)]
pub struct McpEndpoint {
    pub url: String,
    pub token: String,
}

static ENDPOINT: OnceLock<McpEndpoint> = OnceLock::new();

pub fn endpoint() -> Option<&'static McpEndpoint> {
    ENDPOINT.get()
}

/// `--mcp-config` JSON for the CLI.
pub fn cli_config(e: &McpEndpoint) -> String {
    json!({ "mcpServers": { "race": { "type": "http", "url": e.url, "headers": { "Authorization": format!("Bearer {}", e.token) } } } }).to_string()
}

fn random_token() -> String {
    (0..32).map(|_| format!("{:x}", rand::random_range(0..16u8))).collect()
}

/// Runs one tool: (name, arguments as JSON text) → result.
pub type ToolRunner = Arc<dyn Fn(&str, &str) -> Value + Send + Sync>;

pub fn start(core: Arc<Core>) {
    let runner: ToolRunner = Arc::new(move |name, args| super::router::execute_tool(&core, name, args));
    tauri::async_runtime::spawn(async move {
        match bind(runner).await {
            Ok(e) => {
                tracing::info!("mcp server on {}", e.url);
                let _ = ENDPOINT.set(e);
            }
            Err(e) => tracing::error!("mcp server: {e}"),
        }
    });
}

/// Binds a server on a free local port and serves it in the background.
pub async fn bind(runner: ToolRunner) -> std::io::Result<McpEndpoint> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let ep = McpEndpoint { url: format!("http://127.0.0.1:{}/mcp", addr.port()), token: random_token() };
    let token = ep.token.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { continue };
            let (r, t) = (runner.clone(), token.clone());
            tokio::spawn(async move {
                if let Err(e) = serve(stream, &r, &t).await {
                    tracing::debug!("mcp client: {e}");
                }
            });
        }
    });
    Ok(ep)
}

struct Request {
    method: String,
    auth: Option<String>,
    body: Vec<u8>,
}

async fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_REQUEST {
            return Ok(None);
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let method = lines.next().and_then(|l| l.split_whitespace().next()).unwrap_or("").to_string();
    let mut len = 0usize;
    let mut auth = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-length" {
                len = v.trim().parse().unwrap_or(0);
            } else if k == "authorization" {
                auth = Some(v.trim().to_string());
            }
        }
    }
    if len > MAX_REQUEST {
        return Ok(None);
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Ok(Some(Request { method, auth, body }))
}

async fn respond(stream: &mut TcpStream, status: &str, body: Option<&str>) -> std::io::Result<()> {
    let head = match body {
        Some(b) => format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()),
        None => format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    };
    stream.write_all(head.as_bytes()).await?;
    if let Some(b) = body {
        stream.write_all(b.as_bytes()).await?;
    }
    stream.flush().await
}

async fn serve(mut stream: TcpStream, runner: &ToolRunner, token: &str) -> std::io::Result<()> {
    let Some(req) = read_request(&mut stream).await? else { return Ok(()) };
    if req.auth.as_deref() != Some(format!("Bearer {token}").as_str()) {
        return respond(&mut stream, "401 Unauthorized", None).await;
    }
    if req.method != "POST" {
        // No server-initiated stream (GET) and no sessions to end (DELETE).
        return respond(&mut stream, "405 Method Not Allowed", None).await;
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&req.body) else {
        let e = json!({ "jsonrpc": "2.0", "id": Value::Null, "error": { "code": -32700, "message": "parse error" } });
        return respond(&mut stream, "400 Bad Request", Some(&e.to_string())).await;
    };
    let replies: Vec<Value> = match &msg {
        Value::Array(batch) => batch.iter().filter_map(|m| handle(runner, m)).collect(),
        m => handle(runner, m).into_iter().collect(),
    };
    match (replies.len(), msg.is_array()) {
        (0, _) => respond(&mut stream, "202 Accepted", None).await,
        (_, true) => respond(&mut stream, "200 OK", Some(&Value::Array(replies).to_string())).await,
        _ => respond(&mut stream, "200 OK", Some(&replies[0].to_string())).await,
    }
}

/// Tool list in MCP form (from the same registry the rest of the app uses).
pub fn tool_list() -> Value {
    Value::Array(super::tools::definitions().into_iter().map(|d| json!({ "name": d.name, "description": d.description, "inputSchema": d.parameters })).collect())
}

/// One JSON-RPC message → reply (None for notifications).
fn handle(runner: &ToolRunner, m: &Value) -> Option<Value> {
    let id = m.get("id").cloned()?;
    let method = m.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "race-engineer", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_list() })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !super::tools::definitions().iter().any(|d| d.name == name) {
                Err((-32602, format!("unknown tool {name}")))
            } else {
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let value = runner(name, &args.to_string());
                tracing::debug!("tool {name} → {value}");
                let is_error = value.get("error").is_some();
                Ok(json!({ "content": [{ "type": "text", "text": value.to_string() }], "isError": is_error }))
            }
        }
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_in_mcp_form() {
        let t = tool_list();
        let list = t.as_array().unwrap();
        assert!(list.iter().any(|x| x["name"] == "get_fuel_strategy"));
        assert!(list.iter().all(|x| x["inputSchema"]["type"] == "object"));
    }

    /// The whole chain with the real CLI: Claude calls a race tool over MCP and answers with its
    /// numbers.
    #[tokio::test]
    #[ignore = "needs a logged-in Claude CLI; run with --ignored"]
    async fn live_claude_uses_the_race_tools() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let runner: ToolRunner = Arc::new(move |name, _| {
            c.fetch_add(1, Ordering::SeqCst);
            println!("tool called: {name}");
            json!({ "fuel_l": 23.4, "per_lap_l": 2.9, "laps_possible": 8.1, "laps_to_go": 12, "enough": false, "refuel_l": 12.5 })
        });
        let ep = bind(runner).await.unwrap();
        let exe = super::super::claude::find_exe("").expect("claude.exe");
        let s = crate::storage::settings::Settings::default();
        let cfg = super::super::claude::ChatConfig { exe, model: "haiku".into(), system: super::super::prompts::system_prompt(&s), mcp_config: Some(cli_config(&ep)), cwd: std::env::temp_dir() };
        let cli = super::super::claude::ClaudeCli::new();
        let mut streamed = String::new();
        let t = std::time::Instant::now();
        let msg = "Live state: {\"live\":true}\nDriver: Reicht der Sprit bis ins Ziel?";
        let answer = cli.ask(&cfg, msg, std::time::Duration::from_secs(90), 5, &mut |x| streamed.push_str(x)).await.unwrap();
        println!("{:.1} s: {answer}", t.elapsed().as_secs_f32());
        assert!(calls.load(Ordering::SeqCst) >= 1, "no tool call");
        assert!(!streamed.is_empty());
        let t = std::time::Instant::now();
        let answer = cli.ask(&cfg, "Live state: {\"live\":true}\nDriver: Und wie viel muss ich nachtanken?", std::time::Duration::from_secs(90), 5, &mut |_| {}).await.unwrap();
        println!("{:.1} s: {answer}", t.elapsed().as_secs_f32());
        cli.reset().await;
    }

    #[test]
    fn config_carries_the_token() {
        let e = McpEndpoint { url: "http://127.0.0.1:1/mcp".into(), token: "abc".into() };
        let c: Value = serde_json::from_str(&cli_config(&e)).unwrap();
        assert_eq!(c["mcpServers"]["race"]["headers"]["Authorization"], "Bearer abc");
        assert_eq!(random_token().len(), 32);
    }
}
