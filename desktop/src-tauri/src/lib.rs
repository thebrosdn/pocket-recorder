//! Tauri commands and events over pocketrec-core.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pocketrec_core::db::{self, Page, PageSummary, Question, Recording, Segment, Task, TaskPatch};
use pocketrec_core::device::{self, CardInfo, RemoteFile};
use pocketrec_core::import::{self, ImportOutcome};
use pocketrec_core::jobs::{JobEvent, Worker, WorkerHandle};
use pocketrec_core::llm::{self, Provider, ProviderCheck};
use pocketrec_core::models::{self, ModelStatus};
use pocketrec_core::ollama;
use pocketrec_core::recipes::{self, Recipe};
use pocketrec_core::sync::{self, SyncReport, SyncStatus};
use pocketrec_core::{transcribe, Library};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

struct AppState {
    lib: Library,
    worker: WorkerHandle,
    /// Cancel flags for downloads in progress: model ids, and "ollama".
    cancels: std::sync::Mutex<std::collections::HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
}

impl AppState {
    fn cancel_flag(&self, key: &str) -> Arc<std::sync::atomic::AtomicBool> {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.cancels.lock().unwrap().insert(key.to_string(), flag.clone());
        flag
    }
    fn cancel(&self, key: &str) {
        if let Some(f) = self.cancels.lock().unwrap().get(key) {
            f.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

type Res<T> = Result<T, String>;

fn errs(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// ---------------------------------------------------------------- app

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    library_path: String,
    gpu_build: bool,
    pending_jobs: i64,
}

#[tauri::command(async)]
fn app_info(app: AppHandle, state: State<'_, AppState>) -> Res<AppInfo> {
    let conn = state.lib.connect().map_err(errs)?;
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        library_path: state.lib.root().to_string_lossy().into_owned(),
        gpu_build: transcribe::gpu_compiled(),
        pending_jobs: db::pending_jobs(&conn).map_err(errs)?,
    })
}

// ---------------------------------------------------------------- updates

/// GPU and CPU builds update from their own feed, so an update never swaps
/// one for the other.
fn update_feed() -> &'static str {
    if transcribe::gpu_compiled() {
        "https://github.com/thebrosdn/pocket-recorder/releases/latest/download/latest-gpu.json"
    } else {
        "https://github.com/thebrosdn/pocket-recorder/releases/latest/download/latest-cpu.json"
    }
}

async fn find_update(app: &AppHandle) -> anyhow::Result<Option<tauri_plugin_updater::Update>> {
    use tauri_plugin_updater::UpdaterExt;
    let url: tauri::Url = update_feed().parse()?;
    let updater = app.updater_builder().endpoints(vec![url])?.build()?;
    Ok(updater.check().await?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInfo {
    version: String,
    notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    got: u64,
    total: Option<u64>,
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Res<Option<UpdateInfo>> {
    let update = find_update(&app).await.map_err(|e| {
        let msg = format!("{e:#}");
        // A missing feed (404) means nothing has been published yet.
        if msg.contains("valid release JSON") {
            "No updates have been published yet. Try again later.".to_string()
        } else {
            format!("Could not check for updates: {msg}")
        }
    })?;
    Ok(update.map(|u| UpdateInfo { version: u.version.clone(), notes: u.body.clone() }))
}

/// Downloads the newest version, runs its installer and restarts.
#[tauri::command]
async fn install_update(app: AppHandle) -> Res<()> {
    let Some(update) = find_update(&app).await.map_err(errs)? else {
        return Err("You already have the latest version.".into());
    };
    log::info!("installing update {}", update.version);
    let mut got = 0u64;
    let progress_app = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                got += chunk as u64;
                let _ = progress_app.emit("update-progress", UpdateProgress { got, total });
            },
            || {},
        )
        .await
        .map_err(|e| format!("The update failed: {e}"))?;
    app.restart();
}

#[tauri::command(async)]
fn get_settings(state: State<'_, AppState>) -> Res<serde_json::Map<String, serde_json::Value>> {
    let conn = state.lib.connect().map_err(errs)?;
    db::all_settings(&conn).map_err(errs)
}

#[tauri::command(async)]
fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::set_setting(&conn, &key, &value).map_err(errs)
}

