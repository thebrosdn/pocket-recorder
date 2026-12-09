import { useEffect, useState } from "react";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";
import { CheckCircle2, Download, FolderOpen, RefreshCw, Trash2, X, XCircle } from "lucide-react";
import { api, errorText, OllamaSetupEvent, OllamaStatus, ProviderCheck, SyncStatus, UpdateProgress } from "../api";
import { dateTime } from "../format";
import { useApp } from "../App";
import { applyTheme, storedTheme, THEMES } from "../theme";

const LANGUAGES: [string, string][] = [
  ["auto", "Detect automatically"],
  ["en", "English"],
  ["es", "Spanish"],
  ["fr", "French"],
  ["de", "German"],
  ["it", "Italian"],
  ["pt", "Portuguese"],
  ["zh", "Chinese"],
  ["ja", "Japanese"],
  ["ko", "Korean"],
  ["hi", "Hindi"],
  ["ar", "Arabic"],
];

export default function SettingsView() {
  const { settings, setSetting, models, refreshModels, info, toast, downloads, startDownload } = useApp();
  const [check, setCheck] = useState<ProviderCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [claudePath, setClaudePath] = useState<string | null | undefined>(undefined);

  const s = (k: string, d = "") => settings[k] ?? d;
  const provider = s("llm.provider", "claude-code");
  const modelId = s("whisper.model", "large-v3-turbo-q5");

  useEffect(() => {
    api.findClaudeCode().then(setClaudePath);
  }, [settings["claudeCode.path"]]);

  // Pick up model files that finished while this page was closed.
  useEffect(() => {
    refreshModels();
  }, [refreshModels]);

  async function useLocalFile(id: string) {
    const picked = await open({ multiple: false, filters: [{ name: "Whisper model", extensions: ["bin"] }] });
    if (!picked || Array.isArray(picked)) return;
    try {
      await api.installModelFile(id, picked);
      toast("Speech model installed.", "success");
    } catch (e) {
      toast(errorText(e), "error");
    }
    refreshModels();
  }

  async function removeModel(id: string, label: string) {
    if (!(await ask(`Remove the ${label} speech model from this PC? You can download it again later.`, { title: "Remove model", kind: "warning" })))
      return;
    try {
      await api.deleteModel(id);
      toast(`${label} removed.`, "success");
    } catch (e) {
      toast(errorText(e), "error");
    }
    refreshModels();
  }

  async function removeAll() {
    if (!(await ask("Remove every downloaded speech model? Recordings can't be transcribed until you download one again.", { title: "Remove all models", kind: "warning" })))
      return;
    try {
      await api.deleteAllModels();
      toast("All speech models removed.", "success");
    } catch (e) {
      toast(errorText(e), "error");
    }
    refreshModels();
  }

  async function runCheck() {
    setChecking(true);
    setCheck(null);
    try {
      setCheck(await api.checkLlm());
    } catch (e) {
      setCheck({ ok: false, label: "", detail: errorText(e) });
    }
    setChecking(false);
  }

  const save = (k: string) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>) => {
    setCheck(null);
    setSetting(k, e.target.value);
  };

  return (
    <div className="mx-auto max-w-3xl px-14 py-12">
      <h1 className="text-3xl font-bold text-stone-900">Settings</h1>

      <Group title="Appearance">
        <div className="flex flex-wrap gap-3">
          {THEMES.map((t) => {
            const active = (settings["ui.theme"] ?? storedTheme()) === t.id;
            return (
              <button
                key={t.id}
                onClick={() => {
                  applyTheme(t.id);
                  setSetting("ui.theme", t.id);
                }}
                className={`flex w-28 flex-col items-center gap-2 rounded-lg border p-2 text-sm ${
                  active ? "border-stone-900 text-stone-900" : "border-stone-200 text-stone-600 hover:border-stone-400"
                }`}
              >
                <span className="flex h-12 w-full overflow-hidden rounded-md border border-stone-200">
                  <span className="flex-1" style={{ background: t.swatch[0] }} />
                  <span className="w-1/3" style={{ background: t.swatch[1] }} />
                </span>
                {t.label}
              </button>
            );
          })}
        </div>
      </Group>

      <Group title="Transcription" note="Runs on this PC with whisper.cpp. Audio never leaves your computer.">
        <div className="space-y-2">
          {models.map((m) => {
            const dl = downloads[m.id];
            return (
              <div key={m.id}>
              <label
                className={`flex items-center gap-3 rounded-lg border px-3 py-2 ${modelId === m.id ? "border-stone-900" : "border-stone-200"}`}
              >
                <input type="radio" name="model" checked={modelId === m.id} onChange={() => setSetting("whisper.model", m.id)} />
                <div className="flex-1">
                  <div className="font-medium text-stone-900">{m.label}</div>
                  <div className="text-xs text-stone-500">
                    {m.sizeMb} MB · {m.note}
                  </div>
                </div>
                {m.installed ? (
                  <>
                    <span className="text-xs text-emerald-700">Installed</span>
                    <button
                      title="Remove from this PC"
                      className="icon-btn text-stone-400 hover:text-red-600"
                      onClick={(e) => {
                        e.preventDefault();
                        removeModel(m.id, m.label);
                      }}
                    >
                      <Trash2 size={15} />
                    </button>
                  </>
                ) : dl && !dl.error ? (
                  <>
                    <span className="w-32 text-right text-xs tabular-nums text-stone-500">
                      {Math.min(100, Math.round((dl.got / Math.max(dl.total, 1)) * 100))}% of {Math.round(dl.total / 1e6)} MB
                    </span>
                    <button
                      className="btn"
                      onClick={(e) => {
                        e.preventDefault();
                        api.cancelModelDownload(m.id);
                      }}
                    >
                      <X size={14} /> Cancel
                    </button>
                  </>
                ) : (
                  <button
                    className="btn"
                    onClick={(e) => {
                      e.preventDefault();
                      startDownload(m.id);
                    }}
                  >
                    <Download size={14} /> {dl?.error ? "Try again" : "Download"}
                  </button>
                )}
              </label>
              {dl?.error && !m.installed && (
                <div className="-mt-1 rounded-b-lg border border-t-0 border-red-200 bg-red-50 px-3 py-2 text-xs text-red-800">
                  <div>Download failed: {dl.error}</div>
                  <div className="mt-1 text-stone-700">
                    Or download{" "}
                    <a className="underline" href={modelUrl(m.file)} target="_blank" rel="noreferrer">
                      {m.file}
                    </a>{" "}
                    in your browser, then{" "}
                    <button className="font-medium underline" onClick={() => useLocalFile(m.id)}>
                      choose the downloaded file
                    </button>
                    .
                  </div>
                </div>
              )}
              </div>
            );
          })}
        </div>
        {models.some((m) => m.installed) && (
          <button className="mt-2 text-xs text-stone-500 underline hover:text-red-600" onClick={removeAll}>
            Remove all downloaded speech models
          </button>
        )}
        <Field label="Spoken language">
          <select value={s("whisper.language", "auto")} onChange={save("whisper.language")} className="input">
            {LANGUAGES.map(([v, l]) => (
              <option key={v} value={v}>
                {l}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Vocabulary" hint="Names, course codes and jargon, separated by commas. Helps Whisper spell them right.">
          <textarea
            defaultValue={s("whisper.vocabulary")}
            onBlur={save("whisper.vocabulary")}
            rows={2}
            className="input"
            placeholder="Eigenvalue, MATH1051, Prof. Nguyen"
          />
        </Field>
        {info?.gpuBuild && (
          <label className="mt-3 flex items-center gap-2">
            <input
              type="checkbox"
              checked={s("whisper.gpu", "true") !== "false"}
              onChange={(e) => setSetting("whisper.gpu", String(e.target.checked))}
            />
            Use the graphics card (much faster)
          </label>
        )}
      </Group>

      <Group title="Notes engine" note="Writes the notes, todos and questions from the transcript. Only text is sent, never audio.">
        <div className="space-y-2">
          <Choice
            checked={provider === "claude-code"}
            onChange={() => setSetting("llm.provider", "claude-code")}
            title="Your Claude plan, through Claude Code (recommended)"
            text="Uses your Pro plan's usage, no API bill. Needs Claude Code installed and signed in on this PC."
          />
          <Choice
            checked={provider === "anthropic"}
            onChange={() => setSetting("llm.provider", "anthropic")}
            title="Anthropic API key"
            text="Pay per use. Needed if you ever share this app with someone else."
          />
          <Choice
            checked={provider === "ollama"}
            onChange={() => setSetting("llm.provider", "ollama")}
            title="Ollama on this PC (offline)"
            text="Fully private and free. Notes are weaker than Claude's and need a strong GPU."
          />
        </div>

        {provider === "claude-code" && (
          <>
            <div className="mt-4 rounded-lg bg-stone-50 px-3 py-2 text-sm">
              {claudePath === undefined ? (
                "Looking for Claude Code..."
              ) : claudePath ? (
                <span className="text-stone-700">
                  Found Claude Code at <code className="text-xs">{claudePath}</code>
                </span>
              ) : (
                <span className="text-amber-800">
                  Claude Code was not found. Install it (claude.com/claude-code), run <code>claude</code> once in a terminal to sign
                  in with your Pro account, then press Test.
                </span>
              )}
            </div>
            <Field label="Model for notes">
              <select value={s("claudeCode.model", "sonnet")} onChange={save("claudeCode.model")} className="input">
                <option value="sonnet">Sonnet (recommended, lighter on your plan)</option>
                <option value="opus">Opus (best notes, uses more of your plan)</option>
                <option value="haiku">Haiku (fastest)</option>
              </select>
            </Field>
            <Field label="Claude Code location" hint="Leave empty to find it automatically.">
              <input defaultValue={s("claudeCode.path")} onBlur={save("claudeCode.path")} className="input" placeholder="C:\Users\you\.local\bin\claude.exe" />
            </Field>
          </>
        )}

        {provider === "anthropic" && (
          <>
            <Field label="API key" hint="Stored in your library database on this PC.">
              <input type="password" defaultValue={s("anthropic.apiKey")} onBlur={save("anthropic.apiKey")} className="input" placeholder="sk-ant-..." />
            </Field>
            <Field label="Model">
              <input defaultValue={s("anthropic.model", "claude-sonnet-5-5")} onBlur={save("anthropic.model")} className="input" />
            </Field>
          </>
        )}

        {provider === "ollama" && (
          <>
            <OllamaSetup modelSetting={s("ollama.model", "qwen3:14b")} />
            <Field label="Ollama address">
              <input defaultValue={s("ollama.url", "http://localhost:11434")} onBlur={save("ollama.url")} className="input" />
            </Field>
            <Field label="Model" hint="Set up Ollama above downloads it. qwen3:14b fits a 12 GB graphics card.">
              <input defaultValue={s("ollama.model", "qwen3:14b")} onBlur={save("ollama.model")} className="input" />
            </Field>
          </>
        )}

        <Field label="Extra instructions for every recording" hint="For example: I study second-year engineering at Monash; use SI units.">
          <textarea defaultValue={s("notes.extraInstructions")} onBlur={save("notes.extraInstructions")} rows={2} className="input" />
        </Field>

        <div className="mt-4 flex items-center gap-3">
          <button onClick={runCheck} disabled={checking} className="btn">
            {checking ? "Testing..." : "Test notes engine"}
          </button>
          {check && (
            <span className={`flex items-center gap-1.5 text-sm ${check.ok ? "text-emerald-700" : "text-red-700"}`}>
              {check.ok ? <CheckCircle2 size={16} /> : <XCircle size={16} />} {check.detail}
            </span>
          )}
        </div>
      </Group>

      <Group title="Recorder">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={s("import.autoCard", "true") !== "false"}
            onChange={(e) => setSetting("import.autoCard", String(e.target.checked))}
          />
          Import new recordings automatically when the recorder's card is plugged in
        </label>
        <p className="mt-2 text-sm text-stone-500">
          Over Wi-Fi: press PWR on the recorder, join the PocketRec-XXXX network on this PC, then press "From recorder Wi-Fi" in the
          Inbox. Files stay on the card; delete them from the recorder's page when you're happy.
        </p>
      </Group>

      <AccountSync />

      <Updates />

      <Group title="Library">
        <div className="flex items-center justify-between gap-3 text-sm">
          <code className="truncate text-stone-600">{info?.libraryPath}</code>
          {info && (
            <button className="btn shrink-0" onClick={() => revealItemInDir(info.libraryPath)}>
              <FolderOpen size={14} /> Open
            </button>
          )}
        </div>
        <p className="mt-2 text-sm text-stone-500">
          One SQLite file plus your audio. Back up this folder to keep everything. Version {info?.version}
          {info?.gpuBuild ? ", GPU build" : ", CPU build"}.
        </p>
      </Group>
    </div>
  );
}

function modelUrl(file: string) {
  return `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/${file}`;
}

function Group({ title, note, children }: { title: string; note?: string; children: React.ReactNode }) {
  return (
    <section className="mt-10">
      <h2 className="text-lg font-semibold text-stone-900">{title}</h2>
      {note && <p className="mb-4 text-sm text-stone-500">{note}</p>}
      {!note && <div className="mb-3" />}
      {children}
    </section>
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <label className="mt-4 block">
      <div className="mb-1 text-sm font-medium text-stone-700">{label}</div>
      {children}
      {hint && <div className="mt-1 text-xs text-stone-500">{hint}</div>}
    </label>
  );
}

function Choice({ checked, onChange, title, text }: { checked: boolean; onChange: () => void; title: string; text: string }) {
  return (
    <label className={`flex gap-3 rounded-lg border px-3 py-2 ${checked ? "border-stone-900" : "border-stone-200"}`}>
      <input type="radio" checked={checked} onChange={onChange} className="mt-1" />
      <div>
        <div className="font-medium text-stone-900">{title}</div>
        <div className="text-xs text-stone-500">{text}</div>
      </div>
    </label>
  );
}

/** Daniel's sync server; the field under "Sync server" can point elsewhere. */
const DEFAULT_SYNC_URL = "https://pocketrec-sync.thebrosdn.workers.dev";

function AccountSync() {
  const { toast } = useApp();
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [url, setUrl] = useState(DEFAULT_SYNC_URL);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [mode, setMode] = useState<"signin" | "signup">("signin");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.syncStatus().then((s) => {
      setStatus(s);
      if (s.url) setUrl(s.url);
      if (s.email) setEmail(s.email);
    });
    const un = listen<SyncStatus>("sync-status", (e) => setStatus(e.payload));
    return () => {
      un.then((f) => f());
    };
  }, []);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setStatus(await api.syncLogin(url, email, password, mode === "signup" ? code : null, mode === "signup"));
      setPassword("");
      setCode("");
      toast(mode === "signup" ? "Account created. Syncing now." : "Signed in. Syncing now.", "success");
    } catch (err) {
      setError(errorText(err));
    }
    setBusy(false);
  }

  async function syncNow() {
    setError(null);
    setStatus((s) => (s ? { ...s, running: true } : s));
    try {
      const r = await api.syncNow();
      if (r && r.conflicts > 0)
        toast(`${r.conflicts} change${r.conflicts === 1 ? " was" : "s were"} made on both PCs. This PC's version was kept.`, "info");
    } catch (err) {
      setError(errorText(err));
    }
    setStatus(await api.syncStatus());
  }

  async function signOut() {
    if (!(await ask("Sign out of sync on this PC? Your notes stay here.", { title: "Sign out", kind: "warning" }))) return;
    setStatus(await api.syncLogout());
  }

  if (!status) return null;

  if (status.signedIn)
    return (
      <Group title="Account & sync" note="Your pages, subjects, notes, transcripts, todos and questions sync between your PCs every 30 seconds.">
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <span className="flex items-center gap-1.5 text-stone-700">
            <CheckCircle2 size={16} className="text-emerald-600" /> Signed in as <strong>{status.email}</strong>
          </span>
          <button className="btn" onClick={syncNow} disabled={status.running}>
            <RefreshCw size={14} className={status.running ? "animate-spin" : ""} />
            {status.running ? "Syncing..." : "Sync now"}
          </button>
          <button className="btn" onClick={signOut}>
            Sign out
          </button>
        </div>
        <p className="mt-2 text-sm text-stone-500">
          {status.lastAt ? `Last synced ${dateTime(status.lastAt)}.` : "Not synced yet."} Audio is shared for 7 days, then only the notes
          and transcript stay in sync.
        </p>
        {(error ?? status.lastError) && <p className="mt-2 text-sm text-red-700">{error ?? status.lastError}</p>}
      </Group>
    );

  return (
    <Group title="Account & sync" note="Sign in to keep your notes the same on every PC you use.">
      {status.lastError && <p className="mb-2 text-sm text-red-700">{status.lastError}</p>}
      <form onSubmit={submit} className="max-w-md">
        <Field label="Email">
          <input className="input" type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </Field>
        <Field label="Password" hint={mode === "signup" ? "At least 8 characters." : undefined}>
          <input
            className="input"
            type="password"
            autoComplete={mode === "signup" ? "new-password" : "current-password"}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
          />
        </Field>
        {mode === "signup" && (
          <Field label="Sign-up code" hint="The code set on your sync server, so strangers can't make accounts.">
            <input className="input" value={code} onChange={(e) => setCode(e.target.value)} required />
          </Field>
        )}
        <details className="mt-4 text-sm" open={!url}>
          <summary className="cursor-pointer text-stone-500">Sync server</summary>
          <Field label="Server address" hint="Your Cloudflare Worker, for example https://pocketrec-sync.you.workers.dev">
            <input className="input" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://..." required />
          </Field>
        </details>
        <div className="mt-4 flex items-center gap-3">
          <button className="btn btn-primary" type="submit" disabled={busy}>
            {busy ? "Please wait..." : mode === "signup" ? "Create account" : "Sign in"}
          </button>
          <button type="button" className="text-sm text-stone-500 underline" onClick={() => setMode(mode === "signup" ? "signin" : "signup")}>
            {mode === "signup" ? "I already have an account" : "Create an account"}
          </button>
        </div>
        {error && <p className="mt-2 text-sm text-red-700">{error}</p>}
      </form>
    </Group>
  );
}

