//! The LLM behind the notes. Three interchangeable providers:
//! - Claude Code: runs the `claude` CLI you are signed in to, so notes use
//!   your Claude plan (Pro/Max) instead of API billing. Personal use only.
//! - Anthropic API with your own key.
//! - Ollama on this PC, for fully offline notes.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};

use crate::db;

#[derive(Debug, Clone)]
pub enum Provider {
    ClaudeCode { binary: Option<String>, model: String, fast_model: String, workdir: PathBuf },
    Anthropic { api_key: String, model: String, fast_model: String },
    Ollama { url: String, model: String },
}

/// Which model a call needs: the strong one for notes, the fast one for sorting.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Fast,
    Strong,
}

pub const DEFAULT_PROVIDER: &str = "claude-code";

impl Provider {
    pub fn from_settings(conn: &Connection, workdir: PathBuf) -> Result<Self> {
        let get = |k: &str, d: &str| -> Result<String> {
            Ok(db::get_setting(conn, k)?.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| d.to_string()))
        };
        let provider = get("llm.provider", DEFAULT_PROVIDER)?;
        Ok(match provider.as_str() {
            "anthropic" => Provider::Anthropic {
                api_key: get("anthropic.apiKey", "")?,
                model: get("anthropic.model", "claude-sonnet-5-5")?,
                fast_model: get("anthropic.fastModel", "claude-haiku-5-5")?,
            },
            "ollama" => Provider::Ollama {
                url: get("ollama.url", "http://localhost:11434")?,
                model: get("ollama.model", "qwen3:14b")?,
            },
            _ => Provider::ClaudeCode {
                binary: db::get_setting(conn, "claudeCode.path")?.filter(|v| !v.trim().is_empty()),
                model: get("claudeCode.model", "sonnet")?,
                fast_model: get("claudeCode.fastModel", "haiku")?,
                workdir,
            },
        })
    }

    pub fn label(&self) -> String {
        match self {
            Provider::ClaudeCode { model, .. } => format!("Claude plan via Claude Code ({model})"),
            Provider::Anthropic { model, .. } => format!("Anthropic API ({model})"),
            Provider::Ollama { model, .. } => format!("Ollama ({model})"),
        }
    }

    /// Asks for a JSON object that matches `schema`.
    pub fn complete_json(&self, tier: Tier, system: &str, user: &str, schema: &Value) -> Result<Value> {
        match self {
            Provider::ClaudeCode { binary, model, fast_model, workdir } => {
                let m = if tier == Tier::Fast { fast_model } else { model };
                claude_code(binary.as_deref(), m, workdir, system, user, schema)
            }
            Provider::Anthropic { api_key, model, fast_model } => {
                let m = if tier == Tier::Fast { fast_model } else { model };
                anthropic(api_key, m, system, user, schema)
            }
            Provider::Ollama { url, model } => ollama(url, model, system, user, schema),
        }
    }
}

// ---------------------------------------------------------------- Claude Code

/// Finds the Claude Code executable: a configured path, PATH, or the native
/// installer's default location.
pub fn find_claude(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(p) = which::which("claude") {
        return Some(p);
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)?;
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    [home.join(".local").join("bin").join(exe), home.join(".claude").join("local").join(exe)]
        .into_iter()
        .find(|p| p.exists())
}

/// Builds the command. npm installs a `claude.cmd` shim on Windows; batch
/// files mangle JSON arguments, so run its JavaScript entry with node instead.
fn claude_command(bin: &PathBuf) -> Command {
    let ext = bin.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("cmd") | Some("bat") | Some("ps1")) {
        if let Some(dir) = bin.parent() {
            let cli = dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("cli.js");
            if cli.exists() {
                let node = which::which("node").unwrap_or_else(|_| PathBuf::from("node"));
                let mut c = Command::new(node);
                c.arg(cli);
                return c;
            }
        }
    }
    Command::new(bin)
}

#[cfg(windows)]
fn hide_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn hide_window(_: &mut Command) {}

fn claude_code(binary: Option<&str>, model: &str, workdir: &PathBuf, system: &str, user: &str, schema: &Value) -> Result<Value> {
    let bin = find_claude(binary).ok_or_else(|| {
        anyhow!("Claude Code is not installed. Install it from claude.com/claude-code, run `claude` once to sign in with your Pro account, then try again.")
    })?;
    std::fs::create_dir_all(workdir)?;
    let mut cmd = claude_command(&bin);
    cmd.current_dir(workdir)
        .args(["-p", "--output-format", "json", "--no-session-persistence", "--tools", ""])
        .args(["--model", model])
        .args(["--json-schema", &serde_json::to_string(schema)?])
        .args(["--system-prompt", system])
        // Notes must come from the user's plan, never a stray API key.
        .env_remove("ANTHROPIC_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_window(&mut cmd);
    let mut child = cmd.spawn().with_context(|| format!("starting {}", bin.display()))?;
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(user.as_bytes())?;
    }
    let out = wait_with_timeout(child, Duration::from_secs(15 * 60))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed = parse_claude_result(&stdout).ok_or_else(|| {
        // Keep the raw output so a failure can be diagnosed later.
        let dump = workdir.join("last-claude-output.txt");
        let _ = std::fs::write(&dump, format!("exit: {}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}", out.status));
        let msg = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        anyhow!("Claude Code failed: {} (full output saved to {})", first_line(msg), dump.display())
    })?;
    if parsed["is_error"].as_bool().unwrap_or(false) || parsed["subtype"].as_str().is_some_and(|s| s != "success") {
        let msg = parsed["result"].as_str().unwrap_or("unknown error");
        bail!("Claude Code: {}", first_line(msg));
    }
    if let Some(v) = parsed.get("structured_output").filter(|v| v.is_object()) {
        return Ok(v.clone());
    }
    let text = parsed["result"].as_str().ok_or_else(|| anyhow!("Claude Code returned no result"))?;
    extract_json(text)
}

