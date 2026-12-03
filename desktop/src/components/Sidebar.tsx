import { CheckSquare, FileText, Inbox, Mic, Plus, Settings } from "lucide-react";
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
  const { route, go, recordings, pages, refresh, toast } = useApp();
  const busy = recordings.filter((r) => r.status !== "ready" && r.status !== "error").length;
  const openPage = route.view === "page" ? route.pageId : null;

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
          Pages
          <button title="New page" onClick={newPage} className="rounded p-0.5 hover:bg-stone-200">
            <Plus size={14} />
          </button>
        </div>
        {pages.length === 0 && <p className="px-2 py-1 text-xs text-stone-400">No pages yet.</p>}
        {pages.map((p) => (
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
            <span className="text-xs text-stone-400">{shortDate(r.recordedAt ?? r.importedAt)}</span>
          </button>
        ))}
      </div>

      <div className="border-t border-stone-200 p-2">
        <Item active={route.view === "settings"} icon={<Settings size={16} />} label="Settings" onClick={() => go({ view: "settings" })} />
      </div>
    </aside>
  );
}
