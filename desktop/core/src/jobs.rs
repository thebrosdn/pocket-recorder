//! The background worker: one thread that takes jobs from the SQLite queue,
//! transcribes, then generates notes. Jobs survive restarts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::llm::{Provider, Tier};
use crate::recipes::{self, Notes};
use crate::transcribe::{self, Transcriber};
use crate::{audio, db, models, now_ms, Library};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub recording_id: String,
    pub status: String,
    pub progress: i64,
    pub error: Option<String>,
}

pub type Notify = Arc<dyn Fn(JobEvent) + Send + Sync>;

pub struct Worker {
    lib: Library,
    notify: Notify,
    wake: Arc<(Mutex<bool>, std::sync::Condvar)>,
    stop: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct WorkerHandle {
    wake: Arc<(Mutex<bool>, std::sync::Condvar)>,
    stop: Arc<AtomicBool>,
}

impl WorkerHandle {
    /// Call after adding a job so the worker does not wait for its next poll.
    pub fn kick(&self) {
        let (m, cv) = &*self.wake;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.kick();
    }
}

impl Worker {
    pub fn spawn(lib: Library, notify: Notify) -> Result<WorkerHandle> {
        whisper_rs::install_logging_hooks();
        let conn = lib.connect()?;
        let requeued = db::requeue_interrupted(&conn)?;
        if requeued > 0 {
            log::warn!("requeued {requeued} job(s) interrupted by the last shutdown");
        }
        drop(conn);
        let w = Worker {
            lib,
            notify,
            wake: Arc::new((Mutex::new(false), std::sync::Condvar::new())),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let handle = WorkerHandle { wake: w.wake.clone(), stop: w.stop.clone() };
        // whisper.cpp keeps large buffers on the stack; the 2 MB default is tight.
        std::thread::Builder::new().name("pocketrec-worker".into()).stack_size(64 * 1024 * 1024).spawn(move || w.run())?;
        Ok(handle)
    }

    fn run(self) {
        let mut transcriber = Transcriber::new();
        while !self.stop.load(Ordering::SeqCst) {
            let job = self.lib.connect().and_then(|c| db::claim_job(&c));
            match job {
                Ok(Some(job)) => self.process(&mut transcriber, job),
                Ok(None) => self.sleep(),
                Err(e) => {
                    log::error!("job queue: {e:#}");
                    self.sleep();
                }
            }
        }
    }

    fn sleep(&self) {
        let (m, cv) = &*self.wake;
        let mut woke = m.lock().unwrap();
        if !*woke {
            woke = cv.wait_timeout(woke, Duration::from_secs(5)).unwrap().0;
        }
        *woke = false;
    }

    /// Moves progress from `from` towards `to` over about `expected_secs`,
    /// slowing as it nears the end, until the returned flag is set.
    fn progress_ticker(&self, id: &str, from: i64, to: i64, expected_secs: f64) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, notify, lib, id) = (stop.clone(), self.notify.clone(), self.lib.clone(), id.to_string());
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let mut last = from;
            while !stop2.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1000));
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                let f = 1.0 - (-t0.elapsed().as_secs_f64() / expected_secs * 1.6).exp();
                let p = from + ((to - from) as f64 * f) as i64;
                if p != last {
                    last = p;
                    if let Ok(c) = lib.connect() {
                        let _ = db::set_progress(&c, &id, p);
                    }
                    notify(JobEvent { recording_id: id.clone(), status: "generating".into(), progress: p, error: None });
                }
            }
        });
        stop
    }

    fn emit(&self, recording_id: &str, status: &str, progress: i64, error: Option<String>) {
        (self.notify)(JobEvent { recording_id: recording_id.into(), status: status.into(), progress, error });
    }

    fn process(&self, transcriber: &mut Transcriber, job: db::Job) {
        let result = match job.kind.as_str() {
            "transcribe" => self.transcribe(transcriber, &job.recording_id),
            "generate" => self.generate(&job.recording_id),
            other => Err(anyhow::anyhow!("unknown job kind {other}")),
        };
        let Ok(conn) = self.lib.connect() else { return };
        match result {
            Ok(()) => {
                let _ = db::finish_job(&conn, job.id, None);
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log::error!("{} {}: {msg}", job.kind, job.recording_id);
                let _ = db::finish_job(&conn, job.id, Some(&msg));
                let _ = db::set_status(&conn, &job.recording_id, "error", 0, Some(&msg));
                self.emit(&job.recording_id, "error", 0, Some(msg));
            }
        }
    }

    fn transcribe(&self, transcriber: &mut Transcriber, id: &str) -> Result<()> {
        let mut conn = self.lib.connect()?;
        let rec = db::get_recording(&conn, id)?;
        let model_id = db::get_setting(&conn, "whisper.model")?.unwrap_or_else(|| models::DEFAULT_MODEL.into());
        let model = models::model_path(&self.lib, &model_id).context("unknown Whisper model")?;
        if !models::is_installed(&model) {
            bail!("The Whisper model is not downloaded yet. Open Settings and download it, then press Retry.");
        }
        let language = db::get_setting(&conn, "whisper.language")?.filter(|l| !l.is_empty() && l != "auto");
        let vocabulary = db::get_setting(&conn, "whisper.vocabulary")?.unwrap_or_default();
        let use_gpu = db::get_setting(&conn, "whisper.gpu")?.map(|v| v != "false").unwrap_or(true);

        db::set_status(&conn, id, "transcribing", 0, None)?;
        self.emit(id, "transcribing", 0, None);
        log::info!("transcribing {id} ({}) with {model_id}, gpu {use_gpu}", rec.source_name);

        let path = self.lib.resolve(&rec.file_path);
        let mut samples = audio::load_for_whisper(&path).with_context(|| format!("reading {}", rec.source_name))?;
        db::set_duration(&conn, id, samples.len() as i64 * 1000 / audio::WHISPER_RATE as i64)?;
        let segs = if audio::is_silent(&samples, audio::WHISPER_RATE) {
            Vec::new()
        } else {
            audio::normalize(&mut samples, audio::WHISPER_RATE);
            let lib = self.lib.clone();
            let notify = self.notify.clone();
            let rid = id.to_string();
            let mut last = -1;
            let progress = move |p: i32| {
                if p / 2 != last / 2 {
                    last = p;
                    if let Ok(c) = lib.connect() {
                        let _ = db::set_progress(&c, &rid, p as i64);
                    }
                    notify(JobEvent { recording_id: rid.clone(), status: "transcribing".into(), progress: p as i64, error: None });
                }
            };
            let (segs, lang) = transcriber.run(
                &model,
                &samples,
                &transcribe::Options {
                    language: language.as_deref(),
                    vocabulary: &vocabulary,
                    threads: transcribe::default_threads(),
                    use_gpu,
                },
                progress,
            )?;
            db::set_language(&conn, id, lang.as_deref().or(language.as_deref()))?;
            segs
        };
        log::info!("transcribed {id}: {} segments", segs.len());
        let rows: Vec<(i64, i64, String)> = segs.into_iter().map(|s| (s.start_ms, s.end_ms, s.text)).collect();
        db::replace_segments(&mut conn, id, &rows)?;
        if rows.is_empty() {
            db::set_status(&conn, id, "ready", 100, Some("No speech found in this recording."))?;
            self.emit(id, "ready", 100, None);
            return Ok(());
        }
        db::enqueue(&conn, id, "generate")?;
        db::set_status(&conn, id, "queued", 0, None)?;
        self.emit(id, "queued", 0, None);
        Ok(())
    }

    fn generate(&self, id: &str) -> Result<()> {
        let mut conn = self.lib.connect()?;
        let rec = db::get_recording(&conn, id)?;
        db::set_status(&conn, id, "generating", 2, None)?;
        self.emit(id, "generating", 2, None);

        let segments = db::list_segments(&conn, id)?;
        if segments.is_empty() {
            bail!("No transcript to make notes from.");
        }
        let transcript =
            recipes::transcript_text(&segments.iter().map(|s| (s.start_ms, s.text.clone())).collect::<Vec<_>>());
        let provider = Provider::from_settings(&conn, self.lib.root().join("llm-work"))?;

        // Pick a recipe unless the user chose one.
        let recipe_id = match rec.recipe.as_deref().filter(|r| recipes::get(r).is_some()) {
            Some(r) => r.to_string(),
            None => {
                let head: String = transcript.chars().take(6000).collect();
                let v = provider
                    .complete_json(Tier::Fast, &recipes::classify_system(), &head, &recipes::classify_schema())
                    .context("choosing a recipe")?;
                v["recipe"].as_str().filter(|r| recipes::get(r).is_some()).unwrap_or("lecture").to_string()
            }
        };
        let recipe = recipes::get(&recipe_id).unwrap();
        self.emit(id, "generating", 10, None);

        let extra = db::get_setting(&conn, "notes.extraInstructions")?.unwrap_or_default();
        let today = date_string(now_ms());
        let recorded = rec.recorded_at.map(date_string).unwrap_or_else(|| format!("on or shortly before {today}"));
        let system = recipes::notes_system(recipe, &today, &recorded, &extra);
        let user = format!("Transcript:\n\n{transcript}");
        // The model gives no progress, so estimate it from how long notes for
        // a transcript this long took last time.
        let per_kchar = db::get_setting(&conn, "stats.genSecsPerKChar")?.and_then(|v| v.parse::<f64>().ok()).unwrap_or(2.0);
        let expected = (15.0 + per_kchar * transcript.len() as f64 / 1000.0).clamp(15.0, 900.0);
        let started = std::time::Instant::now();
        let ticker = self.progress_ticker(id, 10, 95, expected);
        let raw = provider.complete_json(Tier::Strong, &system, &user, &recipes::notes_schema());
        ticker.store(true, Ordering::Relaxed);
        let raw = raw?;
        let took = started.elapsed().as_secs_f64();
        let measured = ((took - 10.0).max(1.0) / (transcript.len().max(1000) as f64 / 1000.0)).clamp(0.2, 20.0);
        let _ = db::set_setting(&conn, "stats.genSecsPerKChar", &format!("{:.3}", per_kchar * 0.5 + measured * 0.5));
        let notes: Notes = serde_json::from_value(raw.clone()).context("notes did not match the expected shape")?;

        let tasks = notes
            .todos
            .iter()
            .filter(|t| !t.text.trim().is_empty())
            .map(|t| {
                (
                    t.text.trim().to_string(),
                    recipes::clean_due(&t.due),
                    Some(t.owner.trim().to_string()).filter(|o| !o.is_empty()),
                    recipes::parse_at(&t.at),
                )
            })
            .collect();
        let mut questions: Vec<db::GenQuestion> = notes
            .questions
            .iter()
            .filter(|q| !q.prompt.trim().is_empty())
            .map(|q| {
                let kind = if ["mcq", "short", "explain"].contains(&q.kind.as_str()) { q.kind.clone() } else { "short".into() };
                (kind, q.prompt.clone(), q.choices.clone(), q.answer.clone(), recipes::parse_at(&q.at))
            })
            .collect();
        questions.extend(
            notes
                .flashcards
                .iter()
                .filter(|f| !f.front.trim().is_empty())
                .map(|f| ("flashcard".to_string(), f.front.clone(), vec![], f.back.clone(), recipes::parse_at(&f.at))),
        );
        let title = notes.title.trim();
        db::save_generated(
            &mut conn,
            id,
            &db::GeneratedItems {
                title: (!title.is_empty()).then_some(title),
                summary: &notes.summary,
                tags: &notes.tags,
                recipe: recipe.id,
                notes_json: &serde_json::to_string(&notes)?,
                tasks,
                questions,
            },
        )?;
        if let Err(e) = suggest_category(&conn, &provider, &rec.page_id, &notes) {
            log::warn!("subject suggestion for {id}: {e:#}");
        }
        db::set_status(&conn, id, "ready", 100, None)?;
        self.emit(id, "ready", 100, None);
        Ok(())
    }
}


