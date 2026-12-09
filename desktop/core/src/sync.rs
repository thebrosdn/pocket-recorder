//! Sync with the PocketRecorder sync server (desktop/sync-worker): a Cloudflare
//! Worker in front of an R2 bucket.
//!
//! Each row the user would miss on another PC becomes a document: a subject
//! (category), page, finished recording, the transcript of a recording
//! (segments), a todo (task) or a practice question. The server numbers every
//! change, so a PC asks for "everything after revision N", then sends what it
//! changed itself.
//!
//! `sync_state` remembers the hash of each document as it was when this PC last
//! sent or got it. A document changed here when its hash differs from that, and
//! that decides conflicts: if both PCs changed the same document, this PC's
//! version wins and the other PC's version of a page is kept as a copy.
//!
//! Audio goes through the same bucket and is deleted there after 30 days, so a
//! recording synced later has its notes and transcript but no audio.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::db::{get_setting, set_setting};
use crate::{new_id, now_ms, Library};

/// Upserts are applied in this order, deletes in the reverse.
const KINDS: [&str; 6] = ["category", "recording", "page", "segments", "task", "question"];
const PUSH_BATCH: usize = 200;
const DELETED: &str = "deleted";
const DAY_MS: i64 = 86_400_000;
/// Audio stays on the server for 30 days. Upload only what will still be
/// useful there, and stop asking for audio that has surely expired.
const AUDIO_UPLOAD_DAYS: i64 = 28;
const AUDIO_DOWNLOAD_DAYS: i64 = 30;

pub const KEY_URL: &str = "sync.url";
const KEY_TOKEN: &str = "sync.token";
const KEY_EMAIL: &str = "sync.email";
const KEY_USER: &str = "sync.userId";
const KEY_EXPIRES: &str = "sync.expiresAt";
const KEY_REV: &str = "sync.rev";
const KEY_LAST_AT: &str = "sync.lastAt";
const KEY_LAST_ERROR: &str = "sync.lastError";

/// One sync at a time, whether from the timer or the Sync now button.
static SYNC_LOCK: Mutex<()> = Mutex::new(());
static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub signed_in: bool,
    pub email: Option<String>,
    pub url: Option<String>,
    pub last_at: Option<i64>,
    pub last_error: Option<String>,
    pub running: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub pulled: usize,
    pub pushed: usize,
    pub conflicts: usize,
    pub audio_up: usize,
    pub audio_down: usize,
    /// Pages whose contents, recording, transcript, todos or questions came in
    /// from another PC, so an open page can reload.
    pub changed_pages: Vec<String>,
}

pub fn status(conn: &Connection) -> Result<SyncStatus> {
    let token = get_setting(conn, KEY_TOKEN)?.filter(|t| !t.is_empty());
    Ok(SyncStatus {
        signed_in: token.is_some(),
        email: get_setting(conn, KEY_EMAIL)?,
        url: get_setting(conn, KEY_URL)?.filter(|u| !u.is_empty()),
        last_at: get_setting(conn, KEY_LAST_AT)?.and_then(|v| v.parse().ok()),
        last_error: get_setting(conn, KEY_LAST_ERROR)?.filter(|e| !e.is_empty()),
        running: RUNNING.load(Ordering::Relaxed),
    })
}

pub fn is_signed_in(conn: &Connection) -> bool {
    get_setting(conn, KEY_TOKEN).ok().flatten().is_some_and(|t| !t.is_empty())
}

// ---------------------------------------------------------------- account

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionResponse {
    token: String,
    user_id: String,
    email: Option<String>,
    expires_at: i64,
}

fn normalize_url(url: &str) -> Result<String> {
    let mut url = url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        bail!("Enter the sync server address.");
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        url = format!("https://{url}");
    }
    Ok(url)
}

