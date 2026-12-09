//! SQLite schema and queries. Every thread opens its own connection; WAL mode
//! lets the background worker write while the UI reads.

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::{new_id, now_ms};

const SCHEMA_VERSION: i64 = 3;

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pages (
  id         TEXT PRIMARY KEY,
  title      TEXT NOT NULL DEFAULT '',
  icon       TEXT,
  parent_id  TEXT REFERENCES pages(id) ON DELETE SET NULL,
  kind       TEXT NOT NULL DEFAULT 'note',      -- note | recording
  content    TEXT,                               -- BlockNote document JSON
  edited     INTEGER NOT NULL DEFAULT 0,         -- 1 once the user changed the notes
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS recordings (
  id           TEXT PRIMARY KEY,
  page_id      TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  source_name  TEXT NOT NULL,                    -- REC0007.WAV, memo.m4a
  source_size  INTEGER NOT NULL DEFAULT 0,
  source_kind  TEXT NOT NULL DEFAULT 'file',     -- file | card | wifi
  file_path    TEXT NOT NULL,                    -- relative to the library root
  hash         TEXT NOT NULL UNIQUE,
  duration_ms  INTEGER,
  recorded_at  INTEGER,
  imported_at  INTEGER NOT NULL,
  status       TEXT NOT NULL DEFAULT 'queued',   -- queued | transcribing | generating | ready | error
  progress     INTEGER NOT NULL DEFAULT 0,
  error        TEXT,
  recipe       TEXT,                             -- chosen recipe id, NULL = auto
  language     TEXT,
  notes_json   TEXT,                             -- last LLM output
  summary      TEXT,
  tags         TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX IF NOT EXISTS recordings_page ON recordings(page_id);

CREATE TABLE IF NOT EXISTS segments (
  id           INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  start_ms     INTEGER NOT NULL,
  end_ms       INTEGER NOT NULL,
  text         TEXT NOT NULL,
  edited       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS segments_recording ON segments(recording_id, start_ms);

CREATE TABLE IF NOT EXISTS tasks (
  id           TEXT PRIMARY KEY,
  page_id      TEXT REFERENCES pages(id) ON DELETE CASCADE,
  recording_id TEXT REFERENCES recordings(id) ON DELETE CASCADE,
  text         TEXT NOT NULL,
  done         INTEGER NOT NULL DEFAULT 0,
  due          TEXT,
  owner        TEXT,
  at_ms        INTEGER,
  generated    INTEGER NOT NULL DEFAULT 0,
  position     INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS tasks_page ON tasks(page_id);

CREATE TABLE IF NOT EXISTS questions (
  id           TEXT PRIMARY KEY,
  page_id      TEXT REFERENCES pages(id) ON DELETE CASCADE,
  recording_id TEXT REFERENCES recordings(id) ON DELETE CASCADE,
  kind         TEXT NOT NULL,                    -- mcq | short | explain | flashcard
  prompt       TEXT NOT NULL,
  choices      TEXT NOT NULL DEFAULT '[]',
  answer       TEXT NOT NULL DEFAULT '',
  at_ms        INTEGER,
  generated    INTEGER NOT NULL DEFAULT 0,
  position     INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS questions_page ON questions(page_id);

CREATE TABLE IF NOT EXISTS jobs (
  id           INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  kind         TEXT NOT NULL,                    -- transcribe | generate
  status       TEXT NOT NULL DEFAULT 'pending',  -- pending | running | done | error
  attempts     INTEGER NOT NULL DEFAULT 0,
  error        TEXT,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS jobs_status ON jobs(status, id);
"#;

/// Subjects (categories) for pages. A page has the subject the user chose and,
/// until they answer, the one the AI suggested.
const SCHEMA_V2: &str = r#"
CREATE TABLE IF NOT EXISTS categories (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL UNIQUE COLLATE NOCASE,
  position   INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
ALTER TABLE pages ADD COLUMN category_id TEXT REFERENCES categories(id) ON DELETE SET NULL;
ALTER TABLE pages ADD COLUMN suggested_category_id TEXT REFERENCES categories(id) ON DELETE SET NULL;
"#;

/// What this PC last sent to or got from the sync server, per document: the
/// hash of its contents then, or "deleted". See sync.rs.
const SCHEMA_V3: &str = r#"
CREATE TABLE IF NOT EXISTS sync_state (
  kind TEXT NOT NULL,
  id   TEXT NOT NULL,
  hash TEXT NOT NULL,
  PRIMARY KEY (kind, id)
);
"#;

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
    }
    if version < 2 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V2} PRAGMA user_version = 2; COMMIT;"))?;
    }
    if version < 3 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V3} PRAGMA user_version = 3; COMMIT;"))?;
    }
    if version != SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- settings

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn all_settings(conn: &Connection) -> Result<serde_json::Map<String, serde_json::Value>> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut map = serde_json::Map::new();
    for row in rows {
        let (k, v) = row?;
        map.insert(k, serde_json::Value::String(v));
    }
    Ok(map)
}

// ---------------------------------------------------------------- pages

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub parent_id: Option<String>,
    pub kind: String,
    pub content: Option<String>,
    pub edited: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub category_id: Option<String>,
    pub suggested_category_id: Option<String>,
}