function Updates() {
  const { info, update, setUpdate, toast } = useApp();
  const [state, setState] = useState<"idle" | "checking" | "latest" | "installing">("idle");
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const un = listen<UpdateProgress>("update-progress", (e) => setProgress(e.payload));
    return () => {
      un.then((f) => f());
    };
  }, []);

  async function check() {
    setState("checking");
    setError(null);
    try {
      const u = await api.checkUpdate();
      setUpdate(u);
      setState(u ? "idle" : "latest");
    } catch (e) {
      setError(errorText(e));
      setState("idle");
    }
  }

  async function install() {
    setState("installing");
    setError(null);
    setProgress(null);
    try {
      // The app closes and reopens on the new version when this succeeds.
      await api.installUpdate();
    } catch (e) {
      setError(errorText(e));
      toast(errorText(e), "error");
      setState("idle");
    }
  }

  const pct = progress?.total ? Math.min(100, Math.round((progress.got / progress.total) * 100)) : null;

  return (
    <Group title="Updates">
      <div className="flex flex-wrap items-center gap-3 text-sm">
        <span className="text-stone-700">You have version {info?.version ?? "..."}.</span>
        {update ? (
          <button className="btn btn-primary" onClick={install} disabled={state === "installing"}>
            <Download size={14} />
            {state === "installing"
              ? pct != null
                ? `Downloading ${pct}%`
                : "Downloading..."
              : `Install version ${update.version}`}
          </button>
        ) : (
          <button className="btn" onClick={check} disabled={state === "checking"}>
            <RefreshCw size={14} className={state === "checking" ? "animate-spin" : ""} />
            {state === "checking" ? "Checking..." : "Check for updates"}
          </button>
        )}
        {state === "latest" && (
          <span className="flex items-center gap-1.5 text-emerald-700">
            <CheckCircle2 size={16} /> You have the latest version.
          </span>
        )}
      </div>
      {update?.notes && <p className="mt-2 whitespace-pre-wrap text-sm text-stone-500">{update.notes}</p>}
      {state === "installing" && (
        <p className="mt-2 text-sm text-stone-500">The app closes, installs the update and opens again by itself. Your library is kept.</p>
      )}
      {error && <p className="mt-2 text-sm text-red-700">{error}</p>}
    </Group>
  );
}

