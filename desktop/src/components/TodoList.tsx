import { useState } from "react";
import { Play, Trash2 } from "lucide-react";
import { api, errorText, Task } from "../api";
import { useApp } from "../App";
import { clock } from "../format";

/** Todos for one page. Each is also a row in the Tasks view. */
export default function TodoList({
  pageId,
  tasks,
  onChange,
  onSeek,
}: {
  pageId: string;
  tasks: Task[];
  onChange: () => void;
  onSeek?: (ms: number) => void;
}) {
  const { toast } = useApp();
  const [draft, setDraft] = useState("");

  async function run(p: Promise<unknown>) {
    try {
      await p;
      onChange();
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  return (
    <div>
      <ul className="space-y-1">
        {tasks.map((t) => (
          <TaskRow key={t.id} t={t} run={run} onSeek={onSeek} />
        ))}
      </ul>
      <form
        className="mt-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (draft.trim()) run(api.addTask(pageId, draft.trim()));
          setDraft("");
        }}
      >
        <input
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="+ Add a todo"
          className="w-full rounded-md px-2 py-1.5 text-stone-700 outline-none placeholder:text-stone-400 hover:bg-stone-50 focus:bg-stone-50"
        />
      </form>
    </div>
  );
}

export function TaskRow({
  t,
  run,
  onSeek,
  showPage,
  onOpenPage,
}: {
  t: Task;
  run: (p: Promise<unknown>) => void;
  onSeek?: (ms: number) => void;
  showPage?: boolean;
  onOpenPage?: () => void;
}) {
  const overdue = t.due && !t.done && t.due < new Date().toISOString().slice(0, 10);
  return (
    <li className="group flex items-start gap-2 rounded-md px-2 py-1 hover:bg-stone-50">
      <input
        type="checkbox"
        checked={t.done}
        onChange={(e) => run(api.updateTask(t.id, { done: e.target.checked }))}
        className="mt-1 h-4 w-4 accent-stone-800"
      />
      <div className="min-w-0 flex-1">
        <div
          contentEditable
          suppressContentEditableWarning
          className={`outline-none ${t.done ? "text-stone-400 line-through" : "text-stone-800"}`}
          onBlur={(e) => {
            const text = e.currentTarget.innerText.trim();
            if (text && text !== t.text) run(api.updateTask(t.id, { text }));
          }}
        >
          {t.text}
        </div>
        <div className="flex flex-wrap items-center gap-2 text-xs text-stone-400">
          {t.owner && <span className="rounded bg-stone-100 px-1.5 text-stone-600">{t.owner}</span>}
          <input
            type="date"
            value={t.due ?? ""}
            onChange={(e) => run(api.updateTask(t.id, { due: e.target.value }))}
            className={`bg-transparent outline-none ${t.due ? (overdue ? "text-red-600" : "text-stone-600") : "w-0 group-hover:w-auto"}`}
          />
          {showPage && t.pageTitle && (
            <button onClick={onOpenPage} className="truncate hover:text-stone-700 hover:underline">
              {t.pageTitle}
            </button>
          )}
        </div>
      </div>
      {onSeek && t.atMs != null && (
        <button onClick={() => onSeek(t.atMs!)} title="Play where this was said" className="icon-btn mt-0.5 opacity-0 group-hover:opacity-100">
          <Play size={12} /> <span className="text-xs">{clock(t.atMs)}</span>
        </button>
      )}
      <button onClick={() => run(api.deleteTask(t.id))} title="Delete" className="icon-btn mt-0.5 opacity-0 group-hover:opacity-100">
        <Trash2 size={13} />
      </button>
    </li>
  );
}