const PAGE_COLS: &str =
    "id, title, icon, parent_id, kind, content, edited, created_at, updated_at, category_id, suggested_category_id";

fn page_from_row(r: &Row) -> rusqlite::Result<Page> {
    Ok(Page {
        id: r.get(0)?,
        title: r.get(1)?,
        icon: r.get(2)?,
        parent_id: r.get(3)?,
        kind: r.get(4)?,
        content: r.get(5)?,
        edited: r.get::<_, i64>(6)? != 0,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        category_id: r.get(9)?,
        suggested_category_id: r.get(10)?,
    })
}

pub fn create_page(conn: &Connection, title: &str, kind: &str, parent_id: Option<&str>) -> Result<Page> {
    let now = now_ms();
    let id = new_id();
    conn.execute(
        "INSERT INTO pages(id, title, kind, parent_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, title, kind, parent_id, now],
    )?;
    get_page(conn, &id)
}

pub fn get_page(conn: &Connection, id: &str) -> Result<Page> {
    Ok(conn.query_row(&format!("SELECT {PAGE_COLS} FROM pages WHERE id = ?1"), [id], page_from_row)?)
}

/// Light listing for the sidebar: no content.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSummary {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub parent_id: Option<String>,
    pub updated_at: i64,
    pub kind: String,
    pub category_id: Option<String>,
    pub suggested_category_id: Option<String>,
}

/// Note pages, plus recording pages that have or are waiting on a subject.
pub fn list_pages(conn: &Connection) -> Result<Vec<PageSummary>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, icon, parent_id, updated_at, kind, category_id, suggested_category_id FROM pages
         WHERE kind = 'note' OR category_id IS NOT NULL OR suggested_category_id IS NOT NULL
         ORDER BY title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(PageSummary {
            id: r.get(0)?,
            title: r.get(1)?,
            icon: r.get(2)?,
            parent_id: r.get(3)?,
            updated_at: r.get(4)?,
            kind: r.get(5)?,
            category_id: r.get(6)?,
            suggested_category_id: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ---------------------------------------------------------------- categories

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: String,
    pub name: String,
    pub position: i64,
}

pub fn list_categories(conn: &Connection) -> Result<Vec<Category>> {
    let mut stmt = conn.prepare("SELECT id, name, position FROM categories ORDER BY position, name COLLATE NOCASE")?;
    let rows = stmt.query_map([], |r| Ok(Category { id: r.get(0)?, name: r.get(1)?, position: r.get(2)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn create_category(conn: &Connection, name: &str) -> Result<Category> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "A subject needs a name.");
    if let Some(c) = list_categories(conn)?.into_iter().find(|c| c.name.eq_ignore_ascii_case(name)) {
        return Ok(c);
    }
    let id = new_id();
    let position: i64 = conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM categories", [], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO categories(id, name, position, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, position, now_ms()],
    )?;
    Ok(Category { id, name: name.to_string(), position })
}

pub fn rename_category(conn: &Connection, id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "A subject needs a name.");
    conn.execute("UPDATE categories SET name = ?2 WHERE id = ?1", params![id, name])
        .map_err(|e| anyhow::anyhow!("could not rename the subject ({e}); is that name already used?"))?;
    Ok(())
}

/// Pages in a deleted subject become unsorted; nothing else is deleted.
pub fn delete_category(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE pages SET category_id = NULL WHERE category_id = ?1", [id])?;
    conn.execute("UPDATE pages SET suggested_category_id = NULL WHERE suggested_category_id = ?1", [id])?;
    conn.execute("DELETE FROM categories WHERE id = ?1", [id])?;
    Ok(())
}

/// The user's choice. Also answers any pending suggestion.
pub fn set_page_category(conn: &Connection, page_id: &str, category_id: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE pages SET category_id = ?2, suggested_category_id = NULL WHERE id = ?1",
        params![page_id, category_id],
    )?;
    Ok(())
}

