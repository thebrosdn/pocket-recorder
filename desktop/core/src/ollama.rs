//! One-click Ollama: download and install it, start it, and fetch the notes
//! model, reporting progress as it goes.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

use crate::models::CANCELLED;

const INSTALLER_URL: &str = "https://ollama.com/download/OllamaSetup.exe";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaStatus {
    pub installed: bool,
    pub running: bool,
    pub model: String,
    pub model_ready: bool,
}

/// One step of the setup, for the progress line in Settings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupProgress {
    /// download | install | start | pull | done
    pub stage: String,
    pub detail: String,
    pub got: u64,
    pub total: u64,
}

fn client(timeout: Option<Duration>) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(concat!("PocketRecorder/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .build()?)
}

/// Where the Ollama installer puts ollama.exe, or the one on PATH.
pub fn exe_path() -> Option<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Programs").join("Ollama").join("ollama.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    let name = if cfg!(windows) { "ollama.exe" } else { "ollama" };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn running(url: &str) -> bool {
    client(Some(Duration::from_secs(3)))
        .and_then(|c| Ok(c.get(format!("{url}/api/version")).send()?.error_for_status()?))
        .is_ok()
}

/// "qwen3:14b" matches "qwen3:14b"; "llama3" matches "llama3:latest".
fn same_model(have: &str, want: &str) -> bool {
    let full = |m: &str| if m.contains(':') { m.to_string() } else { format!("{m}:latest") };
    full(have) == full(want)
}

fn model_ready(url: &str, model: &str) -> bool {
    let Ok(c) = client(Some(Duration::from_secs(5))) else { return false };
    let Ok(v) = c.get(format!("{url}/api/tags")).send().and_then(|r| r.json::<Value>()) else { return false };
    v["models"].as_array().is_some_and(|ms| ms.iter().any(|m| m["name"].as_str().is_some_and(|n| same_model(n, model))))
}

pub fn status(url: &str, model: &str) -> OllamaStatus {
    let url = url.trim_end_matches('/');
    let running = running(url);
    OllamaStatus {
        installed: running || exe_path().is_some(),
        running,
        model: model.to_string(),
        model_ready: running && model_ready(url, model),
    }
}

/// Does whatever is still missing: install, start, pull the model.
pub fn setup(url: &str, model: &str, cancel: &AtomicBool, mut on: impl FnMut(SetupProgress)) -> Result<()> {
    let url = url.trim_end_matches('/');
    let mut step = |stage: &str, detail: String, got: u64, total: u64| {
        on(SetupProgress { stage: stage.into(), detail, got, total });
    };
    let cancelled = || cancel.load(Ordering::Relaxed);

    if !running(url) && exe_path().is_none() {
        install(cancel, &mut step)?;
    }
    if !running(url) {
        step("start", "Starting Ollama".into(), 0, 0);
        start()?;
        let t = Instant::now();
        while !running(url) {
            if cancelled() {
                bail!(CANCELLED);
            }
            if t.elapsed() > Duration::from_secs(45) {
                bail!("Ollama is installed but did not start. Open it from the Start menu, then try again.");
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    }
    if !model_ready(url, model) {
        pull(url, model, cancel, &mut step)?;
    }
    step("done", format!("Ollama is ready with {model}"), 0, 0);
    Ok(())
}

fn install(cancel: &AtomicBool, step: &mut impl FnMut(&str, String, u64, u64)) -> Result<()> {
    if !cfg!(windows) {
        bail!("Install Ollama from ollama.com, then try again.");
    }
    let dir = std::env::temp_dir().join("pocketrec-ollama");
    std::fs::create_dir_all(&dir)?;
    let setup = dir.join("OllamaSetup.exe");
    let mut resp = client(Some(Duration::from_secs(60 * 60)))?
        .get(INSTALLER_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .context("downloading Ollama")?;
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(&setup)?;
    let mut buf = vec![0u8; 256 * 1024];
    let (mut got, mut last) = (0u64, 0u64);
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = std::fs::remove_file(&setup);
            bail!(CANCELLED);
        }
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        got += n as u64;
        if got - last > 2 * 1024 * 1024 {
            step("download", "Downloading Ollama".into(), got, total);
            last = got;
        }
    }
    drop(file);
    step("install", "Installing Ollama".into(), 0, 0);
    // Inno Setup: no windows, no prompts. Ollama installs per user, so no admin prompt.
    let mut cmd = std::process::Command::new(&setup);
    cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]);
    no_window(&mut cmd, false);
    let status = cmd.status().context("running the Ollama installer")?;
    let _ = std::fs::remove_file(&setup);
    if !status.success() {
        bail!("the Ollama installer stopped with {status}");
    }
    if exe_path().is_none() {
        bail!("Ollama installed, but ollama.exe was not found. Restart PocketRecorder and try again.");
    }
    Ok(())
}

#[cfg(windows)]
fn no_window(cmd: &mut std::process::Command, detached: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    cmd.creation_flags(if detached { CREATE_NO_WINDOW | DETACHED_PROCESS } else { CREATE_NO_WINDOW });
}
#[cfg(not(windows))]
fn no_window(_cmd: &mut std::process::Command, _detached: bool) {}

fn start() -> Result<()> {
    let exe = exe_path().context("ollama.exe not found")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("serve").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    no_window(&mut cmd, true);
    cmd.spawn().context("starting Ollama")?;
    Ok(())
}

fn pull(url: &str, model: &str, cancel: &AtomicBool, step: &mut impl FnMut(&str, String, u64, u64)) -> Result<()> {
    step("pull", format!("Downloading {model}"), 0, 0);
    let resp = client(None)?
        .post(format!("{url}/api/pull"))
        .json(&json!({ "model": model, "stream": true }))
        .send()
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("asking Ollama to download {model}"))?;
    let mut last = Instant::now() - Duration::from_secs(1);
    for line in BufReader::new(resp).lines() {
        if cancel.load(Ordering::Relaxed) {
            bail!(CANCELLED);
        }
        let line = line?;
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(e) = v["error"].as_str() {
            bail!("Ollama could not download {model}: {e}");
        }
        let status = v["status"].as_str().unwrap_or_default();
        if status == "success" {
            return Ok(());
        }
        if last.elapsed() > Duration::from_millis(300) {
            last = Instant::now();
            let detail = if status.starts_with("pulling") { format!("Downloading {model}") } else { status.to_string() };
            step("pull", detail, v["completed"].as_u64().unwrap_or(0), v["total"].as_u64().unwrap_or(0));
        }
    }
    bail!("Ollama stopped before {model} finished downloading; try again")
}

#[cfg(test)]
mod tests {
    #[test]
    fn model_names() {
        assert!(super::same_model("qwen3:14b", "qwen3:14b"));
        assert!(super::same_model("llama3:latest", "llama3"));
        assert!(!super::same_model("qwen3:8b", "qwen3:14b"));
    }
}
