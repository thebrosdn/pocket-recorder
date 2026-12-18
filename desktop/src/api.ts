// Typed wrappers around the Rust commands in src-tauri/src/lib.rs.
import { invoke } from "@tauri-apps/api/core";

export type Status = "queued" | "transcribing" | "generating" | "ready" | "error";

export interface Recording {
  id: string;
  pageId: string;
  title: string;
  sourceName: string;
  sourceSize: number;
  sourceKind: "file" | "card" | "wifi";
  filePath: string;
  hash: string;
  durationMs: number | null;
  recordedAt: number | null;
  importedAt: number;
  status: Status;
  progress: number;
  error: string | null;
  recipe: string | null;
  language: string | null;
  notesJson: string | null;
  summary: string | null;
  tags: string[];
}

export interface Page {
  id: string;
  title: string;
  icon: string | null;
  parentId: string | null;
  kind: "note" | "recording";
  content: string | null;
  edited: boolean;
  createdAt: number;
  updatedAt: number;
  categoryId: string | null;
  suggestedCategoryId: string | null;
}

export interface PageSummary {
  id: string;
  title: string;
  icon: string | null;
  parentId: string | null;
  updatedAt: number;
  kind: "note" | "recording";
  categoryId: string | null;
  suggestedCategoryId: string | null;
}

export interface OllamaStatus {
  installed: boolean;
  running: boolean;
  model: string;
  modelReady: boolean;
}

export interface OllamaSetupEvent {
  stage?: "download" | "install" | "start" | "pull" | "done";
  detail?: string;
  got?: number;
  total?: number;
  done: boolean;
  error: string | null;
}

export interface UpdateInfo {
  version: string;
  notes: string | null;
}

export interface UpdateProgress {
  got: number;
  total: number | null;
}

export interface SyncStatus {
  signedIn: boolean;
  email: string | null;
  url: string | null;
  lastAt: number | null;
  lastError: string | null;
  running: boolean;
}

export interface SyncReport {
  pulled: number;
  pushed: number;
  conflicts: number;
  audioUp: number;
  audioDown: number;
  changedPages: string[];
}

export interface Category {
  id: string;
  name: string;
  position: number;
}

export interface Segment {
  id: number;
  startMs: number;
  endMs: number;
  text: string;
  edited: boolean;
}

export interface Task {
  id: string;
  pageId: string | null;
  pageTitle: string | null;
  recordingId: string | null;
  text: string;
  done: boolean;
  due: string | null;
  owner: string | null;
  atMs: number | null;
  generated: boolean;
  createdAt: number;
}

export interface Question {
  id: string;
  pageId: string | null;
  kind: "mcq" | "short" | "explain" | "flashcard";
  prompt: string;
  choices: string[];
  answer: string;
  atMs: number | null;
}

export interface PageBundle {
  page: Page;
  recording: Recording | null;
  segments: Segment[];
  tasks: Task[];
  questions: Question[];
  audioPath: string | null;
}

export interface Recipe {
  id: string;
  name: string;
  description: string;
}

export interface DownloadEvent {
  id: string;
  got: number;
  total: number;
  done: boolean;
  error: string | null;
}

export interface ModelStatus {
  id: string;
  label: string;
  file: string;
  sizeMb: number;
  note: string;
  installed: boolean;
}

export interface CardInfo {
  root: string;
  files: number;
  newFiles: number;
  newBytes: number;
  status: RecorderStatus | null;
}

// The recorder's own battery estimate, written to STATUS.TXT when plugged in.
export interface RecorderStatus {
  batteryPercent: number;
  batteryMahLeft: number;
  batteryMah: number;
  recordMinutesLeft: number;
  boot: number;
}

export type ImportOutcome =
  | { result: "imported"; recordingId: string; name: string }
  | { result: "duplicate"; name: string }
  | { result: "failed"; name: string; error: string };

export interface ProviderCheck {
  ok: boolean;
  label: string;
  detail: string;
}

export interface AppInfo {
  version: string;
  libraryPath: string;
  gpuBuild: boolean;
  pendingJobs: number;
}

export interface JobEvent {
  recordingId: string;
  status: Status;
  progress: number;
  error: string | null;
}

export interface TaskPatch {
  text?: string;
  done?: boolean;
  due?: string;
  owner?: string;
}