#[tauri::command(async)]
fn list_recipes() -> Vec<Recipe> {
    recipes::RECIPES.to_vec()
}

// ---------------------------------------------------------------- pages

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageBundle {
    page: Page,
    recording: Option<Recording>,
    segments: Vec<Segment>,
    tasks: Vec<Task>,
    questions: Vec<Question>,
    audio_path: Option<String>,
}

#[tauri::command(async)]
fn open_page(state: State<'_, AppState>, page_id: String) -> Res<PageBundle> {
    let conn = state.lib.connect().map_err(errs)?;
    let page = db::get_page(&conn, &page_id).map_err(errs)?;
    let recording = db::recording_for_page(&conn, &page_id).map_err(errs)?;
    let segments = match &recording {
        Some(r) => db::list_segments(&conn, &r.id).map_err(errs)?,
        None => vec![],
    };
    // A recording synced from another PC may have no audio here (it expires
    // on the server after 30 days).
    let audio_path = recording
        .as_ref()
        .map(|r| state.lib.resolve(&r.file_path))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned());
    Ok(PageBundle {
        tasks: db::list_tasks_for_page(&conn, &page_id).map_err(errs)?,
        questions: db::list_questions_for_page(&conn, &page_id).map_err(errs)?,
        page,
        recording,
        segments,
        audio_path,
    })
}

#[tauri::command(async)]
fn list_pages(state: State<'_, AppState>) -> Res<Vec<PageSummary>> {
    let conn = state.lib.connect().map_err(errs)?;
    db::list_pages(&conn).map_err(errs)
}

#[tauri::command(async)]
fn list_categories(state: State<'_, AppState>) -> Res<Vec<db::Category>> {
    let conn = state.lib.connect().map_err(errs)?;
    db::list_categories(&conn).map_err(errs)
}

#[tauri::command(async)]
fn create_category(state: State<'_, AppState>, name: String) -> Res<db::Category> {
    let conn = state.lib.connect().map_err(errs)?;
    db::create_category(&conn, &name).map_err(errs)
}

#[tauri::command(async)]
fn rename_category(state: State<'_, AppState>, id: String, name: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::rename_category(&conn, &id, &name).map_err(errs)
}

#[tauri::command(async)]
fn delete_category(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::delete_category(&conn, &id).map_err(errs)
}

#[tauri::command(async)]
fn set_page_category(state: State<'_, AppState>, page_id: String, category_id: Option<String>) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::set_page_category(&conn, &page_id, category_id.as_deref()).map_err(errs)
}

#[tauri::command(async)]
fn dismiss_category_suggestion(state: State<'_, AppState>, page_id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::dismiss_category_suggestion(&conn, &page_id).map_err(errs)
}

#[tauri::command(async)]
fn suggest_page_category(state: State<'_, AppState>, page_id: String) -> Res<Option<String>> {
    pocketrec_core::jobs::suggest_category_for_page(&state.lib, &page_id).map_err(errs)
}

#[tauri::command(async)]
fn create_page(state: State<'_, AppState>, title: String, parent_id: Option<String>) -> Res<Page> {
    let conn = state.lib.connect().map_err(errs)?;
    db::create_page(&conn, &title, "note", parent_id.as_deref()).map_err(errs)
}

#[tauri::command(async)]
fn update_page_title(state: State<'_, AppState>, id: String, title: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::update_page_title(&conn, &id, &title).map_err(errs)
}

#[tauri::command(async)]
fn update_page_icon(state: State<'_, AppState>, id: String, icon: Option<String>) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::update_page_icon(&conn, &id, icon.as_deref()).map_err(errs)
}

#[tauri::command(async)]
fn update_page_content(state: State<'_, AppState>, id: String, content: String, by_user: bool) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::update_page_content(&conn, &id, &content, by_user).map_err(errs)
}

#[tauri::command(async)]
fn reset_page_notes(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::reset_page_content(&conn, &id).map_err(errs)
}

#[tauri::command(async)]
fn delete_page(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    if let Some(rec) = db::recording_for_page(&conn, &id).map_err(errs)? {
        return delete_recording_inner(&state.lib, &rec.id);
    }
    db::delete_page(&conn, &id).map_err(errs)
}

// ---------------------------------------------------------------- recordings

