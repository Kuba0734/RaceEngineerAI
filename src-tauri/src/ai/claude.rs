//! The local Claude Code CLI as the engineer's brain.
//!
//! Answers: one long-running `claude -p` process in stream-json mode, so the program start (3–6 s)
//! is paid once and not per question; it keeps the conversation of the session itself. The race
//! tools come from the app's own MCP server (`mcp.rs`). Built-in tools, settings files, other MCP
//! servers and session files of the CLI are switched off.
//!
//! One-shot calls (`once`) write the wordings of the calls in the background.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

#[derive(Debug, thiserror::Error)]
pub enum ClaudeError {
    #[error("Claude CLI not found")]
    NotFound,
    #[error("Claude CLI could not start: {0}")]
    Spawn(String),
    #[error("Claude took too long")]
    Timeout,
    #[error("Claude: {0}")]
    Failed(String),
}

/// What the long-running process is started with; a change restarts it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatConfig {
    pub exe: PathBuf,
    pub model: String,
    pub system: String,
    pub mcp_config: Option<String>,
    pub cwd: PathBuf,
}

struct Proc {
    child: Child,
    stdin: ChildStdin,
    out: Lines<BufReader<ChildStdout>>,
    cfg: ChatConfig,
    turns: u32,
}

#[derive(Default)]
pub struct ClaudeCli {
    proc: tokio::sync::Mutex<Option<Proc>>,
}

