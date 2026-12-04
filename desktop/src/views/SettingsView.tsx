import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";
import { CheckCircle2, Download, FolderOpen, RefreshCw, XCircle } from "lucide-react";
import { api, errorText, ProviderCheck, UpdateProgress } from "../api";
import { useApp } from "../App";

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
                  <span className="text-xs text-emerald-700">Installed</span>
                ) : dl && !dl.error ? (
                  <span className="w-32 text-right text-xs tabular-nums text-stone-500">
                    {Math.min(100, Math.round((dl.got / Math.max(dl.total, 1)) * 100))}% of {Math.round(dl.total / 1e6)} MB
                  </span>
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
            <Field label="Ollama address">
              <input defaultValue={s("ollama.url", "http://localhost:11434")} onBlur={save("ollama.url")} className="input" />
            </Field>
            <Field label="Model" hint="Pull it first, for example: ollama pull qwen3:14b">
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