export type Settings = Record<string, string>;

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  getSettings: () => invoke<Settings>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  listRecipes: () => invoke<Recipe[]>("list_recipes"),

  openPage: (pageId: string) => invoke<PageBundle>("open_page", { pageId }),
  listPages: () => invoke<PageSummary[]>("list_pages"),
  listCategories: () => invoke<Category[]>("list_categories"),
  createCategory: (name: string) => invoke<Category>("create_category", { name }),
  renameCategory: (id: string, name: string) => invoke<void>("rename_category", { id, name }),
  deleteCategory: (id: string) => invoke<void>("delete_category", { id }),
  setPageCategory: (pageId: string, categoryId: string | null) => invoke<void>("set_page_category", { pageId, categoryId }),
  dismissCategorySuggestion: (pageId: string) => invoke<void>("dismiss_category_suggestion", { pageId }),
  suggestPageCategory: (pageId: string) => invoke<string | null>("suggest_page_category", { pageId }),
  createPage: (title: string, parentId: string | null = null) => invoke<Page>("create_page", { title, parentId }),
  updatePageTitle: (id: string, title: string) => invoke<void>("update_page_title", { id, title }),
  updatePageIcon: (id: string, icon: string | null) => invoke<void>("update_page_icon", { id, icon }),
  updatePageContent: (id: string, content: string, byUser: boolean) =>
    invoke<void>("update_page_content", { id, content, byUser }),
  resetPageNotes: (id: string) => invoke<void>("reset_page_notes", { id }),
  deletePage: (id: string) => invoke<void>("delete_page", { id }),

  listRecordings: () => invoke<Recording[]>("list_recordings"),
  deleteRecording: (id: string) => invoke<void>("delete_recording", { id }),
  regenerate: (id: string, recipe: string | null, resetNotes: boolean) =>
    invoke<void>("regenerate", { id, recipe, resetNotes }),
  retry: (id: string) => invoke<void>("retry", { id }),
  retranscribe: (id: string) => invoke<void>("retranscribe", { id }),
  setRecordedAt: (id: string, at: number | null) => invoke<void>("set_recorded_at", { id, at }),
  updateSegment: (id: number, text: string) => invoke<void>("update_segment", { id, text }),

  listTasks: () => invoke<Task[]>("list_tasks"),
  addTask: (pageId: string | null, text: string) => invoke<Task>("add_task", { pageId, text }),
  updateTask: (id: string, patch: TaskPatch) => invoke<void>("update_task", { id, patch }),
  deleteTask: (id: string) => invoke<void>("delete_task", { id }),
  deleteQuestion: (id: string) => invoke<void>("delete_question", { id }),

  importPaths: (paths: string[]) => invoke<ImportOutcome[]>("import_paths", { paths }),
  scanCards: () => invoke<CardInfo[]>("scan_cards"),
  importCard: (root: string) => invoke<ImportOutcome[]>("import_card", { root }),

  listModels: () => invoke<ModelStatus[]>("list_models"),
  downloadModel: (id: string) => invoke<void>("download_model", { id }),
  installModelFile: (id: string, path: string) => invoke<void>("install_model_file", { id, path }),
  cancelModelDownload: (id: string) => invoke<void>("cancel_model_download", { id }),
  deleteModel: (id: string) => invoke<void>("delete_model", { id }),
  deleteAllModels: () => invoke<void>("delete_all_models"),
  ollamaStatus: () => invoke<OllamaStatus>("ollama_status"),
  setupOllama: () => invoke<void>("setup_ollama"),
  cancelOllamaSetup: () => invoke<void>("cancel_ollama_setup"),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
  syncStatus: () => invoke<SyncStatus>("sync_status"),
  syncLogin: (url: string, email: string, password: string, code: string | null, signup: boolean) =>
    invoke<SyncStatus>("sync_login", { url, email, password, code, signup }),
  syncLogout: () => invoke<SyncStatus>("sync_logout"),
  syncNow: () => invoke<SyncReport | null>("sync_now"),
  logError: (message: string) => invoke<void>("log_frontend_error", { message }),
  checkLlm: () => invoke<ProviderCheck>("check_llm"),
  findClaudeCode: () => invoke<string | null>("find_claude_code"),
};

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
