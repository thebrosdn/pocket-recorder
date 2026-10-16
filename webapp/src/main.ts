import "./style.css";
import { deleteRec, getAudio, getRec, listRecs, updateRec, type Rec } from "./db";
import { importFiles } from "./importer";
import { enqueue, isQueued, onChange, recoverInterrupted } from "./processor";
import { hasKeys, loadSettings, saveSettings } from "./settings";
import { stamp } from "./transcribe";

const app = document.getElementById("app")!;
let audioUrl: string | null = null;
let rerender: (() => void) | null = null;

// ---------------------------------------------------------------- helpers

const esc = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

function duration(sec: number): string {
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  return h ? `${h} h ${m} min` : m ? `${m} min` : `${s % 60} s`;
}

const day = (t: number) =>
  new Date(t).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric" });

const titleOf = (r: Rec) => r.notes?.title ?? `Recording ${r.name.replace(/\.wav$/i, "")}`;

const ICON = {
  gear: `<svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>`,
  back: `<svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>`,
};

function statusChip(r: Rec): string {
  if (r.status === "working" || isQueued(r.id)) return `<span class="chip work">${esc(r.progress ?? "Queued")}</span>`;
  if (r.status === "error") return `<span class="chip err">Needs attention</span>`;
  if (r.status === "new") return `<span class="chip">Not transcribed</span>`;
  return "";
}

function toast(msg: string): void {
  const t = document.createElement("div");
  t.className = "toast";
  t.textContent = msg;
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 3200);
}

function markdown(r: Rec): string {
  const n = r.notes!;
  const lines = [
    `# ${n.title}`,
    "",
    `${day(r.importedAt)} · ${duration(r.duration)}`,
    "",
    "## Summary",
    "",
    n.summary,
    "",
    "## Key points",
    "",
    ...n.key_points.map((p) => `- ${p}`),
    "",
    "## Action items",
    "",
    ...(n.action_items.length ? n.action_items.map((a, i) => `- [${r.checked?.[i] ? "x" : " "}] ${a}`) : ["None."]),
  ];
  return lines.join("\n");
}

// ---------------------------------------------------------------- home

async function renderHome(): Promise<void> {
  const settings = loadSettings();
  app.innerHTML = `
    <header class="top">
      <h1>PocketRec</h1>
      <a class="iconbtn" href="#/settings" aria-label="Settings">${ICON.gear}</a>
    </header>
    ${hasKeys(settings) ? "" : `<a class="banner" href="#/settings">Add your API keys in Settings to start transcribing.</a>`}
    <label class="btn pri">Import recordings
      <input id="file" type="file" multiple accept=".zip,.wav,application/zip,audio/wav,audio/x-wav" hidden>
    </label>
    <div id="bulk"></div>
    <input id="search" class="search" type="search" placeholder="Search notes" hidden>
    <ul id="list" class="recs"></ul>`;

  const search = app.querySelector<HTMLInputElement>("#search")!;
  app.querySelector<HTMLInputElement>("#file")!.onchange = async (e) => {
    const input = e.target as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = "";
    if (!files.length) return;
    toast("Importing…");
    const res = await importFiles(files);
    const parts = [`Imported ${res.added}`];
    if (res.skipped) parts.push(`${res.skipped} already here`);
    toast(parts.join(", ") + (res.errors.length ? `. ${res.errors[0]}` : ""));
    await drawList();
  };
  search.oninput = () => void drawList();

  async function drawList(): Promise<void> {
    const recs = (await listRecs()).sort((a, b) => b.importedAt - a.importedAt);
    const q = search.value.trim().toLowerCase();
    search.hidden = recs.length < 6;
    const shown = q
      ? recs.filter((r) =>
          [titleOf(r), r.notes?.summary ?? "", ...(r.segments ?? []).map((s) => s.text)].join(" ").toLowerCase().includes(q),
        )
      : recs;

    const pending = recs.filter((r) => (r.status === "new" || r.status === "error") && !isQueued(r.id));
    const bulk = app.querySelector("#bulk")!;
    bulk.innerHTML = pending.length
      ? `<button class="btn sec" id="all">Transcribe ${pending.length} recording${pending.length > 1 ? "s" : ""}</button>`
      : "";
    bulk.querySelector<HTMLButtonElement>("#all")?.addEventListener("click", () => enqueue(pending.map((r) => r.id)));

    const list = app.querySelector("#list")!;
    if (!recs.length) {
      list.innerHTML = `<li class="empty">
        <b>No recordings yet</b>
        <ol>
          <li>On the recorder, press <b>PWR</b> once. The LED double-blinks.</li>
          <li>On your phone, join the <b>PocketRec</b> Wi-Fi.</li>
          <li>Follow the recorder's page to save a ZIP, then come back here and tap <b>Import</b>.</li>
        </ol></li>`;
      return;
    }
    list.innerHTML = shown
      .map(
        (r) => `<li><a class="rec" href="#/r/${r.id}">
          <div class="rt">${esc(titleOf(r))}</div>
          <div class="rm">${day(r.importedAt)} · ${duration(r.duration)} ${statusChip(r)}</div>
          ${r.notes ? `<p class="rs">${esc(r.notes.summary)}</p>` : ""}
        </a></li>`,
      )
      .join("") || `<li class="empty">Nothing matches “${esc(q)}”.</li>`;
  }

  rerender = () => void drawList();
  await drawList();
}