pub fn dismiss_category_suggestion(conn: &Connection, page_id: &str) -> Result<()> {
    conn.execute("UPDATE pages SET suggested_category_id = NULL WHERE id = ?1", [page_id])?;
    Ok(())
}

/// Stores the AI's pick, only while the user has not chosen a subject.
pub fn suggest_page_category(conn: &Connection, page_id: &str, category_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE pages SET suggested_category_id = ?2 WHERE id = ?1 AND category_id IS NULL",
        params![page_id, category_id],
    )?;
    Ok(())
}

pub fn update_page_title(conn: &Connection, id: &str, title: &str) -> Result<()> {
    conn.execute("UPDATE pages SET title = ?2, updated_at = ?3 WHERE id = ?1", params![id, title, now_ms()])?;
    Ok(())
}

pub fn update_page_icon(conn: &Connection, id: &str, icon: Option<&str>) -> Result<()> {
    conn.execute("UPDATE pages SET icon = ?2, updated_at = ?3 WHERE id = ?1", params![id, icon, now_ms()])?;
    Ok(())
}

/// Saves the editor document. `by_user` marks the notes as edited so a
/// regenerate never silently replaces them.
pub fn update_page_content(conn: &Connection, id: &str, content: &str, by_user: bool) -> Result<()> {
    conn.execute(
        "UPDATE pages SET content = ?2, edited = CASE WHEN ?3 THEN 1 ELSE edited END, updated_at = ?4 WHERE id = ?1",
        params![id, content, by_user, now_ms()],
    )?;
    Ok(())
}

pub fn reset_page_content(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE pages SET content = NULL, edited = 0, updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
    Ok(())
}

pub fn delete_page(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM pages WHERE id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------- recordings

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub page_id: String,
    pub title: String,
    pub source_name: String,
    pub source_size: i64,
    pub source_kind: String,
    pub file_path: String,
    pub hash: String,
    pub duration_ms: Option<i64>,
    pub recorded_at: Option<i64>,
    pub imported_at: i64,
    pub status: String,
    pub progress: i64,
    pub error: Option<String>,
    pub recipe: Option<String>,
    pub language: Option<String>,
    pub notes_json: Option<String>,
    pub summary: Option<String>,
    pub tags: Vec<String>,
}

const REC_COLS: &str = "r.id, r.page_id, p.title, r.source_name, r.source_size, r.source_kind, r.file_path, r.hash,
  r.duration_ms, r.recorded_at, r.imported_at, r.status, r.progress, r.error, r.recipe, r.language,
  r.notes_json, r.summary, r.tags";

fn recording_from_row(r: &Row) -> rusqlite::Result<Recording> {
    let tags: String = r.get(18)?;
    Ok(Recording {
        id: r.get(0)?,
        page_id: r.get(1)?,
        title: r.get(2)?,
        source_name: r.get(3)?,
        source_size: r.get(4)?,
        source_kind: r.get(5)?,
        file_path: r.get(6)?,
        hash: r.get(7)?,
        duration_ms: r.get(8)?,
        recorded_at: r.get(9)?,
        imported_at: r.get(10)?,
        status: r.get(11)?,
        progress: r.get(12)?,
        error: r.get(13)?,
        recipe: r.get(14)?,
        language: r.get(15)?,
        notes_json: r.get(16)?,
        summary: r.get(17)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
    })
}

pub struct NewRecording<'a> {
    pub source_name: &'a str,
    pub source_size: i64,
    pub source_kind: &'a str,
    pub file_path: &'a str,
    pub hash: &'a str,
    pub duration_ms: Option<i64>,
    pub recorded_at: Option<i64>,
    pub title: &'a str,
}

