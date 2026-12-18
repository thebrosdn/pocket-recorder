import { useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { CheckSquare, ChevronDown, ChevronRight, FileText, Inbox, Mic, Pencil, Plus, Settings, Sparkles, Trash2 } from "lucide-react";
import { api, errorText } from "../api";
import { useApp } from "../App";
import { shortDate } from "../format";

function Item({ active, icon, label, onClick, badge }: {
  active: boolean;
  icon: React.ReactNode;
  label: string;
  onClick: () => void;
  badge?: number;
}) {
  return (
    <button
      onClick={onClick}
      className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left ${
        active ? "bg-stone-200/70 font-medium text-stone-900" : "text-stone-600 hover:bg-stone-200/50"
      }`}
    >
      <span className="text-stone-500">{icon}</span>
      <span className="flex-1 truncate">{label}</span>
      {!!badge && <span className="rounded-full bg-sky-100 px-1.5 text-xs text-sky-700">{badge}</span>}
    </button>
  );
}

export default function Sidebar() {
  const { route, go, recordings, pages, categories, refresh, toast, cards } = useApp();
  const busy = recordings.filter((r) => r.status !== "ready" && r.status !== "error").length;
  const openPage = route.view === "page" ? route.pageId : null;
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>(() => {
    try {
      return JSON.parse(localStorage.getItem("sidebar.collapsed") ?? "{}");
    } catch {
      return {};
    }
  });
  const [adding, setAdding] = useState(false);
  const [renaming, setRenaming] = useState<string | null>(null);
  const unsorted = pages.filter((p) => p.kind === "note" && !p.categoryId);
  const toConfirm = new Set(pages.filter((p) => p.suggestedCategoryId && !p.categoryId).map((p) => p.id));

  function toggle(id: string) {
    const next = { ...collapsed, [id]: !collapsed[id] };
    setCollapsed(next);
    try {
      localStorage.setItem("sidebar.collapsed", JSON.stringify(next));
    } catch {
      /* not saved */
    }
  }

  async function run(p: Promise<unknown>) {
    try {
      await p;
    } catch (e) {
      toast(errorText(e), "error");
    }
    refresh();
  }

  async function removeSubject(id: string, name: string) {
    if (!(await ask(`Delete the subject "${name}"? Its pages are kept and become unsorted.`, { title: "Delete subject", kind: "warning" })))
      return;
    run(api.deleteCategory(id));
  }

  async function newPage() {
    try {
      const p = await api.createPage("");
      await refresh();
      go({ view: "page", pageId: p.id });
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  return (
    <aside className="flex w-64 shrink-0 flex-col border-r border-stone-200 bg-stone-50">
      <div className="flex items-center gap-2 px-4 pb-3 pt-4 font-semibold text-stone-800">
        <Mic size={18} /> PocketRecorder
      </div>
      <nav className="space-y-0.5 px-2">
        <Item active={route.view === "inbox"} icon={<Inbox size={16} />} label="Inbox" badge={busy} onClick={() => go({ view: "inbox" })} />
        <Item active={route.view === "tasks"} icon={<CheckSquare size={16} />} label="Tasks" onClick={() => go({ view: "tasks" })} />
      </nav>

      <div className="mt-5 flex-1 overflow-y-auto px-2">
        <div className="mb-1 flex items-center justify-between px-2 text-xs font-medium uppercase tracking-wide text-stone-400">
          Subjects
          <button title="New subject" onClick={() => setAdding(true)} className="rounded p-0.5 hover:bg-stone-200">
            <Plus size={14} />
          </button>
        </div>
        {categories.length === 0 && !adding && (
          <p className="px-2 py-1 text-xs text-stone-400">Add subjects like Maths or English and new recordings get sorted into them.</p>
        )}
        {categories.map((c) => {
          const inside = pages.filter((p) => p.categoryId === c.id);
          const open = !collapsed[c.id];
          return (
            <div key={c.id}>
              {renaming === c.id ? (
                <NameInput
                  initial={c.name}
                  onDone={(name) => {
                    setRenaming(null);
                    if (name && name !== c.name) run(api.renameCategory(c.id, name));
                  }}
                />
              ) : (
                <div className="group flex items-center rounded-md text-stone-700 hover:bg-stone-200/50">
                  <button onClick={() => toggle(c.id)} className="flex flex-1 items-center gap-1.5 px-2 py-1.5 text-left font-medium">
                    {open ? <ChevronDown size={14} className="text-stone-400" /> : <ChevronRight size={14} className="text-stone-400" />}
                    <span className="flex-1 truncate">{c.name}</span>
                    <span className="text-xs font-normal text-stone-400 group-hover:hidden">{inside.length || ""}</span>
                  </button>
                  <button title="Rename" onClick={() => setRenaming(c.id)} className="hidden rounded p-1 text-stone-400 hover:text-stone-700 group-hover:block">
                    <Pencil size={13} />
                  </button>
                  <button title="Delete subject" onClick={() => removeSubject(c.id, c.name)} className="mr-1 hidden rounded p-1 text-stone-400 hover:text-red-600 group-hover:block">
                    <Trash2 size={13} />
                  </button>
                </div>
              )}
              {open && (
                <div className="ml-3 border-l border-stone-200 pl-1">
                  {inside.length === 0 && <p className="px-2 py-1 text-xs text-stone-400">Nothing here yet.</p>}
                  {inside.map((p) => (
                    <Item
                      key={p.id}
                      active={openPage === p.id}
                      icon={p.icon ? <span>{p.icon}</span> : p.kind === "recording" ? <Mic size={14} /> : <FileText size={14} />}
                      label={p.title || "Untitled"}
                      onClick={() => go({ view: "page", pageId: p.id })}
                    />
                  ))}
                </div>
              )}
            </div>
          );
        })}
        {adding && (
          <NameInput
            initial=""
            placeholder="Subject name"
            onDone={(name) => {
              setAdding(false);
              if (name) run(api.createCategory(name));
            }}
          />
        )}

        <div className="mb-1 mt-5 flex items-center justify-between px-2 text-xs font-medium uppercase tracking-wide text-stone-400">
          Pages
          <button title="New page" onClick={newPage} className="rounded p-0.5 hover:bg-stone-200">
            <Plus size={14} />
          </button>
        </div>
        {unsorted.length === 0 && <p className="px-2 py-1 text-xs text-stone-400">No unsorted pages.</p>}
        {unsorted.map((p) => (
          <Item
            key={p.id}
            active={openPage === p.id}
            icon={p.icon ? <span>{p.icon}</span> : <FileText size={15} />}
            label={p.title || "Untitled"}
            onClick={() => go({ view: "page", pageId: p.id })}
          />
        ))}

        <div className="mb-1 mt-5 px-2 text-xs font-medium uppercase tracking-wide text-stone-400">Recent recordings</div>
        {recordings.slice(0, 25).map((r) => (
          <button
            key={r.id}
            onClick={() => go({ view: "page", pageId: r.pageId })}
            className={`flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left ${
              openPage === r.pageId ? "bg-stone-200/70 text-stone-900" : "text-stone-600 hover:bg-stone-200/50"
            }`}
          >
            <span
              className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                r.status === "ready" ? "bg-emerald-500" : r.status === "error" ? "bg-red-500" : "bg-sky-500"
              }`}
            />
            <span className="flex-1 truncate">{r.title || r.sourceName}</span>
            {toConfirm.has(r.pageId) && (
              <span title="Subject suggested, waiting for you to confirm">
                <Sparkles size={12} className="text-amber-500" />
              </span>
            )}
            <span className="text-xs text-stone-400">{shortDate(r.recordedAt ?? r.importedAt)}</span>
          </button>
        ))}
      </div>

      <div className="border-t border-stone-200 p-2">
        <div
          className="flex items-center gap-2 px-2 py-1.5 text-sm text-stone-600"
          title={cards.length ? `Recorder plugged in at ${cards.map((c) => c.root).join(", ")}` : "Plug the recorder in over USB to import recordings"}
        >
          <span className={`h-2 w-2 shrink-0 rounded-full ${cards.length ? "bg-emerald-500" : "bg-stone-300"}`} />
          {cards.length ? `Recorder connected (${cards[0].root.replace(/[\\/]+$/, "")})` : "Recorder not connected"}
        </div>
        <Item active={route.view === "settings"} icon={<Settings size={16} />} label="Settings" onClick={() => go({ view: "settings" })} />
      </div>
    </aside>
  );
}

function NameInput({ initial, placeholder, onDone }: { initial: string; placeholder?: string; onDone: (name: string) => void }) {
  return (
    <input
      autoFocus
      defaultValue={initial}
      placeholder={placeholder}
      onBlur={(e) => onDone(e.target.value.trim())}
      onKeyDown={(e) => {
        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        if (e.key === "Escape") {
          (e.target as HTMLInputElement).value = initial;
          (e.target as HTMLInputElement).blur();
        }
      }}
      className="my-0.5 w-full rounded-md border border-stone-300 bg-white px-2 py-1 text-sm outline-none focus:border-stone-500"
    />
  );
}
