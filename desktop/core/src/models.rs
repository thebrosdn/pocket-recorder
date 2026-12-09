//! Whisper model files (ggml format) and downloading them from Hugging Face.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{bail, Result};
use serde::Serialize;

use crate::Library;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    pub size_mb: u32,
    pub note: &'static str,
}

pub const DEFAULT_MODEL: &str = "large-v3-turbo-q5";

pub const MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "large-v3-turbo-q5",
        label: "Large v3 Turbo (recommended)",
        file: "ggml-large-v3-turbo-q5_0.bin",
        size_mb: 574,
        note: "Best accuracy for the speed. Wants a GPU for long recordings.",
    },
    ModelSpec {
        id: "large-v3-turbo",
        label: "Large v3 Turbo, full precision",
        file: "ggml-large-v3-turbo.bin",
        size_mb: 1624,
        note: "Slightly more accurate, three times the size.",
    },
    ModelSpec {
        id: "small",
        label: "Small",
        file: "ggml-small.bin",
        size_mb: 488,
        note: "Fast on any CPU. Weaker with accents and jargon.",
    },
    ModelSpec {
        id: "base",
        label: "Base",
        file: "ggml-base.bin",
        size_mb: 148,
        note: "Quick tests only.",
    },
];

pub fn spec(id: &str) -> Option<&'static ModelSpec> {
    MODELS.iter().find(|m| m.id == id)
}

pub fn model_path(lib: &Library, id: &str) -> Option<PathBuf> {
    spec(id).map(|m| lib.models_dir().join(m.file))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    #[serde(flatten)]
    pub spec: ModelSpec,
    pub installed: bool,
}

pub fn list(lib: &Library) -> Vec<ModelStatus> {
    MODELS
        .iter()
        .map(|m| {
            let dest = lib.models_dir().join(m.file);
            if !is_installed(&dest) {
                recover(&dest);
            }
            ModelStatus { spec: *m, installed: is_installed(&dest) }
        })
        .collect()
}

/// A model file counts as installed when it exists and is not trivially small.
pub fn is_installed(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_file() && m.len() > 1024 * 1024).unwrap_or(false)
}

fn part_path(dest: &Path) -> PathBuf {
    dest.with_extension("bin.part")
}
fn size_path(dest: &Path) -> PathBuf {
    dest.with_extension("bin.size")
}

/// A download that finished but could not be renamed into place (Windows
/// Defender often holds a fresh file open for a moment) is finished here.
fn recover(dest: &Path) {
    let part = part_path(dest);
    let expected = std::fs::read_to_string(size_path(dest)).ok().and_then(|s| s.trim().parse::<u64>().ok());
    let actual = std::fs::metadata(&part).map(|m| m.len()).ok();
    if let (Some(e), Some(a)) = (expected, actual) {
        if e == a && finalize(&part, dest).is_ok() {
            let _ = std::fs::remove_file(size_path(dest));
        }
    }
}