/// Suggests one of the user's subjects for a page that has none yet.
/// Returns the suggested subject's id.
fn suggest_category(conn: &rusqlite::Connection, provider: &Provider, page_id: &str, notes: &Notes) -> Result<Option<String>> {
    let page = db::get_page(conn, page_id)?;
    let categories = db::list_categories(conn)?;
    if page.category_id.is_some() || categories.is_empty() {
        return Ok(None);
    }
    let names: Vec<String> = categories.iter().map(|c| c.name.clone()).collect();
    let mut input = format!("Title: {}\nSummary: {}\nTags: {}\n", notes.title, notes.summary, notes.tags.join(", "));
    for t in notes.key_terms.iter().take(15) {
        input.push_str(&format!("Term: {}\n", t.term));
    }
    let v = provider.complete_json(Tier::Fast, &recipes::category_system(&names), &input, &recipes::category_schema(&names))?;
    let pick = v["subject"].as_str().unwrap_or("none");
    let Some(c) = categories.iter().find(|c| c.name == pick) else { return Ok(None) };
    db::suggest_page_category(conn, page_id, &c.id)?;
    log::info!("suggested subject {} for page {page_id}", c.name);
    Ok(Some(c.id.clone()))
}

/// On demand, for a page made before its subject existed. Uses the generated
/// notes, or the page's own text for a plain note page.
pub fn suggest_category_for_page(lib: &Library, page_id: &str) -> Result<Option<String>> {
    let conn = lib.connect()?;
    let notes = match db::recording_for_page(&conn, page_id)?.and_then(|r| r.notes_json) {
        Some(j) => serde_json::from_str::<Notes>(&j)?,
        None => {
            let page = db::get_page(&conn, page_id)?;
            let mut text = String::new();
            if let Some(doc) = page.content.as_deref().and_then(|c| serde_json::from_str::<serde_json::Value>(c).ok()) {
                collect_text(&doc, &mut text);
            }
            let text: String = text.chars().take(4000).collect();
            anyhow::ensure!(!text.trim().is_empty() || !page.title.is_empty(), "This page is empty, so there is nothing to sort.");
            Notes { title: page.title, summary: text, ..Default::default() }
        }
    };
    let provider = Provider::from_settings(&conn, lib.root().join("llm-work"))?;
    suggest_category(&conn, &provider, page_id, &notes)
}

/// The "text" strings of a BlockNote document, in order.
fn collect_text(v: &serde_json::Value, out: &mut String) {
    match v {
        serde_json::Value::Object(m) => {
            if let Some(serde_json::Value::String(t)) = m.get("text") {
                out.push_str(t);
                out.push(' ');
            }
            m.values().for_each(|x| collect_text(x, out));
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| collect_text(x, out)),
        _ => {}
    }
}

/// Unix ms to "Thursday 3 December 2026" in UTC (good enough for due-date
/// resolution; the UI shows local times).
pub fn date_string(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
    format!("{} {} {} {} ({y:04}-{m:02}-{d:02})", DAYS[days.rem_euclid(7) as usize], d, MONTHS[(m - 1) as usize], y)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        // 2026-12-03 00:00 UTC
        assert_eq!(super::date_string(1_796_256_000_000), "Thursday 3 December 2026 (2026-12-03)");
    }
}