/// Creates the recording, its page, and queues transcription, in one transaction.
pub fn insert_recording(conn: &mut Connection, n: &NewRecording) -> Result<Recording> {
    let tx = conn.transaction()?;
    let now = now_ms();
    let page_id = new_id();
    tx.execute(
        "INSERT INTO pages(id, title, kind, created_at, updated_at) VALUES (?1, ?2, 'recording', ?3, ?3)",
        params![page_id, n.title, now],
    )?;
    let id = new_id();
    tx.execute(
        "INSERT INTO recordings(id, page_id, source_name, source_size, source_kind, file_path, hash, duration_ms,
           recorded_at, imported_at, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'queued')",
        params![id, page_id, n.source_name, n.source_size, n.source_kind, n.file_path, n.hash, n.duration_ms, n.recorded_at, now],
    )?;
    tx.execute(
        "INSERT INTO jobs(recording_id, kind, created_at, updated_at) VALUES (?1, 'transcribe', ?2, ?2)",
        params![id, now],
    )?;
    tx.commit()?;
    get_recording(conn, &id)
}

pub fn get_recording(conn: &Connection, id: &str) -> Result<Recording> {
    Ok(conn.query_row(
        &format!("SELECT {REC_COLS} FROM recordings r JOIN pages p ON p.id = r.page_id WHERE r.id = ?1"),
        [id],
        recording_from_row,
    )?)
}

pub fn recording_for_page(conn: &Connection, page_id: &str) -> Result<Option<Recording>> {
    Ok(conn
        .query_row(
            &format!("SELECT {REC_COLS} FROM recordings r JOIN pages p ON p.id = r.page_id WHERE r.page_id = ?1"),
            [page_id],
            recording_from_row,
        )
        .optional()?)
}

pub fn list_recordings(conn: &Connection) -> Result<Vec<Recording>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REC_COLS} FROM recordings r JOIN pages p ON p.id = r.page_id
         ORDER BY COALESCE(r.recorded_at, r.imported_at) DESC, r.source_name DESC"
    ))?;
    let rows = stmt.query_map([], recording_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn hash_exists(conn: &Connection, hash: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT 1 FROM recordings WHERE hash = ?1", [hash], |_| Ok(())).optional()?.is_some())
}

/// Cheap pre-check used when scanning a card: same file name and size seen before.
pub fn source_seen(conn: &Connection, name: &str, size: i64) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM recordings WHERE source_name = ?1 COLLATE NOCASE AND source_size = ?2",
            params![name, size],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn set_status(conn: &Connection, id: &str, status: &str, progress: i64, error: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE recordings SET status = ?2, progress = ?3, error = ?4 WHERE id = ?1",
        params![id, status, progress, error],
    )?;
    Ok(())
}

pub fn set_progress(conn: &Connection, id: &str, progress: i64) -> Result<()> {
    conn.execute("UPDATE recordings SET progress = ?2 WHERE id = ?1", params![id, progress])?;
    Ok(())
}

pub fn set_duration(conn: &Connection, id: &str, duration_ms: i64) -> Result<()> {
    conn.execute("UPDATE recordings SET duration_ms = ?2 WHERE id = ?1", params![id, duration_ms])?;
    Ok(())
}

pub fn set_recipe(conn: &Connection, id: &str, recipe: Option<&str>) -> Result<()> {
    conn.execute("UPDATE recordings SET recipe = ?2 WHERE id = ?1", params![id, recipe])?;
    Ok(())
}

pub fn set_recorded_at(conn: &Connection, id: &str, at: Option<i64>) -> Result<()> {
    conn.execute("UPDATE recordings SET recorded_at = ?2 WHERE id = ?1", params![id, at])?;
    Ok(())
}

pub fn set_language(conn: &Connection, id: &str, language: Option<&str>) -> Result<()> {
    conn.execute("UPDATE recordings SET language = ?2 WHERE id = ?1", params![id, language])?;
    Ok(())
}

pub fn delete_recording(conn: &Connection, id: &str) -> Result<Option<String>> {
    let rec = get_recording(conn, id)?;
    // Deleting the page cascades to the recording, segments, tasks and questions.
    conn.execute("DELETE FROM pages WHERE id = ?1", [&rec.page_id])?;
    Ok(Some(rec.file_path))
}

// ---------------------------------------------------------------- segments

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub edited: bool,
}

