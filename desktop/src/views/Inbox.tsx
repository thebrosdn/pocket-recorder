import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Download, FolderOpen, HardDrive, Wifi } from "lucide-react";
import { api, errorText } from "../api";
import { useApp } from "../App";
import { dateTime, duration } from "../format";
import StatusBadge from "../components/StatusBadge";
import JobProgress from "../components/JobProgress";

const AUDIO = ["wav", "mp3", "m4a", "aac", "mp4", "flac", "ogg", "oga", "opus", "webm"];

export default function Inbox() {
  const { recordings, go, importFiles, cards, models, settings, toast, reportImport, refresh } = useApp();
  const [busy, setBusy] = useState<string | null>(null);

  const modelId = settings["whisper.model"] || "large-v3-turbo-q5";
  const model = models.find((m) => m.id === modelId);
  const needsModel = model && !model.installed;
  const newOnCard = cards.filter((c) => c.newFiles > 0);

  async function pickFiles() {
    const picked = await open({ multiple: true, filters: [{ name: "Audio", extensions: AUDIO }] });
    if (picked) importFiles(Array.isArray(picked) ? picked : [picked]);
  }

  async function fromCard(root: string) {
    setBusy("card");
    try {
      reportImport(await api.importCard(root));
    } catch (e) {
      toast(errorText(e), "error");
    }
    setBusy(null);
    refresh();
  }

  async function fromWifi() {
    setBusy("wifi");
    try {
      const out = await api.wifiImport();
      if (!out.length) toast("The recorder has nothing new.", "info");
      reportImport(out);
    } catch (e) {
      toast(errorText(e), "error");
    }
    setBusy(null);
    refresh();
  }

  return (
    <div className="mx-auto max-w-4xl px-10 py-10">
      <div className="mb-6 flex items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold text-stone-900">Inbox</h1>
          <p className="mt-1 text-stone-500">Every recording becomes a page of notes, todos and practice questions.</p>
        </div>
        <div className="flex gap-2">
          <button onClick={fromWifi} disabled={!!busy} className="btn">
            <Wifi size={15} /> {busy === "wifi" ? "Downloading..." : "From recorder Wi-Fi"}
          </button>
          <button onClick={pickFiles} className="btn-primary">
            <FolderOpen size={15} /> Import audio
          </button>
        </div>
      </div>

      {needsModel && (
        <div className="mb-4 flex items-center justify-between rounded-xl border border-amber-200 bg-amber-50 px-4 py-3">
          <div>
            <div className="font-medium text-amber-900">Download the speech model to start transcribing</div>
            <div className="text-sm text-amber-800">
              {model.label}, {model.sizeMb} MB, one time. Recordings wait in the queue until it is ready.
            </div>
          </div>
          <button onClick={() => go({ view: "settings" })} className="btn">
            <Download size={15} /> Open settings
          </button>
        </div>
      )}

      {newOnCard.map((c) => (
        <div key={c.root} className="mb-4 flex items-center justify-between rounded-xl border border-sky-200 bg-sky-50 px-4 py-3">
          <div className="flex items-center gap-3 text-sky-900">
            <HardDrive size={18} />
            <span>
              Recorder card at <b>{c.root}</b> has {c.newFiles} new recording{c.newFiles > 1 ? "s" : ""}.
            </span>
          </div>
          <button onClick={() => fromCard(c.root)} disabled={!!busy} className="btn">
            {busy === "card" ? "Importing..." : "Import now"}
          </button>
        </div>
      ))}

      {recordings.length === 0 ? (
        <div className="rounded-2xl border-2 border-dashed border-stone-200 px-8 py-16 text-center text-stone-500">
          <p className="text-lg font-medium text-stone-700">No recordings yet</p>
          <p className="mx-auto mt-2 max-w-md">
            Put the recorder's microSD card in a card reader, join its Wi-Fi and press "From recorder Wi-Fi", or drop
            any audio file (a phone memo works) onto this window.
          </p>
        </div>
      ) : (
        <div className="divide-y divide-stone-100 rounded-xl border border-stone-200">
          {recordings.map((r) => (
            <button
              key={r.id}
              onClick={() => go({ view: "page", pageId: r.pageId })}
              className="flex w-full items-center gap-4 px-4 py-3 text-left hover:bg-stone-50"
            >
              <div className="min-w-0 flex-1">
                <div className="truncate font-medium text-stone-900">{r.title || r.sourceName}</div>
                <div className="mt-0.5 truncate text-sm text-stone-500">
                  {r.summary ?? `${r.sourceName} · imported ${dateTime(r.importedAt)}`}
                </div>
                <JobProgress r={r} compact />
              </div>
              <div className="flex shrink-0 flex-col items-end gap-1">
                <StatusBadge r={r} />
                <div className="text-xs text-stone-400">
                  {dateTime(r.recordedAt ?? r.importedAt)}
                  {r.durationMs ? ` · ${duration(r.durationMs)}` : ""}
                </div>
              </div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
