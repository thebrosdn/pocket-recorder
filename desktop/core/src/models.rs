//! Whisper model files (ggml format) and downloading them from Hugging Face.

use std::io::{Read, Write};
use std::path::PathBuf;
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
        .map(|m| ModelStatus { spec: *m, installed: lib.models_dir().join(m.file).exists() })
        .collect()
}

fn url(file: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{file}")
}

/// Downloads a model, reporting (bytes so far, total). Writes to a .part file
/// first so a cancelled download never looks installed.
pub fn download(lib: &Library, id: &str, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    let Some(m) = spec(id) else { bail!("unknown model {id}") };
    let dest = lib.models_dir().join(m.file);
    if dest.exists() {
        return Ok(dest);
    }
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60 * 60))
        .build()?;
    let mut resp = client.get(url(m.file)).send()?.error_for_status()?;
    let total = resp.content_length().unwrap_or(m.size_mb as u64 * 1024 * 1024);
    let tmp = dest.with_extension("part");
    let mut file = std::fs::File::create(&tmp)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut last = 0u64;
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        got += n as u64;
        if got - last > 2 * 1024 * 1024 {
            progress(got, total);
            last = got;
        }
    }
    file.sync_all()?;
    drop(file);
    if resp.content_length().is_some_and(|len| len != got) {
        let _ = std::fs::remove_file(&tmp);
        bail!("download incomplete ({got} of {total} bytes)");
    }
    std::fs::rename(&tmp, &dest)?;
    progress(got, got);
    Ok(dest)
}