pub fn replace_segments(conn: &mut Connection, recording_id: &str, segs: &[(i64, i64, String)]) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM segments WHERE recording_id = ?1", [recording_id])?;
    {
        let mut stmt =
            tx.prepare("INSERT INTO segments(recording_id, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4)")?;
        for (s, e, t) in segs {
            stmt.execute(params![recording_id, s, e, t])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn list_segments(conn: &Connection, recording_id: &str) -> Result<Vec<Segment>> {
    let mut stmt = conn.prepare(
        "SELECT id, start_ms, end_ms, text, edited FROM segments WHERE recording_id = ?1 ORDER BY start_ms, id",
    )?;
    let rows = stmt.query_map([recording_id], |r| {
        Ok(Segment { id: r.get(0)?, start_ms: r.get(1)?, end_ms: r.get(2)?, text: r.get(3)?, edited: r.get::<_, i64>(4)? != 0 })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn update_segment(conn: &Connection, id: i64, text: &str) -> Result<()> {
    conn.execute("UPDATE segments SET text = ?2, edited = 1 WHERE id = ?1", params![id, text])?;
    Ok(())
}

// ---------------------------------------------------------------- tasks

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub page_id: Option<String>,
    pub page_title: Option<String>,
    pub recording_id: Option<String>,
    pub text: String,
    pub done: bool,
    pub due: Option<String>,
    pub owner: Option<String>,
    pub at_ms: Option<i64>,
    pub generated: bool,
    pub created_at: i64,
}

const TASK_COLS: &str =
    "t.id, t.page_id, p.title, t.recording_id, t.text, t.done, t.due, t.owner, t.at_ms, t.generated, t.created_at";

fn task_from_row(r: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        page_id: r.get(1)?,
        page_title: r.get(2)?,
        recording_id: r.get(3)?,
        text: r.get(4)?,
        done: r.get::<_, i64>(5)? != 0,
        due: r.get(6)?,
        owner: r.get(7)?,
        at_ms: r.get(8)?,
        generated: r.get::<_, i64>(9)? != 0,
        created_at: r.get(10)?,
    })
}

pub fn list_tasks_for_page(conn: &Connection, page_id: &str) -> Result<Vec<Task>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TASK_COLS} FROM tasks t LEFT JOIN pages p ON p.id = t.page_id WHERE t.page_id = ?1 ORDER BY t.position, t.created_at"
    ))?;
    let rows = stmt.query_map([page_id], task_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn list_all_tasks(conn: &Connection) -> Result<Vec<Task>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {TASK_COLS} FROM tasks t LEFT JOIN pages p ON p.id = t.page_id
         ORDER BY t.done, t.due IS NULL, t.due, t.created_at DESC"
    ))?;
    let rows = stmt.query_map([], task_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn add_task(conn: &Connection, page_id: Option<&str>, recording_id: Option<&str>, text: &str) -> Result<Task> {
    let id = new_id();
    let pos: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM tasks WHERE page_id IS ?1",
        [page_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO tasks(id, page_id, recording_id, text, position, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, page_id, recording_id, text, pos, now_ms()],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {TASK_COLS} FROM tasks t LEFT JOIN pages p ON p.id = t.page_id WHERE t.id = ?1"),
        [&id],
        task_from_row,
    )?)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPatch {
    pub text: Option<String>,
    pub done: Option<bool>,
    /// Some("") clears the due date.
    pub due: Option<String>,
    pub owner: Option<String>,
}

pub fn update_task(conn: &Connection, id: &str, patch: &TaskPatch) -> Result<()> {
    if let Some(t) = &patch.text {
        conn.execute("UPDATE tasks SET text = ?2 WHERE id = ?1", params![id, t])?;
    }
    if let Some(d) = patch.done {
        conn.execute("UPDATE tasks SET done = ?2 WHERE id = ?1", params![id, d])?;
    }
    if let Some(d) = &patch.due {
        let v = if d.is_empty() { None } else { Some(d.as_str()) };
        conn.execute("UPDATE tasks SET due = ?2 WHERE id = ?1", params![id, v])?;
    }
    if let Some(o) = &patch.owner {
        let v = if o.is_empty() { None } else { Some(o.as_str()) };
        conn.execute("UPDATE tasks SET owner = ?2 WHERE id = ?1", params![id, v])?;
    }
    Ok(())
}

pub fn delete_task(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------- questions

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub page_id: Option<String>,
    pub kind: String,
    pub prompt: String,
    pub choices: Vec<String>,
    pub answer: String,
    pub at_ms: Option<i64>,
}

pub fn list_questions_for_page(conn: &Connection, page_id: &str) -> Result<Vec<Question>> {
    let mut stmt = conn.prepare(
        "SELECT id, page_id, kind, prompt, choices, answer, at_ms FROM questions WHERE page_id = ?1 ORDER BY position, created_at",
    )?;
    let rows = stmt.query_map([page_id], |r| {
        let choices: String = r.get(4)?;
        Ok(Question {
            id: r.get(0)?,
            page_id: r.get(1)?,
            kind: r.get(2)?,
            prompt: r.get(3)?,
            choices: serde_json::from_str(&choices).unwrap_or_default(),
            answer: r.get(5)?,
            at_ms: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn delete_question(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM questions WHERE id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------- generated output

/// (text, due, owner, at_ms)
pub type GenTask = (String, Option<String>, Option<String>, Option<i64>);
/// (kind, prompt, choices, answer, at_ms)
pub type GenQuestion = (String, String, Vec<String>, String, Option<i64>);

pub struct GeneratedItems<'a> {
    pub title: Option<&'a str>,
    pub summary: &'a str,
    pub tags: &'a [String],
    pub recipe: &'a str,
    pub notes_json: &'a str,
    /// (text, due, owner, at_ms)
    pub tasks: Vec<GenTask>,
    /// (kind, prompt, choices, answer, at_ms)
    pub questions: Vec<GenQuestion>,
}

/// Replaces the generated todos and questions of a recording. Items the user
/// added by hand (generated = 0) and ticked todos are kept.
pub fn save_generated(conn: &mut Connection, recording_id: &str, g: &GeneratedItems) -> Result<()> {
    let rec = get_recording(conn, recording_id)?;
    let page = get_page(conn, &rec.page_id)?;
    let tx = conn.transaction()?;
    let now = now_ms();
    tx.execute(
        "UPDATE recordings SET notes_json = ?2, summary = ?3, tags = ?4, recipe = ?5 WHERE id = ?1",
        params![recording_id, g.notes_json, g.summary, serde_json::to_string(g.tags)?, g.recipe],
    )?;
    if let Some(title) = g.title {
        // Keep a title the user typed: only replace the import placeholder.
        if !page.edited || page.title.is_empty() || page.title == rec.source_name {
            tx.execute("UPDATE pages SET title = ?2, updated_at = ?3 WHERE id = ?1", params![page.id, title, now])?;
        }
    }
    if !page.edited {
        // Notes not touched yet: drop the old document so the UI rebuilds it.
        tx.execute("UPDATE pages SET content = NULL WHERE id = ?1", [&page.id])?;
    }
    tx.execute("DELETE FROM tasks WHERE recording_id = ?1 AND generated = 1 AND done = 0", [recording_id])?;
    tx.execute("DELETE FROM questions WHERE recording_id = ?1 AND generated = 1", [recording_id])?;
    for (i, (text, due, owner, at)) in g.tasks.iter().enumerate() {
        tx.execute(
            "INSERT INTO tasks(id, page_id, recording_id, text, due, owner, at_ms, generated, position, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9)",
            params![new_id(), page.id, recording_id, text, due, owner, at, i as i64, now],
        )?;
    }
    for (i, (kind, prompt, choices, answer, at)) in g.questions.iter().enumerate() {
        tx.execute(
            "INSERT INTO questions(id, page_id, recording_id, kind, prompt, choices, answer, at_ms, generated, position, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10)",
            params![new_id(), page.id, recording_id, kind, prompt, serde_json::to_string(choices)?, answer, at, i as i64, now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------- jobs

#[derive(Debug, Clone)]
pub struct Job {
    pub id: i64,
    pub recording_id: String,
    pub kind: String,
    pub attempts: i64,
}

pub fn enqueue(conn: &Connection, recording_id: &str, kind: &str) -> Result<()> {
    let now = now_ms();
    // One live job per recording and kind.
    conn.execute(
        "DELETE FROM jobs WHERE recording_id = ?1 AND kind = ?2 AND status IN ('pending', 'error')",
        params![recording_id, kind],
    )?;
    conn.execute(
        "INSERT INTO jobs(recording_id, kind, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
        params![recording_id, kind, now],
    )?;
    Ok(())
}

/// Takes the oldest pending job and marks it running.
pub fn claim_job(conn: &Connection) -> Result<Option<Job>> {
    let job = conn
        .query_row(
            "UPDATE jobs SET status = 'running', attempts = attempts + 1, updated_at = ?1
             WHERE id = (SELECT id FROM jobs WHERE status = 'pending' ORDER BY id LIMIT 1)
             RETURNING id, recording_id, kind, attempts",
            [now_ms()],
            |r| Ok(Job { id: r.get(0)?, recording_id: r.get(1)?, kind: r.get(2)?, attempts: r.get(3)? }),
        )
        .optional()?;
    Ok(job)
}

pub fn finish_job(conn: &Connection, id: i64, error: Option<&str>) -> Result<()> {
    let status = if error.is_some() { "error" } else { "done" };
    conn.execute(
        "UPDATE jobs SET status = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, status, error, now_ms()],
    )?;
    Ok(())
}

/// How many times a job may be cut short by the app closing before we give
/// up on it. A recording that crashes the speech engine would otherwise
/// crash the app again every time it opens.
pub const MAX_INTERRUPTED_ATTEMPTS: i64 = 2;

pub const CRASHED_JOB_MESSAGE: &str = "PocketRecorder closed unexpectedly while working on this recording, so it stopped trying. \
If \"Use the graphics card\" is on in Settings, turn it off and press Retry. A smaller speech model also helps.";

/// Jobs left running by a crash or a closed app go back to the queue, unless
/// they have already been interrupted too often.
pub fn requeue_interrupted(conn: &Connection) -> Result<usize> {
    let given_up: Vec<(i64, String)> = conn
        .prepare("SELECT id, recording_id FROM jobs WHERE status = 'running' AND attempts >= ?1")?
        .query_map([MAX_INTERRUPTED_ATTEMPTS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (job, rec) in &given_up {
        finish_job(conn, *job, Some(CRASHED_JOB_MESSAGE))?;
        set_status(conn, rec, "error", 0, Some(CRASHED_JOB_MESSAGE))?;
    }
    let n = conn.execute("UPDATE jobs SET status = 'pending' WHERE status = 'running'", [])?;
    conn.execute(
        "UPDATE recordings SET status = 'queued', progress = 0
         WHERE status IN ('transcribing', 'generating')",
        [],
    )?;
    Ok(n)
}

pub fn pending_jobs(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM jobs WHERE status IN ('pending', 'running')", [], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&c).unwrap();
        c
    }

    #[test]
    fn categories() {
        let c = mem();
        let maths = create_category(&c, " Maths ").unwrap();
        assert_eq!(create_category(&c, "maths").unwrap().id, maths.id, "names are case-insensitive");
        let physics = create_category(&c, "Physics").unwrap();
        let page = create_page(&c, "Lecture 3", "recording", None).unwrap();
        assert!(list_pages(&c).unwrap().is_empty(), "plain recording pages stay out of the page list");
        suggest_page_category(&c, &page.id, &maths.id).unwrap();
        assert_eq!(list_pages(&c).unwrap()[0].suggested_category_id.as_deref(), Some(maths.id.as_str()));
        set_page_category(&c, &page.id, Some(&physics.id)).unwrap();
        let p = get_page(&c, &page.id).unwrap();
        assert_eq!(p.category_id.as_deref(), Some(physics.id.as_str()));
        assert!(p.suggested_category_id.is_none());
        suggest_page_category(&c, &page.id, &maths.id).unwrap();
        assert!(get_page(&c, &page.id).unwrap().suggested_category_id.is_none(), "no suggestion once chosen");
        delete_category(&c, &physics.id).unwrap();
        assert!(get_page(&c, &page.id).unwrap().category_id.is_none());
        assert_eq!(list_categories(&c).unwrap().len(), 1);
    }

    #[test]
    fn migrates_v1_library() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA_V1).unwrap();
        c.pragma_update(None, "user_version", 1).unwrap();
        c.execute("INSERT INTO pages(id, title, created_at, updated_at) VALUES ('p', 'Old', 0, 0)", []).unwrap();
        migrate(&c).unwrap();
        assert!(get_page(&c, "p").unwrap().category_id.is_none());
        migrate(&c).unwrap();
    }

    #[test]
    fn gives_up_on_jobs_that_keep_crashing() {
        let mut c = mem();
        let rec = insert_recording(
            &mut c,
            &NewRecording {
                source_name: "REC0002.WAV",
                source_size: 100,
                source_kind: "card",
                file_path: "audio/cd/cde.wav",
                hash: "cde",
                duration_ms: Some(1000),
                recorded_at: None,
                title: "REC0002.WAV",
            },
        )
        .unwrap();
        claim_job(&c).unwrap().unwrap();
        set_status(&c, &rec.id, "transcribing", 10, None).unwrap();
        assert_eq!(requeue_interrupted(&c).unwrap(), 1, "first crash retries");
        claim_job(&c).unwrap().unwrap();
        set_status(&c, &rec.id, "transcribing", 10, None).unwrap();
        assert_eq!(requeue_interrupted(&c).unwrap(), 0, "second crash gives up");
        assert!(claim_job(&c).unwrap().is_none());
        let r = get_recording(&c, &rec.id).unwrap();
        assert_eq!(r.status, "error");
        assert_eq!(r.error.as_deref(), Some(CRASHED_JOB_MESSAGE));
    }

    #[test]
    fn recording_lifecycle() {
        let mut c = mem();
        let rec = insert_recording(
            &mut c,
            &NewRecording {
                source_name: "REC0001.WAV",
                source_size: 100,
                source_kind: "card",
                file_path: "audio/ab/abc.wav",
                hash: "abc",
                duration_ms: Some(1000),
                recorded_at: None,
                title: "REC0001.WAV",
            },
        )
        .unwrap();
        assert_eq!(rec.status, "queued");
        assert!(hash_exists(&c, "abc").unwrap());
        assert!(source_seen(&c, "rec0001.wav", 100).unwrap());

        let job = claim_job(&c).unwrap().unwrap();
        assert_eq!(job.kind, "transcribe");
        assert!(claim_job(&c).unwrap().is_none());
        assert_eq!(requeue_interrupted(&c).unwrap(), 1);
        let job = claim_job(&c).unwrap().unwrap();
        assert_eq!(job.attempts, 2);
        finish_job(&c, job.id, None).unwrap();

        replace_segments(&mut c, &rec.id, &[(0, 1000, "hello".into())]).unwrap();
        assert_eq!(list_segments(&c, &rec.id).unwrap().len(), 1);

        let manual = add_task(&c, Some(&rec.page_id), Some(&rec.id), "by hand").unwrap();
        save_generated(
            &mut c,
            &rec.id,
            &GeneratedItems {
                title: Some("Linear algebra"),
                summary: "s",
                tags: &["maths".into()],
                recipe: "lecture",
                notes_json: "{}",
                tasks: vec![("read ch 3".into(), None, None, Some(500))],
                questions: vec![("short".into(), "What is a basis?".into(), vec![], "A spanning independent set".into(), None)],
            },
        )
        .unwrap();
        let tasks = list_tasks_for_page(&c, &rec.page_id).unwrap();
        assert_eq!(tasks.len(), 2);
        assert!(tasks.iter().any(|t| t.id == manual.id));
        assert_eq!(get_recording(&c, &rec.id).unwrap().title, "Linear algebra");

        // A user-edited title survives regeneration.
        update_page_title(&c, &rec.page_id, "My title").unwrap();
        update_page_content(&c, &rec.page_id, "[]", true).unwrap();
        save_generated(
            &mut c,
            &rec.id,
            &GeneratedItems {
                title: Some("Other"),
                summary: "s",
                tags: &[],
                recipe: "lecture",
                notes_json: "{}",
                tasks: vec![],
                questions: vec![],
            },
        )
        .unwrap();
        assert_eq!(get_recording(&c, &rec.id).unwrap().title, "My title");
        assert_eq!(list_tasks_for_page(&c, &rec.page_id).unwrap().len(), 1);

        delete_recording(&c, &rec.id).unwrap();
        assert!(list_recordings(&c).unwrap().is_empty());
        assert!(list_all_tasks(&c).unwrap().is_empty());
    }
}
