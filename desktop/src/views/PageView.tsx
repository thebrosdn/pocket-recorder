import { useCallback, useEffect, useRef, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { ask } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { FolderOpen, MoreHorizontal, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import { api, errorText, PageBundle, Recipe } from "../api";
import { useApp } from "../App";
import { dateTime, duration } from "../format";
import { notesToBlocks } from "../notes";
import AudioPlayer, { PlayerHandle } from "../components/AudioPlayer";
import NotesEditor from "../components/NotesEditor";
import StatusBadge from "../components/StatusBadge";
import JobProgress from "../components/JobProgress";
import TodoList from "../components/TodoList";
import Transcript from "../components/Transcript";
import { Flashcards, Questions } from "../components/Practice";

type Tab = "notes" | "transcript";

export default function PageView({ pageId }: { pageId: string }) {
  const { jobTick, lastJob, refresh, go, toast, categories } = useApp();
  const [suggesting, setSuggesting] = useState(false);
  const [b, setB] = useState<PageBundle | null>(null);
  const [tab, setTab] = useState<Tab>("notes");
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const [menu, setMenu] = useState(false);
  const [nowMs, setNowMs] = useState(0);
  // Remounts the editor when the generated notes are replaced.
  const [editorKey, setEditorKey] = useState(0);
  const player = useRef<PlayerHandle>(null);
  const prevRef = useRef<PageBundle | null>(null);

  const load = useCallback(async () => {
    try {
      const next = await api.openPage(pageId);
      const prev = prevRef.current;
      if (
        prev &&
        ((prev.page.content !== null && next.page.content === null) ||
          prev.recording?.notesJson !== next.recording?.notesJson)
      )
        setEditorKey((k) => k + 1);
      prevRef.current = next;
      setB(next);
    } catch (e) {
      toast(errorText(e), "error");
      go({ view: "inbox" });
    }
  }, [pageId, toast, go]);

  useEffect(() => {
    load();
    api.listRecipes().then(setRecipes);
  }, [load]);

  // Reload, editor included, when another PC changed this page.
  useEffect(() => {
    const un = listen<string[]>("sync-pulled", (e) => {
      if (e.payload.includes(pageId)) load().then(() => setEditorKey((k) => k + 1));
    });
    return () => {
      un.then((f) => f());
    };
  }, [pageId, load]);

  // Reload when this recording's job finishes a step.
  useEffect(() => {
    if (b?.recording && lastJob?.recordingId === b.recording.id) load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [jobTick]);

  if (!b) return null;
  const { page, recording: rec } = b;
  const live = rec && lastJob?.recordingId === rec.id ? { ...rec, ...lastJob } : rec;
  const seek = (ms: number) => player.current?.seek(ms);
  const practice = b.questions.filter((q) => q.kind !== "flashcard");
  const cards = b.questions.filter((q) => q.kind === "flashcard");
  const seed = rec ? notesToBlocks(rec.notesJson) : null;
  const waitingForNotes = rec && !rec.notesJson && !page.content;
  const suggested = categories.find((c) => c.id === page.suggestedCategoryId);

  async function act(p: Promise<unknown>, done?: string) {
    setMenu(false);
    try {
      await p;
      if (done) toast(done, "success");
      await load();
      refresh();
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  async function regenerate(recipe: string | null) {
    if (!rec) return;
    if (page.edited && !(await ask("You have edited these notes. Replace them with freshly generated notes?", { title: "Regenerate notes", kind: "warning" })))
      return;
    act(api.regenerate(rec.id, recipe, true), "Writing new notes...");
  }

  async function pickSubject(value: string) {
    if (value === "__new") {
      const name = window.prompt("Name of the new subject");
      if (!name?.trim()) return;
      try {
        const c = await api.createCategory(name.trim());
        act(api.setPageCategory(page.id, c.id));
      } catch (e) {
        toast(errorText(e), "error");
      }
      return;
    }
    act(api.setPageCategory(page.id, value || null));
  }

  async function suggest() {
    setSuggesting(true);
    try {
      const id = await api.suggestPageCategory(page.id);
      if (!id) toast("None of your subjects seems to fit this page.", "info");
      await load();
      refresh();
    } catch (e) {
      toast(errorText(e), "error");
    }
    setSuggesting(false);
  }

  async function remove() {
    const what = rec ? "this recording, its audio and its notes" : "this page";
    if (!(await ask(`Delete ${what}? This cannot be undone.`, { title: "Delete", kind: "warning" }))) return;
    try {
      await api.deletePage(page.id);
      await refresh();
      go({ view: "inbox" });
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  return (
    <div className="mx-auto max-w-3xl px-14 pb-32 pt-12">
      {/* Title */}
      <input
        defaultValue={page.title === rec?.sourceName ? "" : page.title}
        placeholder={rec ? rec.sourceName : "Untitled"}
        onBlur={(e) => {
          if (e.target.value !== page.title) act(api.updatePageTitle(page.id, e.target.value));
        }}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        className="w-full bg-transparent text-4xl font-bold text-stone-900 outline-none placeholder:text-stone-300"
      />

      {/* Properties */}
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-stone-500">
        {rec && (
          <>
            <span>{dateTime(rec.recordedAt ?? rec.importedAt)}</span>
            {rec.durationMs != null && <span>{duration(rec.durationMs)}</span>}
            {live && <StatusBadge r={live} />}
            {rec.tags.map((t) => (
              <span key={t} className="rounded bg-stone-100 px-1.5 py-0.5 text-xs text-stone-600">
                {t}
              </span>
            ))}
            <span className="flex-1" />
            <select
              value={rec.recipe ?? ""}
              onChange={(e) => regenerate(e.target.value || null)}
              className="rounded-md border border-stone-200 bg-white px-2 py-1 text-sm text-stone-700"
              title="Recipe: what kind of notes to make"
            >
              <option value="">Auto recipe</option>
              {recipes.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name}
                </option>
              ))}
            </select>
            <button onClick={() => regenerate(rec.recipe)} className="btn" disabled={!b.segments.length}>
              <RefreshCw size={14} /> Regenerate
            </button>
          </>
        )}
        {!rec && <span className="flex-1" />}
        <div className="relative">
          <button onClick={() => setMenu((m) => !m)} className="icon-btn">
            <MoreHorizontal size={18} />
          </button>
          {menu && (
            <div className="absolute right-0 z-20 mt-1 w-56 rounded-lg border border-stone-200 bg-white py-1 shadow-lg">
              {rec && (
                <>
                  <button className="menu-item" onClick={() => act(api.retranscribe(rec.id), "Transcribing again...")}>
                    <RefreshCw size={14} /> Transcribe again
                  </button>
                  {b.audioPath && (
                    <button className="menu-item" onClick={() => (setMenu(false), revealItemInDir(b.audioPath!))}>
                      <FolderOpen size={14} /> Show audio file
                    </button>
                  )}
                </>
              )}
              <button className="menu-item text-red-600" onClick={remove}>
                <Trash2 size={14} /> Delete
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Subject */}
      <div className="mt-3 flex flex-wrap items-center gap-2 text-sm text-stone-500">
        <span>Subject</span>
        <select
          value={page.categoryId ?? ""}
          onChange={(e) => pickSubject(e.target.value)}
          className="rounded-md border border-stone-200 bg-white px-2 py-1 text-sm text-stone-700"
        >
          <option value="">None</option>
          {categories.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
          <option value="__new">New subject...</option>
        </select>
        {!page.categoryId && !page.suggestedCategoryId && categories.length > 0 && (
          <button className="btn" onClick={suggest} disabled={suggesting || (rec != null && !rec.notesJson)}>
            <Sparkles size={14} /> {suggesting ? "Thinking..." : "Suggest"}
          </button>
        )}
      </div>
      {!page.categoryId && suggested && (
        <div className="mt-3 flex flex-wrap items-center gap-3 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-sm text-amber-900">
          <Sparkles size={16} className="text-amber-500" />
          <span className="flex-1">
            This looks like <b>{suggested.name}</b>. File it there?
          </span>
          <button className="btn btn-primary" onClick={() => act(api.setPageCategory(page.id, suggested.id), `Filed under ${suggested.name}.`)}>
            Yes, {suggested.name}
          </button>
          <button className="btn" onClick={() => act(api.dismissCategorySuggestion(page.id))}>
            No
          </button>
        </div>
      )}

      {live && <JobProgress r={live} />}

      {live?.status === "error" && (
        <div className="mt-4 flex items-center justify-between gap-4 rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm text-red-800">
          <span>{live.error}</span>
          <button onClick={() => act(api.retry(rec!.id))} className="btn shrink-0">
            Retry
          </button>
        </div>
      )}

      {rec && b.audioPath && (
        <div className="sticky top-0 z-10 -mx-2 mt-5 bg-white/90 px-2 py-2 backdrop-blur">
          <AudioPlayer ref={player} path={b.audioPath} onTime={setNowMs} />
        </div>
      )}

      {rec && (
        <div className="mt-4 flex gap-5 border-b border-stone-200 text-sm">
          {(["notes", "transcript"] as Tab[]).map((t) => (
            <button
              key={t}
              onClick={() => setTab(t)}
              className={`-mb-px border-b-2 pb-2 capitalize ${tab === t ? "border-stone-900 text-stone-900" : "border-transparent text-stone-500 hover:text-stone-800"}`}
            >
              {t}
              {t === "transcript" && b.segments.length > 0 && <span className="ml-1 text-stone-400">{b.segments.length}</span>}
            </button>
          ))}
        </div>
      )}

      {tab === "transcript" && rec ? (
        <div className="mt-5">
          <Transcript segments={b.segments} currentMs={nowMs} onSeek={seek} />
        </div>
      ) : (
        <div className="mt-6">
          {waitingForNotes ? (
            <div className="rounded-xl bg-stone-50 px-5 py-8 text-center text-stone-500">
              {live?.status === "error"
                ? "Fix the problem above, then press Retry."
                : "Notes appear here once the recording is transcribed and summarised. You can leave this page; it carries on in the background."}
            </div>
          ) : (
            <NotesEditor
              key={`${page.id}-${editorKey}`}
              pageId={page.id}
              content={page.content}
              seedBlocks={seed}
              onSeek={seek}
              placeholder={rec ? "Write notes, or type / for blocks" : "Start writing, or type / for blocks"}
            />
          )}

          <Section title="Todos" count={b.tasks.filter((t) => !t.done).length}>
            <TodoList pageId={page.id} tasks={b.tasks} onChange={load} onSeek={rec ? seek : undefined} />
          </Section>

          {practice.length > 0 && (
            <Section title="Practice questions" count={practice.length}>
              <Questions items={practice} onSeek={seek} onChange={load} />
            </Section>
          )}

          {cards.length > 0 && (
            <Section title="Flashcards" count={cards.length}>
              <Flashcards items={cards} onSeek={seek} />
            </Section>
          )}
        </div>
      )}
    </div>
  );
}

function Section({ title, count, children }: { title: string; count?: number; children: React.ReactNode }) {
  return (
    <section className="mt-10">
      <h2 className="mb-3 border-b border-stone-100 pb-1 text-lg font-semibold text-stone-900">
        {title}
        {count ? <span className="ml-2 text-sm font-normal text-stone-400">{count}</span> : null}
      </h2>
      {children}
    </section>
  );
}