/// Finds the result object in `claude -p --output-format json` output. On
/// Windows the JSON can arrive with a byte-order mark or with other text
/// (update notices, warnings) before or after it, so scan for the object
/// rather than parsing stdout whole.
fn parse_claude_result(stdout: &str) -> Option<Value> {
    let is_result = |v: &Value| v.is_object() && (v.get("type").is_some_and(|t| t == "result") || v.get("result").is_some());
    let text = stdout.trim_start_matches('\u{feff}');
    let mut start = 0;
    while let Some(off) = text[start..].find('{') {
        let at = start + off;
        let mut values = serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>();
        if let Some(Ok(v)) = values.next() {
            if is_result(&v) {
                return Some(v);
            }
            start = at + values.byte_offset().max(1);
        } else {
            start = at + 1;
        }
    }
    None
}

fn wait_with_timeout(mut child: std::process::Child, limit: Duration) -> Result<std::process::Output> {
    let start = std::time::Instant::now();
    // Read pipes on threads so a large output cannot block the child.
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut so, &mut v);
        v
    });
    let t2 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut se, &mut v);
        v
    });
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            bail!("timed out after {} minutes", limit.as_secs() / 60);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    Ok(std::process::Output { status, stdout: t1.join().unwrap_or_default(), stderr: t2.join().unwrap_or_default() })
}

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(300).collect()
}

/// Pulls the first JSON object out of text that may be wrapped in a code fence.
pub fn extract_json(text: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        return Ok(v);
    }
    let start = text.find('{').ok_or_else(|| anyhow!("no JSON in model output"))?;
    let end = text.rfind('}').ok_or_else(|| anyhow!("no JSON in model output"))?;
    serde_json::from_str(&text[start..=end]).context("model output was not valid JSON")
}

// ---------------------------------------------------------------- Anthropic API

fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(15 * 60))
        .build()?)
}

fn anthropic(api_key: &str, model: &str, system: &str, user: &str, schema: &Value) -> Result<Value> {
    if api_key.trim().is_empty() {
        bail!("No Anthropic API key set. Add one in Settings, or switch to Claude Code.");
    }
    let body = json!({
        "model": model,
        "max_tokens": 16000,
        "system": system,
        "messages": [{ "role": "user", "content": user }],
        "tools": [{ "name": "save_output", "description": "Save the result.", "input_schema": schema }],
        "tool_choice": { "type": "tool", "name": "save_output" }
    });
    let resp = http()?
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()?;
    let status = resp.status();
    let v: Value = resp.json().context("reading Anthropic response")?;
    if !status.is_success() {
        bail!("Anthropic API {}: {}", status, v["error"]["message"].as_str().unwrap_or("error"));
    }
    v["content"]
        .as_array()
        .and_then(|c| c.iter().find(|b| b["type"] == "tool_use"))
        .map(|b| b["input"].clone())
        .ok_or_else(|| anyhow!("Anthropic API returned no result (stop reason {})", v["stop_reason"]))
}

// ---------------------------------------------------------------- Ollama

fn ollama(url: &str, model: &str, system: &str, user: &str, schema: &Value) -> Result<Value> {
    let body = json!({
        "model": model,
        "stream": false,
        "format": schema,
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }],
        "options": { "num_ctx": 32768, "temperature": 0.2 }
    });
    let resp = http()?
        .post(format!("{}/api/chat", url.trim_end_matches('/')))
        .json(&body)
        .send()
        .context("Ollama is not running (start it, or change the notes engine in Settings)")?;
    let status = resp.status();
    let v: Value = resp.json()?;
    if !status.is_success() {
        bail!("Ollama {}: {}", status, v["error"].as_str().unwrap_or("error"));
    }
    extract_json(v["message"]["content"].as_str().unwrap_or(""))
}

// ---------------------------------------------------------------- health check

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCheck {
    pub ok: bool,
    pub label: String,
    pub detail: String,
}

/// A tiny real request, so Settings can show whether notes will work.
pub fn check(p: &Provider) -> ProviderCheck {
    let schema = json!({
        "type": "object", "additionalProperties": false,
        "properties": { "reply": { "type": "string" } }, "required": ["reply"]
    });
    let label = p.label();
    match p.complete_json(Tier::Fast, "Reply with the single word ready.", "Are you ready?", &schema) {
        Ok(v) => ProviderCheck { ok: true, label, detail: format!("Connected. Reply: {}", v["reply"].as_str().unwrap_or("")) },
        Err(e) => ProviderCheck { ok: false, label, detail: format!("{e:#}") },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_result_with_noise() {
        let json = r#"{"type":"result","subtype":"success","is_error":false,"result":"{}","structured_output":{"reply":"ready"}}"#;
        for raw in [
            json.to_string(),
            format!("\u{feff}{json}\r\n"),
            format!("A new version of Claude Code is available\r\n{json}\r\n"),
            format!("{json}\r\n{{\"note\":1}}\r\nWarning: something\r\n"),
        ] {
            let v = parse_claude_result(&raw).unwrap_or_else(|| panic!("failed on {raw:?}"));
            assert_eq!(v["structured_output"]["reply"], "ready");
        }
        assert!(parse_claude_result("Not logged in").is_none());
    }

    #[test]
    fn json_from_fenced_text() {
        let v = extract_json("Here you go:\n```json\n{\"a\": 1}\n```").unwrap();
        assert_eq!(v["a"], 1);
    }
}
