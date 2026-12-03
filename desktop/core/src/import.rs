//! Copying audio into the library. A file is identified by the SHA-256 of
//! its bytes, so re-plugging the card, renaming a file or importing the same
//! memo twice never creates a duplicate.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{audio, db, Library};

pub const AUDIO_EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "aac", "mp4", "flac", "ogg", "oga", "opus", "webm"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "result")]
pub enum ImportOutcome {
    Imported { recording_id: String, name: String },
    Duplicate { name: String },
    Failed { name: String, error: String },
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Imports one file. `source_kind` is "file", "card" or "wifi".
pub fn import_file(lib: &Library, path: &Path, source_kind: &str) -> ImportOutcome {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match import_inner(lib, path, source_kind, &name) {
        Ok(Some(id)) => ImportOutcome::Imported { recording_id: id, name },
        Ok(None) => ImportOutcome::Duplicate { name },
        Err(e) => ImportOutcome::Failed { name, error: format!("{e:#}") },
    }
}

fn import_inner(lib: &Library, path: &Path, source_kind: &str, name: &str) -> Result<Option<String>> {
    if !is_audio(path) {
        bail!("not an audio file this app can read");
    }
    let size = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?.len();
    if size < 1024 {
        bail!("file is empty");
    }
    let hash = hash_file(path)?;
    let mut conn = lib.connect()?;
    if db::hash_exists(&conn, &hash)? {
        return Ok(None);
    }

    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_ascii_lowercase();
    let rel = format!("audio/{}/{}.{}", &hash[..2], hash, ext);
    let dest = lib.resolve(&rel);
    std::fs::create_dir_all(dest.parent().unwrap())?;
    copy_verified(path, &dest, &hash)?;

    let duration_ms = if ext == "wav" { audio::wav_duration_ms(&dest) } else { None };
    // The recorder has no clock, so its file times are meaningless; for any
    // other file the modification time is a fair guess at when it was made.
    let recorded_at = if source_kind == "file" && !looks_like_recorder_file(name) {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
    } else {
        None
    };

    let rec = db::insert_recording(
        &mut conn,
        &db::NewRecording {
            source_name: name,
            source_size: size as i64,
            source_kind,
            file_path: &rel,
            hash: &hash,
            duration_ms,
            recorded_at,
            title: name,
        },
    )?;
    Ok(Some(rec.id))
}

/// Copies to a temporary name, checks the hash, then renames into place.
fn copy_verified(src: &Path, dest: &Path, hash: &str) -> Result<()> {
    if dest.exists() && hash_file(dest)? == hash {
        return Ok(());
    }
    let tmp = dest.with_extension("part");
    {
        let mut from = File::open(src)?;
        let mut to = File::create(&tmp)?;
        std::io::copy(&mut from, &mut to)?;
        to.flush()?;
        to.sync_all()?;
    }
    if hash_file(&tmp)? != hash {
        let _ = std::fs::remove_file(&tmp);
        bail!("copy did not match the original (card read error?)");
    }
    std::fs::rename(&tmp, dest)?;
    Ok(())
}

pub fn looks_like_recorder_file(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.len() == 11 && n.starts_with("REC") && n.ends_with(".WAV") && n[3..7].chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_once() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().join("lib")).unwrap();
        let src = dir.path().join("REC0003.WAV");
        let mut bytes = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 0, 1, 0]);
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&32000u32.to_le_bytes());
        bytes.extend_from_slice(&[2, 0, 16, 0]);
        bytes.extend_from_slice(b"data\0\0\0\0");
        bytes.extend(std::iter::repeat(0u8).take(32000));
        std::fs::write(&src, &bytes).unwrap();

        match import_file(&lib, &src, "card") {
            ImportOutcome::Imported { recording_id, .. } => {
                let conn = lib.connect().unwrap();
                let rec = db::get_recording(&conn, &recording_id).unwrap();
                assert_eq!(rec.duration_ms, Some(1000));
                assert!(lib.resolve(&rec.file_path).exists());
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(import_file(&lib, &src, "card"), ImportOutcome::Duplicate { .. }));
        assert!(looks_like_recorder_file("rec0003.wav"));
        assert!(!looks_like_recorder_file("memo.wav"));
    }
}
