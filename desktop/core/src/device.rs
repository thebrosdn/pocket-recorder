//! Finding recordings on the recorder. Two ways in today's firmware:
//! - the microSD card in a card reader shows up as a drive with REC####.WAV
//!   files in its root;
//! - Wi-Fi sync (PWR short press): the recorder runs its own access point at
//!   192.168.4.1 with /api/list and /rec/<name> downloads.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::import::{self, looks_like_recorder_file, ImportOutcome};
use crate::{db, Library};

pub const WIFI_BASE: &str = "http://192.168.4.1";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardInfo {
    pub root: String,
    pub files: usize,
    pub new_files: usize,
    pub new_bytes: u64,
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
        if files.is_empty() {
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

// ---------------------------------------------------------------- Wi-Fi

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RemoteFile {
    pub name: String,
    pub size: u64,
}

fn client(timeout: Duration) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().timeout(timeout).connect_timeout(Duration::from_secs(3)).build()?)
}

/// Lists recordings when this PC is joined to the recorder's Wi-Fi.
pub fn wifi_list(base: &str) -> Result<Vec<RemoteFile>> {
    let resp = client(Duration::from_secs(8))?
        .get(format!("{base}/api/list"))
        .send()
        .context("recorder not reachable; join its PocketRec-XXXX Wi-Fi first")?;
    if !resp.status().is_success() {
        bail!("recorder answered {}", resp.status());
    }
    Ok(resp.json()?)
}

pub fn wifi_import(
    lib: &Library,
    base: &str,
    mut on_progress: impl FnMut(&str, u64, u64),
) -> Result<Vec<ImportOutcome>> {
    let files = wifi_list(base)?;
    let conn = lib.connect()?;
    let todo: Vec<_> = files
        .into_iter()
        .filter(|f| looks_like_recorder_file(&f.name))
        .filter(|f| !db::source_seen(&conn, &f.name, f.size as i64).unwrap_or(false))
        .collect();
    drop(conn);
    let tmp_dir = lib.root().join("incoming");
    std::fs::create_dir_all(&tmp_dir)?;
    let http = client(Duration::from_secs(60 * 30))?;
    let mut out = Vec::new();
    for f in todo {
        let dest = tmp_dir.join(&f.name);
        let r = (|| -> Result<()> {
            let mut resp = http.get(format!("{base}/rec/{}", f.name)).send()?.error_for_status()?;
            let mut file = std::fs::File::create(&dest)?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut got = 0u64;
            loop {
                let n = std::io::Read::read(&mut resp, &mut buf)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])?;
                got += n as u64;
                on_progress(&f.name, got, f.size);
            }
            if got != f.size {
                bail!("download stopped at {got} of {} bytes", f.size);
            }
            Ok(())
        })();
        let outcome = match r {
            Ok(()) => import::import_file(lib, &dest, "wifi"),
            Err(e) => ImportOutcome::Failed { name: f.name.clone(), error: format!("{e:#}") },
        };
        let _ = std::fs::remove_file(&dest);
        out.push(outcome);
    }
    Ok(out)
}