/// Moves the finished download into place. Retries for up to 30 s while
/// another process (antivirus, indexer) has the file open, then falls back
/// to copying it.
fn finalize(part: &Path, dest: &Path) -> Result<()> {
    let mut last_err = None;
    for _ in 0..60 {
        match std::fs::rename(part, dest) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    std::fs::copy(part, dest).map_err(|e| {
        anyhow::anyhow!("could not move the model into place ({}; then {e})", last_err.map(|e| e.to_string()).unwrap_or_default())
    })?;
    let _ = std::fs::remove_file(part);
    Ok(())
}

pub fn url(file: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{file}")
}

/// The error text of a download stopped with `cancel`.
pub const CANCELLED: &str = "Cancelled";

/// Downloads a model, reporting (bytes so far, total). Writes to a .part file
/// first so a cancelled download never looks installed. Setting `cancel`
/// stops it and removes the partial file.
pub fn download(lib: &Library, id: &str, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    let Some(m) = spec(id) else { bail!("unknown model {id}") };
    let dest = lib.models_dir().join(m.file);
    std::fs::create_dir_all(lib.models_dir())?;
    if is_installed(&dest) {
        return Ok(dest);
    }
    recover(&dest);
    if is_installed(&dest) {
        return Ok(dest);
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("PocketRecorder/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(2 * 60 * 60))
        .build()?;
    let mut resp = client.get(url(m.file)).send()?.error_for_status()?;
    let length = resp.content_length();
    let total = length.unwrap_or(m.size_mb as u64 * 1_000_000);
    let part = part_path(&dest);
    if let Some(len) = length {
        std::fs::write(size_path(&dest), len.to_string())?;
    }
    let mut file = std::fs::File::create(&part)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut last = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(size_path(&dest));
            bail!(CANCELLED);
        }
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        got += n as u64;
        if got - last > 2 * 1024 * 1024 {
            progress(got, total.max(got));
            last = got;
        }
    }
    file.sync_all()?;
    drop(file);
    if length.is_some_and(|len| len != got) || got < 1024 * 1024 {
        let _ = std::fs::remove_file(&part);
        bail!("download incomplete ({got} of {total} bytes); try again");
    }
    finalize(&part, &dest)?;
    let _ = std::fs::remove_file(size_path(&dest));
    progress(got, got);
    Ok(dest)
}

/// Removes a downloaded model and any partial download of it.
pub fn delete(lib: &Library, id: &str) -> Result<()> {
    let Some(m) = spec(id) else { bail!("unknown model {id}") };
    let dest = lib.models_dir().join(m.file);
    for p in [part_path(&dest), size_path(&dest)] {
        let _ = std::fs::remove_file(p);
    }
    match std::fs::remove_file(&dest) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow::anyhow!("could not remove {} ({e}); close anything using it and try again", m.file)),
    }
}

/// Uses a model file the user already has (for example downloaded in a browser).
pub fn install_from_file(lib: &Library, id: &str, src: &Path) -> Result<PathBuf> {
    let Some(m) = spec(id) else { bail!("unknown model {id}") };
    let mut head = [0u8; 4];
    std::fs::File::open(src)?.read_exact(&mut head)?;
    // ggml model files start with the magic 0x67676d6c ("ggml") in little-endian.
    if u32::from_le_bytes(head) != 0x6767_6d6c {
        bail!("that file is not a whisper.cpp (ggml) model");
    }
    let dest = lib.models_dir().join(m.file);
    std::fs::create_dir_all(lib.models_dir())?;
    let part = part_path(&dest);
    std::fs::copy(src, &part)?;
    finalize(&part, &dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_finished_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        let dest = lib.models_dir().join(MODELS[0].file);
        let data = vec![7u8; 2 * 1024 * 1024];
        std::fs::write(part_path(&dest), &data).unwrap();
        std::fs::write(size_path(&dest), (data.len() + 1).to_string()).unwrap();
        assert!(!list(&lib)[0].installed, "size mismatch must not install");
        std::fs::write(size_path(&dest), data.len().to_string()).unwrap();
        assert!(list(&lib)[0].installed);
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn delete_removes_model_and_partials() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        let dest = lib.models_dir().join(MODELS[3].file);
        std::fs::write(&dest, vec![1u8; 2 * 1024 * 1024]).unwrap();
        std::fs::write(part_path(&dest), b"x").unwrap();
        assert!(list(&lib)[3].installed);
        delete(&lib, MODELS[3].id).unwrap();
        assert!(!dest.exists() && !part_path(&dest).exists());
        delete(&lib, MODELS[3].id).unwrap();
    }

    #[test]
    fn install_from_file_checks_magic() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().join("lib")).unwrap();
        let bad = dir.path().join("bad.bin");
        std::fs::write(&bad, b"<html>").unwrap();
        assert!(install_from_file(&lib, "base", &bad).is_err());
        let good = dir.path().join("good.bin");
        let mut bytes = 0x6767_6d6cu32.to_le_bytes().to_vec();
        bytes.resize(2 * 1024 * 1024, 0);
        std::fs::write(&good, bytes).unwrap();
        install_from_file(&lib, "base", &good).unwrap();
        assert!(list(&lib).iter().any(|m| m.spec.id == "base" && m.installed));
    }
}