/// claude.exe: the configured path, else PATH, else the default install folders.
pub fn find_exe(custom: &str) -> Option<PathBuf> {
    let custom = custom.trim().trim_matches('"');
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        return p.is_file().then_some(p);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join("claude.exe"));
            candidates.push(dir.join("claude.cmd"));
        }
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local").join("bin").join("claude.exe"));
        candidates.push(home.join(".claude").join("local").join("claude.exe"));
    }
    if let Some(roaming) = dirs::data_dir() {
        candidates.push(roaming.join("npm").join("claude.cmd"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn command(exe: &Path, cwd: &Path) -> Command {
    let is_cmd = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut c = if is_cmd {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(exe);
        c
    } else {
        Command::new(exe)
    };
    #[cfg(windows)]
    {
        // No console window flashing up over the game.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    // claude.ai connectors of the user stay out (they would also slow the start down).
    c.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false").current_dir(cwd).kill_on_drop(true).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    c
}

/// Arguments every call shares: no built-in tools, no settings, hooks or sessions on disk.
fn base_args(c: &mut Command, model: &str, effort: &str, system: &str) {
    c.args(["-p", "--model", model, "--effort", effort, "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence", "--system-prompt", system]);
}

impl ClaudeCli {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ends the running process (new session, settings changed).
    pub async fn reset(&self) {
        if let Some(mut p) = self.proc.lock().await.take() {
            let _ = p.child.start_kill();
        }
    }

    fn spawn(cfg: &ChatConfig) -> Result<Proc, ClaudeError> {
        let mut c = command(&cfg.exe, &cfg.cwd);
        // Low effort: radio answers need speed, the numbers come from the tools anyway.
        base_args(&mut c, &cfg.model, "low", &cfg.system);
        c.args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
        if let Some(mcp) = &cfg.mcp_config {
            c.args(["--mcp-config", mcp, "--allowedTools", "mcp__race"]);
        }
        let mut child = c.spawn().map_err(|e| ClaudeError::Spawn(e.to_string()))?;
        let stdin = child.stdin.take().ok_or_else(|| ClaudeError::Spawn("no stdin".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| ClaudeError::Spawn("no stdout".into()))?;
        tracing::info!("claude started ({})", cfg.model);
        Ok(Proc { child, stdin, out: BufReader::new(stdout).lines(), cfg: cfg.clone(), turns: 0 })
    }

    /// Starts the process ahead of the first question.
    pub async fn warm(&self, cfg: &ChatConfig) -> Result<(), ClaudeError> {
        let mut guard = self.proc.lock().await;
        let alive = guard.as_mut().is_some_and(|p| p.cfg == *cfg && matches!(p.child.try_wait(), Ok(None)));
        if !alive {
            *guard = Some(Self::spawn(cfg)?);
        }
        Ok(())
    }

    /// One question in the running conversation. Text arrives through `on_text` as it is
    /// written; returns the whole answer. After `max_turns` the conversation starts fresh.
    pub async fn ask(&self, cfg: &ChatConfig, message: &str, timeout: Duration, max_turns: u32, on_text: &mut (dyn FnMut(&str) + Send)) -> Result<String, ClaudeError> {
        self.warm(cfg).await?;
        let mut guard = self.proc.lock().await;
        let Some(p) = guard.as_mut() else { return Err(ClaudeError::Spawn("not running".into())) };
        let line = json!({ "type": "user", "message": { "role": "user", "content": message } }).to_string() + "\n";
        let written = async {
            p.stdin.write_all(line.as_bytes()).await?;
            p.stdin.flush().await
        };
        if let Err(e) = written.await {
            *guard = None;
            return Err(ClaudeError::Failed(format!("process gone: {e}")));
        }
        let read = read_answer(&mut p.out, on_text);
        let r = match tokio::time::timeout(timeout, read).await {
            Ok(r) => r,
            Err(_) => Err(ClaudeError::Timeout),
        };
        p.turns += 1;
        let restart = r.is_err() || p.turns >= max_turns.max(1);
        if restart {
            if let Some(mut old) = guard.take() {
                let _ = old.child.start_kill();
            }
            // Fresh process right away, so the next question does not wait for the start.
            if r.is_ok() {
                *guard = Self::spawn(cfg).ok();
            }
        }
        r
    }
}

/// Reads stream-json events up to the result of this turn.
async fn read_answer(out: &mut Lines<BufReader<ChildStdout>>, on_text: &mut (dyn FnMut(&str) + Send)) -> Result<String, ClaudeError> {
    loop {
        let Some(line) = out.next_line().await.map_err(|e| ClaudeError::Failed(e.to_string()))? else {
            return Err(ClaudeError::Failed("process ended".into()));
        };
        let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
        match ev.get("type").and_then(|t| t.as_str()) {
            Some("stream_event") => {
                let e = &ev["event"];
                if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                    if let Some(t) = e["delta"]["text"].as_str() {
                        on_text(t);
                    }
                }
            }
            Some("system") if ev["subtype"] == "init" => {
                if let Some(servers) = ev["mcp_servers"].as_array() {
                    for s in servers {
                        if s["status"] != "connected" {
                            tracing::warn!("claude mcp server {}: {}", s["name"], s["status"]);
                        }
                    }
                }
            }
            Some("result") => {
                let text = ev["result"].as_str().unwrap_or("").to_string();
                if ev["is_error"].as_bool().unwrap_or(false) || ev["subtype"] != "success" {
                    return Err(ClaudeError::Failed(if text.is_empty() { ev["subtype"].as_str().unwrap_or("error").to_string() } else { text }));
                }
                return Ok(text);
            }
            _ => {}
        }
    }
}

/// One-shot call without tools: prompt in, text out (background work like call wordings).
pub async fn once(exe: &Path, cwd: &Path, model: &str, effort: &str, system: &str, prompt: &str, timeout: Duration) -> Result<String, ClaudeError> {
    let mut c = command(exe, cwd);
    base_args(&mut c, model, effort, system);
    c.args(["--output-format", "json"]);
    let mut child = c.spawn().map_err(|e| ClaudeError::Spawn(e.to_string()))?;
    let mut stdin = child.stdin.take().ok_or_else(|| ClaudeError::Spawn("no stdin".into()))?;
    let mut stdout = child.stdout.take().ok_or_else(|| ClaudeError::Spawn("no stdout".into()))?;
    let run = async {
        stdin.write_all(prompt.as_bytes()).await.map_err(|e| ClaudeError::Failed(e.to_string()))?;
        drop(stdin);
        let mut buf = String::new();
        stdout.read_to_string(&mut buf).await.map_err(|e| ClaudeError::Failed(e.to_string()))?;
        Ok::<String, ClaudeError>(buf)
    };
    let buf = match tokio::time::timeout(timeout, run).await {
        Ok(r) => r?,
        Err(_) => {
            let _ = child.start_kill();
            return Err(ClaudeError::Timeout);
        }
    };
    let _ = child.wait().await;
    let v: Value = serde_json::from_str(buf.trim()).map_err(|_| ClaudeError::Failed(buf.chars().take(200).collect()))?;
    let text = v["result"].as_str().unwrap_or("").to_string();
    if v["is_error"].as_bool().unwrap_or(false) {
        return Err(ClaudeError::Failed(text));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_path_must_exist() {
        assert!(find_exe("C:\\definitely\\not\\here\\claude.exe").is_none());
    }

    #[tokio::test]
    #[ignore = "needs a logged-in Claude CLI; run with --ignored"]
    async fn live_one_shot() {
        let exe = find_exe("").expect("claude.exe");
        let cwd = std::env::temp_dir();
        let t = once(&exe, &cwd, "haiku", "low", "Answer with one word.", "Say: copy", Duration::from_secs(60)).await.unwrap();
        println!("{t}");
        assert!(!t.is_empty());
    }
}