// ---------------------------------------------------------------- detail

async function renderDetail(id: string): Promise<void> {
  const rec = await getRec(id);
  if (!rec) {
    location.hash = "#/";
    return;
  }
  const audio = await getAudio(id);
  if (audioUrl) URL.revokeObjectURL(audioUrl);
  audioUrl = audio ? URL.createObjectURL(audio) : null;

  // The audio element is created once so updates below never interrupt playback.
  app.innerHTML = `
    <header class="top">
      <a class="iconbtn" href="#/" aria-label="Back">${ICON.back}</a>
    </header>
    <div id="head"></div>
    ${audioUrl ? `<audio id="player" controls preload="metadata" src="${audioUrl}"></audio>` : ""}
    <div id="body"></div>`;
  const player = app.querySelector<HTMLAudioElement>("#player");

  async function draw(): Promise<void> {
    const r = await getRec(id);
    if (!r) return;
    app.querySelector("#head")!.innerHTML = `
      <h1 class="title">${esc(titleOf(r))}</h1>
      <p class="meta">${day(r.importedAt)} · ${duration(r.duration)} · ${esc(r.name)}</p>`;

    const body = app.querySelector("#body")!;
    const working = r.status === "working" || isQueued(r.id);
    let html = "";
    if (working) {
      html += `<div class="card working"><span class="spin"></span>${esc(r.progress ?? "Queued…")}
        <p class="hint">Keep this app open until it finishes.</p></div>`;
    } else if (r.status === "error") {
      html += `<div class="card errcard"><b>Something went wrong</b><p>${esc(r.error ?? "")}</p>
        <button class="btn pri" data-act="process">Retry</button></div>`;
    } else if (r.status === "new") {
      html += `<button class="btn pri" data-act="process">Transcribe and write notes</button>`;
    }

    if (r.notes) {
      const n = r.notes;
      html += `
        <section><h2>Summary</h2><p>${esc(n.summary)}</p></section>
        ${n.key_points.length ? `<section><h2>Key points</h2><ul class="points">${n.key_points.map((p) => `<li>${esc(p)}</li>`).join("")}</ul></section>` : ""}
        <section><h2>Action items</h2>${
          n.action_items.length
            ? `<ul class="todo">${n.action_items
                .map(
                  (a, i) =>
                    `<li><label><input type="checkbox" data-todo="${i}" ${r.checked?.[i] ? "checked" : ""}><span>${esc(a)}</span></label></li>`,
                )
                .join("")}</ul>`
            : `<p class="hint">None mentioned.</p>`
        }</section>`;
    }

    if (r.segments?.length) {
      html += `<details class="transcript"><summary>Transcript</summary>${r.segments
        .map((s) => `<p><button class="ts" data-t="${s.start}">${stamp(s.start)}</button>${esc(s.text)}</p>`)
        .join("")}</details>`;
    }

    html += `<div class="actions">
      ${r.notes ? `<button class="btn sec" data-act="copy">Copy notes</button>` : ""}
      ${r.notes && "share" in navigator ? `<button class="btn sec" data-act="share">Share</button>` : ""}
      ${r.segments && !working ? `<button class="btn sec" data-act="redo">Rewrite notes</button>` : ""}
      <button class="btn danger" data-act="delete">Delete recording</button>
    </div>`;
    body.innerHTML = html;
  }

  app.querySelector("#body")!.addEventListener("click", async (e) => {
    const el = e.target as HTMLElement;
    const t = el.closest<HTMLElement>("[data-t]");
    if (t && player) {
      player.currentTime = Number(t.dataset.t);
      void player.play();
      return;
    }
    const act = el.closest<HTMLElement>("[data-act]")?.dataset.act;
    const r = await getRec(id);
    if (!act || !r) return;
    if (act === "process") enqueue([id]);
    if (act === "redo") {
      await updateRec(id, { notes: undefined, status: "new" });
      enqueue([id]);
    }
    if (act === "copy") {
      await navigator.clipboard.writeText(markdown(r));
      toast("Notes copied");
    }
    if (act === "share") await navigator.share({ title: r.notes!.title, text: markdown(r) }).catch(() => {});
    if (act === "delete" && confirm("Delete this recording, its transcript and notes from this phone?")) {
      await deleteRec(id);
      location.hash = "#/";
    }
  });

  app.querySelector("#body")!.addEventListener("change", async (e) => {
    const box = e.target as HTMLInputElement;
    if (box.dataset.todo === undefined) return;
    const r = await getRec(id);
    if (!r?.notes) return;
    const checked = r.notes.action_items.map((_, i) => r.checked?.[i] ?? false);
    checked[Number(box.dataset.todo)] = box.checked;
    await updateRec(id, { checked });
  });

  rerender = () => void draw();
  await draw();
}

