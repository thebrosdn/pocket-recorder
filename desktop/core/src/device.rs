//! Finding recordings on the recorder. Plugged in by USB (or with its microSD
//! card in a card reader), the card shows up as a drive with REC####.WAV files
//! in its root. The recorder has no Wi-Fi.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::import::{self, looks_like_recorder_file, ImportOutcome};
use crate::{db, Library};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardInfo {
    pub root: String,
    pub files: usize,
    pub new_files: usize,
    pub new_bytes: u64,
}

/// Files the recorder's firmware keeps in the card root, so a recorder with
/// no recordings yet still counts as connected.
const RECORDER_MARKERS: [&str; 3] = ["STATUS.TXT", "SETTINGS.TXT", "SYSTEM.LOG"];

fn has_recorder_markers(root: &Path) -> bool {
    RECORDER_MARKERS.iter().any(|f| root.join(f).is_file())
}

/// Candidate mount points for removable cards.
fn candidate_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        for letter in b'A'..=b'Z' {
            // A: and B: are floppy letters and can stall; skip them.
            if letter < b'C' {
                continue;
            }
            out.push(PathBuf::from(format!("{}:\\", letter as char)));
        }
    } else {
        for base in ["/Volumes", "/media", "/run/media", "/mnt"] {
            if let Ok(rd) = std::fs::read_dir(base) {
                for e in rd.flatten() {
                    let p = e.path();
                    out.push(p.clone());
                    // /media/<user>/<volume>
                    if let Ok(rd2) = std::fs::read_dir(&p) {
                        out.extend(rd2.flatten().map(|e| e.path()));
                    }
                }
            }
        }
    }
    out
}

pub fn recorder_files(root: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    let mut files: Vec<(PathBuf, u64)> = rd
        .flatten()
        .filter(|e| looks_like_recorder_file(&e.file_name().to_string_lossy()))
        .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| (e.path(), m.len())))
        .collect();
    files.sort();
    files
}

/// Drives that hold recorder files, with how many are not imported yet.
pub fn scan_cards(lib: &Library) -> Result<Vec<CardInfo>> {
    let conn = lib.connect()?;
    let mut cards = Vec::new();
    for root in candidate_roots() {
        if root.starts_with(lib.root()) {
            continue;
        }
        let files = recorder_files(&root);
        if files.is_empty() && !has_recorder_markers(&root) {
            continue;
        }
        let mut new_files = 0;
        let mut new_bytes = 0;
        for (p, size) in &files {
            let name = p.file_name().unwrap().to_string_lossy();
            if !db::source_seen(&conn, &name, *size as i64)? {
                new_files += 1;
                new_bytes += size;
            }
        }
        cards.push(CardInfo { root: root.to_string_lossy().into_owned(), files: files.len(), new_files, new_bytes });
    }
    Ok(cards)
}

/// Imports every recorder file on a card, oldest number first. Files whose
/// name and size were imported before are skipped without hashing.
pub fn import_card(lib: &Library, root: &Path, mut on_file: impl FnMut(usize, usize, &ImportOutcome)) -> Result<Vec<ImportOutcome>> {
    let conn = lib.connect()?;
    let todo: Vec<_> = recorder_files(root)
        .into_iter()
        .filter(|(p, size)| {
            let name = p.file_name().unwrap().to_string_lossy();
            !db::source_seen(&conn, &name, *size as i64).unwrap_or(false)
        })
        .collect();
    drop(conn);
    let mut out = Vec::new();
    for (i, (p, _)) in todo.iter().enumerate() {
        let r = import::import_file(lib, p, "card");
        on_file(i + 1, todo.len(), &r);
        out.push(r);
    }
    Ok(out)
}