#[tauri::command(async)]
fn list_recordings(state: State<'_, AppState>) -> Res<Vec<Recording>> {
    let conn = state.lib.connect().map_err(errs)?;
    db::list_recordings(&conn).map_err(errs)
}

fn delete_recording_inner(lib: &Library, id: &str) -> Res<()> {
    let conn = lib.connect().map_err(errs)?;
    if let Some(rel) = db::delete_recording(&conn, id).map_err(errs)? {
        let _ = std::fs::remove_file(lib.resolve(&rel));
    }
    Ok(())
}

#[tauri::command(async)]
fn delete_recording(state: State<'_, AppState>, id: String) -> Res<()> {
    delete_recording_inner(&state.lib, &id)
}

#[tauri::command(async)]
fn regenerate(state: State<'_, AppState>, id: String, recipe: Option<String>, reset_notes: bool) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    let recipe = recipe.filter(|r| recipes::get(r).is_some());
    db::set_recipe(&conn, &id, recipe.as_deref()).map_err(errs)?;
    if reset_notes {
        let rec = db::get_recording(&conn, &id).map_err(errs)?;
        db::reset_page_content(&conn, &rec.page_id).map_err(errs)?;
    }
    db::enqueue(&conn, &id, "generate").map_err(errs)?;
    db::set_status(&conn, &id, "queued", 0, None).map_err(errs)?;
    state.worker.kick();
    Ok(())
}

/// Starts again from the step that failed.
#[tauri::command(async)]
fn retry(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    let has_transcript = !db::list_segments(&conn, &id).map_err(errs)?.is_empty();
    db::enqueue(&conn, &id, if has_transcript { "generate" } else { "transcribe" }).map_err(errs)?;
    db::set_status(&conn, &id, "queued", 0, None).map_err(errs)?;
    state.worker.kick();
    Ok(())
}

#[tauri::command(async)]
fn retranscribe(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::enqueue(&conn, &id, "transcribe").map_err(errs)?;
    db::set_status(&conn, &id, "queued", 0, None).map_err(errs)?;
    state.worker.kick();
    Ok(())
}

#[tauri::command(async)]
fn set_recorded_at(state: State<'_, AppState>, id: String, at: Option<i64>) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::set_recorded_at(&conn, &id, at).map_err(errs)
}

#[tauri::command(async)]
fn update_segment(state: State<'_, AppState>, id: i64, text: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::update_segment(&conn, id, &text).map_err(errs)
}

// ---------------------------------------------------------------- tasks and questions

#[tauri::command(async)]
fn list_tasks(state: State<'_, AppState>) -> Res<Vec<Task>> {
    let conn = state.lib.connect().map_err(errs)?;
    db::list_all_tasks(&conn).map_err(errs)
}

#[tauri::command(async)]
fn add_task(state: State<'_, AppState>, page_id: Option<String>, text: String) -> Res<Task> {
    let conn = state.lib.connect().map_err(errs)?;
    let rec_id = match &page_id {
        Some(p) => db::recording_for_page(&conn, p).map_err(errs)?.map(|r| r.id),
        None => None,
    };
    db::add_task(&conn, page_id.as_deref(), rec_id.as_deref(), &text).map_err(errs)
}

#[tauri::command(async)]
fn update_task(state: State<'_, AppState>, id: String, patch: TaskPatch) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::update_task(&conn, &id, &patch).map_err(errs)
}

#[tauri::command(async)]
fn delete_task(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::delete_task(&conn, &id).map_err(errs)
}

#[tauri::command(async)]
fn delete_question(state: State<'_, AppState>, id: String) -> Res<()> {
    let conn = state.lib.connect().map_err(errs)?;
    db::delete_question(&conn, &id).map_err(errs)
}

// ---------------------------------------------------------------- import

fn expand(paths: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        let p = PathBuf::from(p);
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|f| import::is_audio(f)).collect();
                files.sort();
                out.extend(files);
            }
        } else {
            out.push(p);
        }
    }
    out
}

#[tauri::command(async)]
fn import_paths(app: AppHandle, state: State<'_, AppState>, paths: Vec<String>) -> Res<Vec<ImportOutcome>> {
    let mut out = Vec::new();
    for p in expand(&paths) {
        out.push(import::import_file(&state.lib, &p, "file"));
        let _ = app.emit("library-changed", ());
    }
    state.worker.kick();
    Ok(out)
}