function OllamaSetup({ modelSetting }: { modelSetting: string }) {
  const { toast } = useApp();
  const [status, setStatus] = useState<OllamaStatus | null>(null);
  const [ev, setEv] = useState<OllamaSetupEvent | null>(null);
  const busy = ev != null && !ev.done;

  const refresh = () => api.ollamaStatus().then(setStatus).catch(() => setStatus(null));

  useEffect(() => {
    refresh();
  }, [modelSetting]);

  useEffect(() => {
    const un = listen<OllamaSetupEvent>("ollama-setup", (e) => {
      const d = e.payload;
      setEv(d);
      if (d.done) {
        if (!d.error) toast("Ollama is set up and ready.", "success");
        else if (d.error !== "Cancelled") toast(d.error, "error");
        refresh();
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [toast]);

  async function start() {
    setEv({ done: false, error: null, detail: "Checking Ollama" });
    try {
      await api.setupOllama();
    } catch (e) {
      setEv({ done: true, error: errorText(e) });
    }
  }

  const ready = status?.running && status.modelReady;
  const pct = ev?.total ? Math.min(100, Math.round(((ev.got ?? 0) / ev.total) * 100)) : null;

  return (
    <div className="mt-4 rounded-lg bg-stone-50 px-3 py-3 text-sm">
      <div className="flex flex-wrap items-center gap-3">
        <span className="flex-1 text-stone-700">
          {!status
            ? "Checking Ollama..."
            : ready
              ? `Ollama is running and ${status.model} is downloaded.`
              : !status.installed
                ? `Ollama isn't installed. One click installs it and downloads ${status.model} (about 9 GB for qwen3:14b).`
                : !status.running
                  ? "Ollama is installed but not running."
                  : `Ollama is running, but ${status.model} isn't downloaded yet.`}
        </span>
        {busy ? (
          <button className="btn" onClick={() => api.cancelOllamaSetup()}>
            <X size={14} /> Cancel
          </button>
        ) : (
          status &&
          !ready && (
            <button className="btn btn-primary" onClick={start}>
              <Download size={14} /> {status.installed ? "Finish setting up" : "Set up Ollama"}
            </button>
          )
        )}
      </div>
      {busy && (
        <div className="mt-2 text-xs tabular-nums text-stone-500">
          {ev?.detail ?? "Working"}
          {pct != null && ` · ${pct}% of ${((ev?.total ?? 0) / 1e9).toFixed(1)} GB`}
        </div>
      )}
      {ev?.done && ev.error && ev.error !== "Cancelled" && <div className="mt-2 text-xs text-red-700">{ev.error}</div>}
    </div>
  );
}