// ---------------------------------------------------------------- settings

async function renderSettings(): Promise<void> {
  const s = loadSettings();
  const est = await navigator.storage?.estimate?.().catch(() => undefined);
  const persisted = await navigator.storage?.persisted?.().catch(() => false);
  const mb = (b?: number) => (b === undefined ? "?" : `${(b / 1048576).toFixed(0)} MB`);
  const standalone = matchMedia("(display-mode: standalone)").matches || (navigator as any).standalone;

  app.innerHTML = `
    <header class="top">
      <a class="iconbtn" href="#/" aria-label="Back">${ICON.back}</a>
      <h1>Settings</h1><span></span>
    </header>
    <form id="f" class="card">
      <label class="field">OpenAI API key <span class="hint">for Whisper transcription</span>
        <input name="openaiKey" type="password" autocomplete="off" spellcheck="false" value="${esc(s.openaiKey)}" placeholder="sk-…"></label>
      <label class="field">Anthropic API key <span class="hint">for notes from Claude</span>
        <input name="anthropicKey" type="password" autocomplete="off" spellcheck="false" value="${esc(s.anthropicKey)}" placeholder="sk-ant-…"></label>
      <label class="field">Language
        <select name="language">
          ${[
            ["", "Detect automatically"],
            ["en", "English"],
            ["de", "German"],
            ["fr", "French"],
            ["es", "Spanish"],
            ["it", "Italian"],
            ["nl", "Dutch"],
            ["zh", "Chinese"],
            ["ja", "Japanese"],
          ]
            .map(([v, l]) => `<option value="${v}" ${s.language === v ? "selected" : ""}>${l}</option>`)
            .join("")}
        </select></label>
      <button class="btn pri" type="submit">Save</button>
      <p class="hint">Keys are stored only on this phone and sent only to OpenAI and Anthropic.</p>
    </form>
    <div class="card">
      <h2>Storage</h2>
      <p>${mb(est?.usage)} used${est?.quota ? ` of about ${mb(est.quota)}` : ""}.</p>
      ${
        standalone
          ? `<p class="hint">${persisted ? "Storage is protected from automatic clean-up." : ""}</p>`
          : `<p class="hint"><b>Add this app to your Home Screen</b> (Share → Add to Home Screen). Safari can clear data from websites you haven't opened for a while; Home Screen apps are kept.</p>`
      }
    </div>`;

  app.querySelector<HTMLFormElement>("#f")!.onsubmit = (e) => {
    e.preventDefault();
    const d = new FormData(e.target as HTMLFormElement);
    saveSettings({
      openaiKey: String(d.get("openaiKey") ?? "").trim(),
      anthropicKey: String(d.get("anthropicKey") ?? "").trim(),
      language: String(d.get("language") ?? ""),
    });
    toast("Saved");
    location.hash = "#/";
  };
  rerender = null;
}

// ---------------------------------------------------------------- routing

async function route(): Promise<void> {
  rerender = null;
  const h = location.hash;
  if (h.startsWith("#/r/")) await renderDetail(h.slice(4));
  else if (h === "#/settings") await renderSettings();
  else await renderHome();
  window.scrollTo(0, 0);
}

onChange(() => rerender?.());
window.addEventListener("hashchange", () => void route());

await recoverInterrupted();
await route();

if ("serviceWorker" in navigator && import.meta.env.PROD) {
  navigator.serviceWorker.register("./sw.js").catch(() => {});
}