/// Signs in, or creates the account when `signup` is set (which needs the
/// server's sign-up code).
pub fn login(lib: &Library, url: &str, email: &str, password: &str, code: Option<&str>, signup: bool) -> Result<SyncStatus> {
    let url = normalize_url(url)?;
    let body = json!({ "email": email.trim(), "password": password, "code": code.unwrap_or("") });
    let path = if signup { "/signup" } else { "/login" };
    let s: SessionResponse = read_json(http()?.post(format!("{url}{path}")).json(&body).send())?;

    let conn = lib.connect()?;
    // Another account's documents are not this one's: start over.
    if get_setting(&conn, KEY_USER)?.as_deref() != Some(s.user_id.as_str()) {
        conn.execute("DELETE FROM sync_state", [])?;
        set_setting(&conn, KEY_REV, "0")?;
    }
    set_setting(&conn, KEY_URL, &url)?;
    set_setting(&conn, KEY_TOKEN, &s.token)?;
    set_setting(&conn, KEY_USER, &s.user_id)?;
    set_setting(&conn, KEY_EMAIL, s.email.as_deref().unwrap_or(email.trim()))?;
    set_setting(&conn, KEY_EXPIRES, &s.expires_at.to_string())?;
    set_setting(&conn, KEY_LAST_ERROR, "")?;
    status(&conn)
}

/// Signs out of this PC. Notes stay here, and signing in again to the same
/// account carries on where it left off.
pub fn logout(lib: &Library) -> Result<SyncStatus> {
    let conn = lib.connect()?;
    set_setting(&conn, KEY_TOKEN, "")?;
    set_setting(&conn, KEY_LAST_ERROR, "")?;
    status(&conn)
}

// ---------------------------------------------------------------- http

fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("PocketRecorder/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// An error the server sent back, with its message.
#[derive(Debug)]
struct ServerError {
    status: u16,
    message: String,
}
impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ServerError {}

fn check(r: reqwest::Result<reqwest::blocking::Response>) -> Result<reqwest::blocking::Response> {
    let r = r.map_err(|e| anyhow!("Could not reach the sync server: {e}"))?;
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status().as_u16();
    let text = r.text().unwrap_or_default();
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .unwrap_or_else(|| format!("The sync server answered {status}."));
    Err(ServerError { status, message }.into())
}

fn read_json<T: serde::de::DeserializeOwned>(r: reqwest::Result<reqwest::blocking::Response>) -> Result<T> {
    Ok(check(r)?.json()?)
}

fn server_status(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<ServerError>().map(|s| s.status)
}

struct Client {
    http: reqwest::blocking::Client,
    url: String,
    token: String,
}

impl Client {
    fn get(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.http.get(format!("{}{path}", self.url)).bearer_auth(&self.token)
    }
    fn post(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.http.post(format!("{}{path}", self.url)).bearer_auth(&self.token)
    }
}

// ---------------------------------------------------------------- sync

/// Runs one full sync, unless this PC isn't signed in (then None).
pub fn sync_once(lib: &Library) -> Result<Option<SyncReport>> {
    let _guard = SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let conn = lib.connect()?;
    let token = get_setting(&conn, KEY_TOKEN)?.unwrap_or_default();
    let url = get_setting(&conn, KEY_URL)?.unwrap_or_default();
    if token.is_empty() || url.is_empty() {
        return Ok(None);
    }
    RUNNING.store(true, Ordering::Relaxed);
    let mut client = Client { http: http()?, url, token };
    let result = run(lib, &conn, &mut client);
    RUNNING.store(false, Ordering::Relaxed);
    match result {
        Ok(report) => {
            set_setting(&conn, KEY_LAST_AT, &now_ms().to_string())?;
            set_setting(&conn, KEY_LAST_ERROR, "")?;
            Ok(Some(report))
        }
        Err(e) => {
            if server_status(&e) == Some(401) {
                set_setting(&conn, KEY_TOKEN, "")?;
                set_setting(&conn, KEY_LAST_ERROR, "Your sign-in has expired. Sign in again.")?;
            } else {
                set_setting(&conn, KEY_LAST_ERROR, &format!("{e:#}"))?;
            }
            Err(e)
        }
    }
}

fn run(lib: &Library, conn: &Connection, client: &mut Client) -> Result<SyncReport> {
    refresh_token(conn, client)?;
    let mut report = SyncReport::default();
    pull(lib, conn, client, &mut report).context("getting changes")?;
    push(conn, client, &mut report).context("sending changes")?;
    upload_audio(lib, conn, client, &mut report).context("uploading audio")?;
    download_audio(lib, conn, client, &mut report).context("downloading audio")?;
    Ok(report)
}

/// Tokens last a year; renew them in their last month.
fn refresh_token(conn: &Connection, client: &mut Client) -> Result<()> {
    let expires: i64 = get_setting(conn, KEY_EXPIRES)?.and_then(|v| v.parse().ok()).unwrap_or(0);
    if expires - now_ms() > 30 * DAY_MS {
        return Ok(());
    }
    let s: SessionResponse = read_json(client.post("/refresh").send())?;
    set_setting(conn, KEY_TOKEN, &s.token)?;
    set_setting(conn, KEY_EXPIRES, &s.expires_at.to_string())?;
    client.token = s.token;
    Ok(())
}

#[derive(Deserialize)]
struct Changes {
    rev: i64,
    more: bool,
    docs: Vec<RemoteDoc>,
}

#[derive(Deserialize)]
struct RemoteDoc {
    kind: String,
    id: String,
    deleted: bool,
    data: Option<Value>,
}

/// Documents skipped in this sync because they would clash with this PC's
/// library (the same audio file imported on both PCs before they synced).
#[derive(Default)]
struct Skips {
    recordings: HashSet<String>,
    pages: HashSet<String>,
}

fn pull(lib: &Library, conn: &Connection, client: &Client, report: &mut SyncReport) -> Result<()> {
    let mut skips = Skips::default();
    let mut changed_pages = HashSet::new();
    loop {
        let since: i64 = get_setting(conn, KEY_REV)?.and_then(|v| v.parse().ok()).unwrap_or(0);
        let changes: Changes = read_json(client.get(&format!("/changes?since={since}")).send())?;
        let mut docs = changes.docs;
        let order = |k: &str| KINDS.iter().position(|x| *x == k).unwrap_or(usize::MAX);
        // Upserts parents first, then deletes children first.
        docs.sort_by_key(|d| if d.deleted { (1, usize::MAX - order(&d.kind)) } else { (0, order(&d.kind)) });

        // Rows can arrive before the rows they point to (a subpage before its
        // parent), so foreign keys are checked by hand, not by SQLite.
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        let applied = (|| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            for d in &docs {
                if !KINDS.contains(&d.kind.as_str()) {
                    continue;
                }
                match pull_one(lib, &tx, d, &mut skips, report) {
                    Ok(true) => {
                        report.pulled += 1;
                        if let Some(p) = page_of(&tx, &d.kind, &d.id, d.data.as_ref())? {
                            changed_pages.insert(p);
                        }
                    }
                    Ok(false) => {}
                    Err(e) => log::warn!("sync: skipped {}/{}: {e:#}", d.kind, d.id),
                }
            }
            set_setting(&tx, KEY_REV, &changes.rev.to_string())?;
            tx.commit()?;
            Ok(())
        })();
        conn.pragma_update(None, "foreign_keys", "ON")?;
        applied?;
        if !changes.more {
            break;
        }
    }
    report.changed_pages = changed_pages.into_iter().collect();
    Ok(())
}

/// Applies one change from the server. True when this PC's library changed.
fn pull_one(lib: &Library, conn: &Connection, d: &RemoteDoc, skips: &mut Skips, report: &mut SyncReport) -> Result<bool> {
    let local = read_one(conn, &d.kind, &d.id)?;
    let local_hash = local.as_ref().map(doc_hash);
    let synced = get_state(conn, &d.kind, &d.id)?;
    let unchanged_here = local_hash.is_some() && local_hash == synced;

    let data = match (&d.data, d.deleted) {
        (Some(data), false) => data,
        _ => {
            // Deleted on the other PC. Keep it if it changed here since: it
            // will be sent back.
            if local.is_none() {
                set_state(conn, &d.kind, &d.id, DELETED)?;
                return Ok(false);
            }
            if !unchanged_here {
                report.conflicts += 1;
                return Ok(false);
            }
            delete_doc(lib, conn, &d.kind, &d.id)?;
            set_state(conn, &d.kind, &d.id, DELETED)?;
            return Ok(true);
        }
    };

    if skipped(&d.kind, &d.id, data, skips) {
        return Ok(false);
    }
    let remote_hash = doc_hash(data);
    if local_hash.as_deref() == Some(remote_hash.as_str()) {
        set_state(conn, &d.kind, &d.id, &remote_hash)?;
        return Ok(false);
    }
    // Changed on both PCs: this one wins and is sent back. Keep the other
    // PC's version of a page as a copy, so no writing is lost.
    if local.is_some() && !unchanged_here {
        report.conflicts += 1;
        if d.kind == "page" {
            keep_conflicting_page(conn, data)?;
        }
        return Ok(false);
    }
    // New here, unchanged here since the last sync, or deleted here but
    // edited there (then it comes back).
    if d.kind == "recording" {
        if let Some(page) = recording_clash(conn, &d.id, data)? {
            skips.recordings.insert(d.id.clone());
            skips.pages.insert(page);
            return Ok(false);
        }
    }
    apply_doc(conn, &d.kind, &d.id, data)?;
    // Hash what was stored, which drops columns this version doesn't have.
    let stored = read_one(conn, &d.kind, &d.id)?.map(|v| doc_hash(&v)).unwrap_or(remote_hash);
    set_state(conn, &d.kind, &d.id, &stored)?;
    Ok(true)
}

