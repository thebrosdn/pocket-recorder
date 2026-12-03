import { useCallback, useEffect, useState } from "react";
import { api, errorText, Task } from "../api";
import { useApp } from "../App";
import { TaskRow } from "../components/TodoList";

type Filter = "open" | "today" | "done" | "all";

/** Every todo from every recording and page, in one list. */
export default function TasksView() {
  const { go, toast, jobTick } = useApp();
  const [tasks, setTasks] = useState<Task[]>([]);
  const [filter, setFilter] = useState<Filter>("open");
  const [draft, setDraft] = useState("");

  const load = useCallback(() => api.listTasks().then(setTasks).catch((e) => toast(errorText(e), "error")), [toast]);
  useEffect(() => {
    load();
  }, [load, jobTick]);

  const run = async (p: Promise<unknown>) => {
    try {
      await p;
      load();
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  const today = new Date().toISOString().slice(0, 10);
  const shown = tasks.filter((t) =>
    filter === "open" ? !t.done : filter === "done" ? t.done : filter === "today" ? !t.done && !!t.due && t.due <= today : true,
  );

  return (
    <div className="mx-auto max-w-3xl px-14 py-12">
      <h1 className="text-3xl font-bold text-stone-900">Tasks</h1>
      <p className="mt-1 text-stone-500">Todos from all your recordings and pages. Ticking one here ticks it on its page too.</p>
      <div className="mt-6 flex gap-1 text-sm">
        {(["open", "today", "done", "all"] as Filter[]).map((f) => (
          <button
            key={f}
            onClick={() => setFilter(f)}
            className={`rounded-md px-3 py-1 capitalize ${filter === f ? "bg-stone-900 text-white" : "text-stone-600 hover:bg-stone-100"}`}
          >
            {f === "today" ? "Due" : f}
          </button>
        ))}
      </div>
      <form
        className="mt-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (draft.trim()) run(api.addTask(null, draft.trim()));
          setDraft("");
        }}
      >
        <input
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder="+ Add a todo"
          className="w-full rounded-md border border-stone-200 px-3 py-2 outline-none focus:border-stone-400"
        />
      </form>
      <ul className="mt-4 space-y-1">
        {shown.map((t) => (
          <TaskRow key={t.id} t={t} run={run} showPage onOpenPage={() => t.pageId && go({ view: "page", pageId: t.pageId })} />
        ))}
      </ul>
      {!shown.length && <p className="mt-8 text-center text-stone-400">Nothing here.</p>}
    </div>
  );
}