#[tauri::command(async)]
fn scan_cards(state: State<'_, AppState>) -> Res<Vec<CardInfo>> {
    device::scan_cards(&state.lib).map_err(errs)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportProgress {
    source: String,
    name: String,
    done: u64,
    total: u64,
}

fn import_card_inner(app: &AppHandle, lib: &Library, worker: &WorkerHandle, root: &Path) -> Res<Vec<ImportOutcome>> {
    let out = device::import_card(lib, root, |i, n, r| {
        let name = match r {
            ImportOutcome::Imported { name, .. } | ImportOutcome::Duplicate { name } | ImportOutcome::Failed { name, .. } => name,
        };
        let _ = app.emit(
            "import-progress",
            ImportProgress { source: root.to_string_lossy().into(), name: name.clone(), done: i as u64, total: n as u64 },
        );
        let _ = app.emit("library-changed", ());
        worker.kick();
    })
    .map_err(errs)?;
    worker.kick();
    Ok(out)
}

#[tauri::command(async)]
fn import_card(app: AppHandle, state: State<'_, AppState>, root: String) -> Res<Vec<ImportOutcome>> {
    import_card_inner(&app, &state.lib, &state.worker, Path::new(&root))
}

#[tauri::command(async)]
fn wifi_list() -> Res<Vec<RemoteFile>> {
    device::wifi_list(device::WIFI_BASE).map_err(errs)
}

#[tauri::command(async)]
fn wifi_import(app: AppHandle, state: State<'_, AppState>) -> Res<Vec<ImportOutcome>> {
    let worker = state.worker.clone();
    let out = device::wifi_import(&state.lib, device::WIFI_BASE, |name, done, total| {
        let _ = app.emit("import-progress", ImportProgress { source: "wifi".into(), name: name.into(), done, total });
    })
    .map_err(errs)?;
    let _ = app.emit("library-changed", ());
    worker.kick();
    Ok(out)
}

// ---------------------------------------------------------------- models and LLM

#[tauri::command(async)]
fn list_models(state: State<'_, AppState>) -> Vec<ModelStatus> {
    models::list(&state.lib)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadEvent {
    id: String,
    got: u64,
    total: u64,
    done: bool,
    error: Option<String>,
}

#[tauri::command(async)]
fn download_model(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let lib = state.lib.clone();
    let worker = state.worker.clone();
    let cancel = state.cancel_flag(&id);
    std::thread::spawn(move || {
        let app2 = app.clone();
        let id2 = id.clone();
        let r = models::download(&lib, &id, &cancel, move |got, total| {
            let _ = app2.emit("model-download", DownloadEvent { id: id2.clone(), got, total, done: false, error: None });
        });
        let ev = match r {
            Ok(_) => DownloadEvent { id, got: 0, total: 0, done: true, error: None },
            Err(e) => DownloadEvent { id, got: 0, total: 0, done: true, error: Some(format!("{e:#}")) },
        };
        let _ = app.emit("model-download", ev);
        worker.kick();
    });
    Ok(())
}

#[tauri::command(async)]
fn cancel_model_download(state: State<'_, AppState>, id: String) {
    state.cancel(&id);
}

#[tauri::command(async)]
fn delete_model(state: State<'_, AppState>, id: String) -> Res<()> {
    models::delete(&state.lib, &id).map_err(errs)
}

#[tauri::command(async)]
fn delete_all_models(state: State<'_, AppState>) -> Res<()> {
    for m in models::MODELS {
        models::delete(&state.lib, m.id).map_err(errs)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- ollama

fn ollama_settings(lib: &Library) -> Result<(String, String), String> {
    let conn = lib.connect().map_err(errs)?;
    let get = |k: &str, d: &str| -> Result<String, String> {
        Ok(db::get_setting(&conn, k).map_err(errs)?.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| d.to_string()))
    };
    Ok((get("ollama.url", "http://localhost:11434")?, get("ollama.model", "qwen3:14b")?))
}

#[tauri::command(async)]
fn ollama_status(state: State<'_, AppState>) -> Res<ollama::OllamaStatus> {
    let (url, model) = ollama_settings(&state.lib)?;
    Ok(ollama::status(&url, &model))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OllamaSetupEvent {
    #[serde(flatten)]
    progress: Option<ollama::SetupProgress>,
    done: bool,
    error: Option<String>,
}

/// Installs and starts Ollama and fetches the notes model, in the background.
/// Progress arrives as "ollama-setup" events.
#[tauri::command(async)]
fn setup_ollama(app: AppHandle, state: State<'_, AppState>) -> Res<()> {
    let (url, model) = ollama_settings(&state.lib)?;
    let cancel = state.cancel_flag("ollama");
    std::thread::spawn(move || {
        let app2 = app.clone();
        let r = ollama::setup(&url, &model, &cancel, move |p| {
            let _ = app2.emit("ollama-setup", OllamaSetupEvent { progress: Some(p), done: false, error: None });
        });
        if let Err(e) = &r {
            log::warn!("ollama setup: {e:#}");
        }
        let _ = app.emit("ollama-setup", OllamaSetupEvent { progress: None, done: true, error: r.err().map(|e| format!("{e:#}")) });
    });
    Ok(())
}

#[tauri::command(async)]
fn cancel_ollama_setup(state: State<'_, AppState>) {
    state.cancel("ollama");
}

/// Installs a model file the user downloaded themselves (e.g. in a browser).
#[tauri::command(async)]
fn install_model_file(state: State<'_, AppState>, id: String, path: String) -> Res<()> {
    models::install_from_file(&state.lib, &id, Path::new(&path)).map_err(errs)?;
    state.worker.kick();
    Ok(())
}

#[tauri::command(async)]
fn check_llm(state: State<'_, AppState>) -> Res<ProviderCheck> {
    let conn = state.lib.connect().map_err(errs)?;
    let p = Provider::from_settings(&conn, state.lib.root().join("llm-work")).map_err(errs)?;
    Ok(llm::check(&p))
}

#[tauri::command(async)]
fn find_claude_code(state: State<'_, AppState>) -> Res<Option<String>> {
    let conn = state.lib.connect().map_err(errs)?;
    let configured = db::get_setting(&conn, "claudeCode.path").map_err(errs)?;
    Ok(llm::find_claude(configured.as_deref()).map(|p| p.to_string_lossy().into_owned()))
}

// ---------------------------------------------------------------- sync

#[tauri::command(async)]
fn sync_status(state: State<'_, AppState>) -> Res<SyncStatus> {
    let conn = state.lib.connect().map_err(errs)?;
    sync::status(&conn).map_err(errs)
}

#[tauri::command(async)]
fn sync_login(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    email: String,
    password: String,
    code: Option<String>,
    signup: bool,
) -> Res<SyncStatus> {
    let s = sync::login(&state.lib, &url, &email, &password, code.as_deref(), signup).map_err(errs)?;
    // First sync right away rather than at the next tick.
    let lib = state.lib.clone();
    std::thread::spawn(move || run_sync(&app, &lib));
    Ok(s)
}

#[tauri::command(async)]
fn sync_logout(state: State<'_, AppState>) -> Res<SyncStatus> {
    sync::logout(&state.lib).map_err(errs)
}

#[tauri::command(async)]
fn sync_now(app: AppHandle, state: State<'_, AppState>) -> Res<Option<SyncReport>> {
    run_sync(&app, &state.lib)
}

/// One sync, telling the window what changed.
fn run_sync(app: &AppHandle, lib: &Library) -> Res<Option<SyncReport>> {
    let emit_status = || {
        if let Ok(s) = lib.connect().and_then(|c| sync::status(&c)) {
            let _ = app.emit("sync-status", s);
        }
    };
    emit_status();
    let r = sync::sync_once(lib);
    emit_status();
    match r {
        Ok(Some(report)) => {
            if report.pulled > 0 || report.conflicts > 0 || report.audio_down > 0 {
                let _ = app.emit("library-changed", ());
                let _ = app.emit("sync-pulled", report.changed_pages.clone());
            }
            Ok(Some(report))
        }
        Ok(None) => Ok(None),
        Err(e) => {
            log::warn!("sync failed: {e:#}");
            Err(errs(e))
        }
    }
}

/// Syncs every 30 seconds while signed in.
fn spawn_sync_loop(app: AppHandle, lib: Library) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        loop {
            let signed_in = lib.connect().map(|c| sync::is_signed_in(&c)).unwrap_or(false);
            if signed_in {
                let _ = run_sync(&app, &lib);
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

// ---------------------------------------------------------------- card watcher


/// Watches for the recorder's card. Emits "card-detected" once per insertion
/// and imports automatically unless turned off in Settings.
fn spawn_card_watcher(app: AppHandle, lib: Library, worker: WorkerHandle) {
    std::thread::Builder::new()
        .name("card-watcher".into())
        .spawn(move || {
            let mut present: HashSet<String> = HashSet::new();
            loop {
                if let Ok(cards) = device::scan_cards(&lib) {
                    let now: HashSet<String> = cards.iter().map(|c| c.root.clone()).collect();
                    for card in cards.iter().filter(|c| !present.contains(&c.root)) {
                        let _ = app.emit("card-detected", card.clone());
                        let auto = lib
                            .connect()
                            .ok()
                            .and_then(|c| db::get_setting(&c, "import.autoCard").ok().flatten())
                            .map(|v| v != "false")
                            .unwrap_or(true);
                        if auto && card.new_files > 0 {
                            let _ = import_card_inner(&app, &lib, &worker, Path::new(&card.root));
                        }
                    }
                    present = now;
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        })
        .expect("spawning card watcher");
}

/// Stop Windows from showing "There is no disk in the drive" dialogs while
/// we probe empty card-reader slots.
#[cfg(windows)]
fn quiet_drive_errors() {
    extern "system" {
        fn SetErrorMode(mode: u32) -> u32;
    }
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS);
    }
}
#[cfg(not(windows))]
fn quiet_drive_errors() {}

// ---------------------------------------------------------------- run

/// Logs go to Library/logs/pocketrec.log (the window has no console), and
/// panics are logged before the default handler runs.
fn init_logging(root: &std::path::Path) {
    let dir = root.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("pocketrec.log");
    if std::fs::metadata(&path).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("pocketrec.old.log"));
    }
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    let _ = builder.try_init();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        log::error!("panic on thread {thread}: {info}");
        default_hook(info);
    }));
    log::info!("PocketRecorder {} starting", env!("CARGO_PKG_VERSION"));
}

#[tauri::command]
fn log_frontend_error(message: String) {
    log::error!("frontend: {message}");
}

pub fn run() {
    quiet_drive_errors();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let root = app.path().app_data_dir()?.join("Library");
            init_logging(&root);
            let lib = Library::open(&root)?;
            // Let the webview play audio from the library.
            let _ = app.asset_protocol_scope().allow_directory(lib.root(), true);
            let handle = app.handle().clone();
            let notify = Arc::new(move |ev: JobEvent| {
                let _ = handle.emit("job", ev);
            });
            let worker = Worker::spawn(lib.clone(), notify)?;
            spawn_card_watcher(app.handle().clone(), lib.clone(), worker.clone());
            spawn_sync_loop(app.handle().clone(), lib.clone());
            app.manage(AppState { lib, worker, cancels: Default::default() });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_settings,
            set_setting,
            list_recipes,
            open_page,
            list_pages,
            list_categories,
            create_category,
            rename_category,
            delete_category,
            set_page_category,
            dismiss_category_suggestion,
            suggest_page_category,
            create_page,
            update_page_title,
            update_page_icon,
            update_page_content,
            reset_page_notes,
            delete_page,
            list_recordings,
            delete_recording,
            regenerate,
            retry,
            retranscribe,
            set_recorded_at,
            update_segment,
            list_tasks,
            add_task,
            update_task,
            delete_task,
            delete_question,
            import_paths,
            scan_cards,
            import_card,
            wifi_list,
            wifi_import,
            list_models,
            download_model,
            install_model_file,
            cancel_model_download,
            delete_model,
            delete_all_models,
            ollama_status,
            setup_ollama,
            cancel_ollama_setup,
            check_llm,
            find_claude_code,
            log_frontend_error,
            check_update,
            install_update,
            sync_status,
            sync_login,
            sync_logout,
            sync_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running PocketRecorder Desktop");
}