fn skipped(kind: &str, id: &str, data: &Value, skips: &Skips) -> bool {
    let field = |k: &str| data.get(k).and_then(|v| v.as_str()).unwrap_or("");
    match kind {
        "page" => skips.pages.contains(id),
        "segments" => skips.recordings.contains(id),
        "task" | "question" => skips.recordings.contains(field("recording_id")) || skips.pages.contains(field("page_id")),
        _ => false,
    }
}

/// The page a document belongs to, for reloading it on screen.
fn page_of(conn: &Connection, kind: &str, id: &str, data: Option<&Value>) -> Result<Option<String>> {
    let field = |k: &str| data.and_then(|d| d.get(k)).and_then(|v| v.as_str()).map(str::to_string);
    Ok(match kind {
        "page" => Some(id.to_string()),
        "recording" | "task" | "question" => field("page_id"),
        "segments" => conn
            .query_row("SELECT page_id FROM recordings WHERE id = ?1", [id], |r| r.get(0))
            .optional()?,
        _ => None,
    })
}

/// The same audio, imported separately on both PCs before they synced: keep
/// this PC's copy. Returns the other PC's page for the recording.
fn recording_clash(conn: &Connection, id: &str, data: &Value) -> Result<Option<String>> {
    let hash = data.get("hash").and_then(|v| v.as_str()).unwrap_or("");
    let clash: Option<String> = conn
        .query_row("SELECT id FROM recordings WHERE hash = ?1 AND id != ?2", params![hash, id], |r| r.get(0))
        .optional()?;
    Ok(clash.map(|_| data.get("page_id").and_then(|v| v.as_str()).unwrap_or("").to_string()))
}

fn keep_conflicting_page(conn: &Connection, data: &Value) -> Result<()> {
    let mut copy = data.as_object().cloned().unwrap_or_default();
    let title = copy.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let title = if title.is_empty() { "Untitled".to_string() } else { title };
    copy.insert("title".into(), json!(format!("{title} (other PC's version)")));
    // A copy of a recording's page is a plain note page.
    copy.insert("kind".into(), json!("note"));
    copy.insert("suggested_category_id".into(), Value::Null);
    let now = now_ms();
    copy.insert("created_at".into(), json!(now));
    copy.insert("updated_at".into(), json!(now));
    apply_doc(conn, "page", &new_id(), &Value::Object(copy))
}

fn push(conn: &Connection, client: &Client, report: &mut SyncReport) -> Result<()> {
    let mut out: Vec<(Value, String)> = vec![]; // (change, hash to remember)
    let state = all_state(conn)?;
    for kind in KINDS {
        for (id, data) in read_docs(conn, kind, eligible(kind), &[])? {
            let h = doc_hash(&data);
            if state.get(&(kind.to_string(), id.clone())) != Some(&h) {
                out.push((json!({ "kind": kind, "id": id, "deleted": false, "data": data }), h));
            }
        }
    }
    // Gone from this PC since the last sync. A row that only stopped being
    // eligible (a recording being redone) is still here and is not deleted.
    for ((kind, id), h) in &state {
        if h != DELETED && KINDS.contains(&kind.as_str()) && !exists(conn, kind, id)? {
            out.push((json!({ "kind": kind, "id": id, "deleted": true }), DELETED.to_string()));
        }
    }
    for batch in out.chunks(PUSH_BATCH) {
        let docs: Vec<&Value> = batch.iter().map(|(d, _)| d).collect();
        check(client.post("/push").json(&json!({ "docs": docs })).send())?;
        let tx = conn.unchecked_transaction()?;
        for (d, h) in batch {
            set_state(&tx, d["kind"].as_str().unwrap_or(""), d["id"].as_str().unwrap_or(""), h)?;
        }
        tx.commit()?;
        report.pushed += batch.len();
    }
    Ok(())
}

