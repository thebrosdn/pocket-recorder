//! Core of PocketRecorder Desktop: the library on disk, importing audio,
//! transcription with whisper.cpp, and turning transcripts into notes with an
//! LLM. The Tauri app is a thin layer of commands and events over this crate.

pub mod audio;
pub mod db;
pub mod device;
pub mod import;
pub mod jobs;
pub mod llm;
pub mod models;
pub mod ollama;
pub mod recipes;
pub mod sync;
pub mod transcribe;

use std::path::{Path, PathBuf};

/// Where everything lives: one SQLite file, an audio folder and a models folder.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn open(root: impl Into<PathBuf>) -> anyhow::Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(root.join("audio"))?;
        std::fs::create_dir_all(root.join("models"))?;
        let lib = Self { root };
        // Create or migrate the schema once, up front.
        db::open(&lib.db_path())?;
        Ok(lib)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn db_path(&self) -> PathBuf {
        self.root.join("library.sqlite")
    }
    pub fn audio_dir(&self) -> PathBuf {
        self.root.join("audio")
    }
    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }
    /// Absolute path of a file stored relative to the library root.
    pub fn resolve(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
    pub fn connect(&self) -> anyhow::Result<rusqlite::Connection> {
        db::open(&self.db_path())
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