// ---------------------------------------------------------------- audio

fn audio_candidates(conn: &Connection, days: i64) -> Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT hash, file_path FROM recordings WHERE status = 'ready' AND imported_at > ?1 ORDER BY imported_at DESC",
    )?;
    let rows = stmt.query_map([now_ms() - days * DAY_MS], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn upload_audio(lib: &Library, conn: &Connection, client: &Client, report: &mut SyncReport) -> Result<()> {
    for (hash, rel) in audio_candidates(conn, AUDIO_UPLOAD_DAYS)? {
        if !is_sha256(&hash) || get_state(conn, "audio", &hash)?.is_some() {
            continue;
        }
        let path = lib.resolve(&rel);
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let head = client.http.head(format!("{}/audio/{hash}", client.url)).bearer_auth(&client.token).send()?;
        if !head.status().is_success() {
            let file = std::fs::File::open(&path)?;
            let body = reqwest::blocking::Body::sized(file, meta.len());
            let put = client
                .http
                .put(format!("{}/audio/{hash}", client.url))
                .bearer_auth(&client.token)
                .timeout(Duration::from_secs(30 * 60))
                .body(body)
                .send();
            match check(put) {
                Ok(_) => report.audio_up += 1,
                // Too large for the server: notes still sync.
                Err(e) if server_status(&e) == Some(413) => log::warn!("sync: {rel} not uploaded: {e:#}"),
                Err(e) => return Err(e),
            }
        }
        set_state(conn, "audio", &hash, "uploaded")?;
    }
    Ok(())
}

fn download_audio(lib: &Library, conn: &Connection, client: &Client, report: &mut SyncReport) -> Result<()> {
    for (hash, rel) in audio_candidates(conn, AUDIO_DOWNLOAD_DAYS)? {
        let path = lib.resolve(&rel);
        if !is_sha256(&hash) || path.exists() {
            continue;
        }
        let resp = client.get(&format!("/audio/{hash}")).timeout(Duration::from_secs(30 * 60)).send();
        match check(resp) {
            Ok(mut r) => {
                save_verified(&mut r, &path, &hash).with_context(|| format!("saving {rel}"))?;
                // It came from the server, so there's no need to send it back.
                set_state(conn, "audio", &hash, "downloaded")?;
                report.audio_down += 1;
            }
            // Not uploaded yet, or already expired.
            Err(e) if server_status(&e) == Some(404) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn save_verified(r: &mut reqwest::blocking::Response, path: &Path, hash: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("part");
    {
        let mut f = std::fs::File::create(&tmp)?;
        r.copy_to(&mut f)?;
        f.flush()?;
    }
    if crate::import::hash_file(&tmp)? != hash {
        let _ = std::fs::remove_file(&tmp);
        bail!("the downloaded audio is damaged");
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------------------------------------------------------- rows <-> documents

fn table(kind: &str) -> &'static str {
    match kind {
        "category" => "categories",
        "page" => "pages",
        "recording" | "segments" => "recordings",
        "task" => "tasks",
        _ => "questions",
    }
}

/// Which rows of a kind are worth having on another PC. Recordings only once
/// they're finished; the other PC doesn't redo the work.
fn eligible(kind: &str) -> &'static str {
    match kind {
        "page" => "kind = 'note' OR id IN (SELECT page_id FROM recordings WHERE status = 'ready')",
        "recording" | "segments" => "status = 'ready'",
        "task" | "question" => "recording_id IS NULL OR recording_id IN (SELECT id FROM recordings WHERE status = 'ready')",
        _ => "1",
    }
}

fn read_one(conn: &Connection, kind: &str, id: &str) -> Result<Option<Value>> {
    Ok(read_docs(conn, kind, "id = ?1", &[&id])?.into_iter().next().map(|(_, v)| v))
}

fn exists(conn: &Connection, kind: &str, id: &str) -> Result<bool> {
    let sql = format!("SELECT 1 FROM {} WHERE id = ?1", table(kind));
    Ok(conn.query_row(&sql, [id], |_| Ok(())).optional()?.is_some())
}

/// Rows of a kind matching `cond`, as (id, data) with every column but id.
/// A transcript (segments) is one document per recording.
fn read_docs(conn: &Connection, kind: &str, cond: &str, p: &[&dyn rusqlite::ToSql]) -> Result<Vec<(String, Value)>> {
    if kind == "segments" {
        let ids: Vec<String> = {
            let mut stmt = conn.prepare(&format!("SELECT id FROM recordings WHERE {cond}"))?;
            let rows = stmt.query_map(p, |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut stmt =
            conn.prepare("SELECT start_ms, end_ms, text, edited FROM segments WHERE recording_id = ?1 ORDER BY start_ms, id")?;
        let mut out = vec![];
        for id in ids {
            let segs = stmt
                .query_map([&id], |r| {
                    Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?]))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            // No transcript is no document, so a recording that just arrived
            // doesn't count as having its own, conflicting one.
            if !segs.is_empty() {
                out.push((id, Value::Array(segs)));
            }
        }
        return Ok(out);
    }
    let mut stmt = conn.prepare(&format!("SELECT * FROM {} WHERE {cond}", table(kind)))?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map(p, |r| {
        let mut id = String::new();
        let mut m = Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = to_json(r.get_ref(i)?);
            if name == "id" {
                id = v.as_str().unwrap_or_default().to_string();
            } else {
                m.insert(name.clone(), v);
            }
        }
        Ok((id, Value::Object(m)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn to_json(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => json!(hex::encode(b)),
    }
}

fn to_sql(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SqlValue::Integer(i),
            None => SqlValue::Real(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

fn columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn apply_doc(conn: &Connection, kind: &str, id: &str, data: &Value) -> Result<()> {
    if kind == "segments" {
        conn.execute("DELETE FROM segments WHERE recording_id = ?1", [id])?;
        let mut stmt =
            conn.prepare("INSERT INTO segments(recording_id, start_ms, end_ms, text, edited) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for s in data.as_array().map(Vec::as_slice).unwrap_or_default() {
            stmt.execute(params![
                id,
                s[0].as_i64().unwrap_or(0),
                s[1].as_i64().unwrap_or(0),
                s[2].as_str().unwrap_or(""),
                s[3].as_i64().unwrap_or(0)
            ])?;
        }
        return Ok(());
    }
    let obj = data.as_object().ok_or_else(|| anyhow!("not an object"))?;
    if kind == "category" {
        merge_same_named_category(conn, id, obj.get("name").and_then(|v| v.as_str()).unwrap_or(""))?;
    }
    let t = table(kind);
    let known = columns(conn, t)?;
    let cols: Vec<&String> = obj.keys().filter(|k| *k != "id" && known.contains(*k)).collect();
    let mut sql = format!("INSERT INTO {t} (id");
    for c in &cols {
        sql += &format!(", \"{c}\"");
    }
    sql += ") VALUES (?1";
    for i in 0..cols.len() {
        sql += &format!(", ?{}", i + 2);
    }
    sql += ") ON CONFLICT(id) DO ";
    if cols.is_empty() {
        sql += "NOTHING";
    } else {
        // Never INSERT OR REPLACE: that deletes the row first, and the delete
        // cascades to everything that points at it.
        sql += "UPDATE SET ";
        sql += &cols.iter().map(|c| format!("\"{c}\" = excluded.\"{c}\"")).collect::<Vec<_>>().join(", ");
    }
    let mut values = vec![SqlValue::Text(id.to_string())];
    values.extend(cols.iter().map(|c| to_sql(&obj[*c])));
    conn.execute(&sql, rusqlite::params_from_iter(values))?;
    Ok(())
}

/// Both PCs made a subject with the same name before they synced. Names are
/// unique, so move this PC's pages to the incoming one and drop the old one.
fn merge_same_named_category(conn: &Connection, id: &str, name: &str) -> Result<()> {
    let old: Option<String> = conn
        .query_row("SELECT id FROM categories WHERE name = ?1 AND id != ?2", params![name, id], |r| r.get(0))
        .optional()?;
    if let Some(old) = old {
        conn.execute("UPDATE pages SET category_id = ?1 WHERE category_id = ?2", params![id, old])?;
        conn.execute("UPDATE pages SET suggested_category_id = ?1 WHERE suggested_category_id = ?2", params![id, old])?;
        conn.execute("DELETE FROM categories WHERE id = ?1", [&old])?;
    }
    Ok(())
}

/// Deletes one row. Foreign keys are off while pulling, so what SQLite would
/// do on delete is done here; children arrive as deletes of their own.
fn delete_doc(lib: &Library, conn: &Connection, kind: &str, id: &str) -> Result<()> {
    match kind {
        "segments" => {
            conn.execute("DELETE FROM segments WHERE recording_id = ?1", [id])?;
        }
        "category" => {
            conn.execute("UPDATE pages SET category_id = NULL WHERE category_id = ?1", [id])?;
            conn.execute("UPDATE pages SET suggested_category_id = NULL WHERE suggested_category_id = ?1", [id])?;
            conn.execute("DELETE FROM categories WHERE id = ?1", [id])?;
        }
        "page" => {
            conn.execute("UPDATE pages SET parent_id = NULL WHERE parent_id = ?1", [id])?;
            conn.execute("DELETE FROM pages WHERE id = ?1", [id])?;
        }
        "recording" => {
            let rel: Option<String> =
                conn.query_row("SELECT file_path FROM recordings WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            conn.execute("DELETE FROM segments WHERE recording_id = ?1", [id])?;
            conn.execute("DELETE FROM jobs WHERE recording_id = ?1", [id])?;
            conn.execute("DELETE FROM recordings WHERE id = ?1", [id])?;
            if let Some(rel) = rel {
                let _ = std::fs::remove_file(lib.resolve(&rel));
            }
        }
        _ => {
            conn.execute(&format!("DELETE FROM {} WHERE id = ?1", table(kind)), [id])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- state

fn get_state(conn: &Connection, kind: &str, id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT hash FROM sync_state WHERE kind = ?1 AND id = ?2", params![kind, id], |r| r.get(0))
        .optional()?)
}

fn set_state(conn: &Connection, kind: &str, id: &str, hash: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_state(kind, id, hash) VALUES (?1, ?2, ?3)
         ON CONFLICT(kind, id) DO UPDATE SET hash = excluded.hash",
        params![kind, id, hash],
    )?;
    Ok(())
}

fn all_state(conn: &Connection) -> Result<HashMap<(String, String), String>> {
    let mut stmt = conn.prepare("SELECT kind, id, hash FROM sync_state WHERE kind != 'audio'")?;
    let rows = stmt.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// SHA-256 of the document as JSON with sorted keys, so the same contents
/// always hash the same.
fn doc_hash(v: &Value) -> String {
    let mut s = String::new();
    canonical(v, &mut s);
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn lib() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        (dir, lib)
    }

    fn all_docs(conn: &Connection) -> Vec<(String, String, Value)> {
        let mut out = vec![];
        for kind in KINDS {
            for (id, v) in read_docs(conn, kind, eligible(kind), &[]).unwrap() {
                out.push((kind.to_string(), id, v));
            }
        }
        out
    }

    /// Copies every document from one library to another the way a pull does.
    fn copy_all(from: &Library, to: &Library) {
        let a = from.connect().unwrap();
        let b = to.connect().unwrap();
        b.pragma_update(None, "foreign_keys", "OFF").unwrap();
        let mut report = SyncReport::default();
        let mut skips = Skips::default();
        for (kind, id, data) in all_docs(&a) {
            let d = RemoteDoc { kind, id, deleted: false, data: Some(data) };
            pull_one(to, &b, &d, &mut skips, &mut report).unwrap();
        }
        b.pragma_update(None, "foreign_keys", "ON").unwrap();
    }

    #[test]
    fn hash_ignores_key_order() {
        let a: Value = serde_json::from_str(r#"{"b":1,"a":{"y":[1,2],"x":null}}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":{"x":null,"y":[1,2]},"b":1}"#).unwrap();
        assert_eq!(doc_hash(&a), doc_hash(&b));
    }

    #[test]
    fn documents_round_trip_between_libraries() {
        let (_d1, one) = lib();
        let (_d2, two) = lib();
        let c = one.connect().unwrap();
        let cat = db::create_category(&c, "Physics").unwrap();
        let page = db::create_page(&c, "Forces", "note", None).unwrap();
        db::update_page_content(&c, &page.id, "[{\"type\":\"paragraph\"}]", true).unwrap();
        db::set_page_category(&c, &page.id, Some(&cat.id)).unwrap();
        db::add_task(&c, Some(&page.id), None, "Revise Newton's laws").unwrap();

        copy_all(&one, &two);
        let c2 = two.connect().unwrap();
        let docs1 = all_docs(&c);
        let docs2 = all_docs(&c2);
        assert_eq!(docs1.len(), 3);
        assert_eq!(
            docs1.iter().map(|(k, i, v)| (k, i, doc_hash(v))).collect::<Vec<_>>(),
            docs2.iter().map(|(k, i, v)| (k, i, doc_hash(v))).collect::<Vec<_>>()
        );
        // Unchanged since the pull, so nothing to send back.
        for (k, i, v) in docs2 {
            assert_eq!(get_state(&c2, &k, &i).unwrap(), Some(doc_hash(&v)));
        }
    }

    #[test]
    fn conflicting_page_edit_keeps_both_versions() {
        let (_d1, one) = lib();
        let (_d2, two) = lib();
        let c = one.connect().unwrap();
        let page = db::create_page(&c, "Essay", "note", None).unwrap();
        copy_all(&one, &two);

        db::update_page_content(&c, &page.id, "\"from one\"", true).unwrap();
        let c2 = two.connect().unwrap();
        db::update_page_content(&c2, &page.id, "\"from two\"", true).unwrap();
        copy_all(&one, &two);

        assert_eq!(db::get_page(&c2, &page.id).unwrap().content.as_deref(), Some("\"from two\""));
        let titles: Vec<String> = db::list_pages(&c2).unwrap().into_iter().map(|p| p.title).collect();
        assert!(titles.contains(&"Essay (other PC's version)".to_string()), "{titles:?}");
    }

    #[test]
    fn remote_delete_applies_only_when_unchanged_here() {
        let (_d, l) = lib();
        let c = l.connect().unwrap();
        let page = db::create_page(&c, "Old", "note", None).unwrap();
        let data = read_one(&c, "page", &page.id).unwrap().unwrap();
        set_state(&c, "page", &page.id, &doc_hash(&data)).unwrap();
        let del = RemoteDoc { kind: "page".into(), id: page.id.clone(), deleted: true, data: None };
        let mut r = SyncReport::default();

        db::update_page_title(&c, &page.id, "Edited here").unwrap();
        assert!(!pull_one(&l, &c, &del, &mut Skips::default(), &mut r).unwrap());
        assert!(exists(&c, "page", &page.id).unwrap());

        let data = read_one(&c, "page", &page.id).unwrap().unwrap();
        set_state(&c, "page", &page.id, &doc_hash(&data)).unwrap();
        assert!(pull_one(&l, &c, &del, &mut Skips::default(), &mut r).unwrap());
        assert!(!exists(&c, "page", &page.id).unwrap());
    }

    #[test]
    fn same_named_subjects_merge() {
        let (_d1, one) = lib();
        let (_d2, two) = lib();
        let c = one.connect().unwrap();
        db::create_category(&c, "Maths").unwrap();
        let c2 = two.connect().unwrap();
        let mine = db::create_category(&c2, "maths").unwrap();
        let page = db::create_page(&c2, "Algebra", "note", None).unwrap();
        db::set_page_category(&c2, &page.id, Some(&mine.id)).unwrap();

        copy_all(&one, &two);
        let cats = db::list_categories(&c2).unwrap();
        assert_eq!(cats.len(), 1);
        assert_eq!(db::get_page(&c2, &page.id).unwrap().category_id, Some(cats[0].id.clone()));
    }
}
