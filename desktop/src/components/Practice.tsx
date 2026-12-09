import { useState } from "react";
import { Play, Trash2 } from "lucide-react";
import { api, Question } from "../api";
import { clock } from "../format";

const KIND: Record<string, string> = { mcq: "Multiple choice", short: "Short answer", explain: "Explain" };

export function Questions({ items, onSeek, onChange }: { items: Question[]; onSeek: (ms: number) => void; onChange: () => void }) {
  if (!items.length) return null;
  return (
    <div className="space-y-3">
      {items.map((q, i) => (
        <QuestionCard key={q.id} n={i + 1} q={q} onSeek={onSeek} onDelete={() => api.deleteQuestion(q.id).then(onChange)} />
      ))}
    </div>
  );
}

function QuestionCard({ n, q, onSeek, onDelete }: { n: number; q: Question; onSeek: (ms: number) => void; onDelete: () => void }) {
  const [shown, setShown] = useState(false);
  const [picked, setPicked] = useState<number | null>(null);
  const correct = (c: string) => c.trim().toLowerCase() === q.answer.trim().toLowerCase();

  return (
    <div className="group rounded-xl border border-stone-200 p-4">
      <div className="mb-1 flex items-center justify-between text-xs text-stone-400">
        <span>
          {n}. {KIND[q.kind] ?? q.kind}
        </span>
        <button onClick={onDelete} className="icon-btn opacity-0 group-hover:opacity-100" title="Delete question">
          <Trash2 size={12} />
        </button>
      </div>
      <div className="font-medium text-stone-900">{q.prompt}</div>
      {q.kind === "mcq" && q.choices.length > 0 && (
        <div className="mt-3 grid gap-2">
          {q.choices.map((c, i) => {
            const state = picked == null ? "" : correct(c) ? "border-emerald-400 bg-emerald-50" : picked === i ? "border-red-300 bg-red-50" : "";
            return (
              <button
                key={i}
                onClick={() => {
                  setPicked(i);
                  setShown(true);
                }}
                className={`rounded-lg border border-stone-200 px-3 py-2 text-left hover:bg-stone-50 ${state}`}
              >
                {c}
              </button>
            );
          })}
        </div>
      )}
      <div className="mt-3 flex items-center gap-3">
        {!(q.kind === "mcq" && q.choices.length) && (
          <button onClick={() => setShown((s) => !s)} className="text-sm font-medium text-sky-700 hover:underline">
            {shown ? "Hide answer" : "Show answer"}
          </button>
        )}
        {shown && q.atMs != null && (
          <button onClick={() => onSeek(q.atMs!)} className="icon-btn text-xs">
            <Play size={12} /> Hear it at {clock(q.atMs)}
          </button>
        )}
      </div>
      {shown && q.kind !== "mcq" && <div className="mt-2 rounded-lg bg-stone-50 px-3 py-2 text-stone-700">{q.answer}</div>}
    </div>
  );
}

export function Flashcards({ items, onSeek }: { items: Question[]; onSeek: (ms: number) => void }) {
  const [flipped, setFlipped] = useState<Set<string>>(new Set());
  if (!items.length) return null;
  return (
    <div className="grid grid-cols-2 gap-3">
      {items.map((c) => {
        const open = flipped.has(c.id);
        return (
          <button
            key={c.id}
            onClick={() =>
              setFlipped((s) => {
                const n = new Set(s);
                if (open) n.delete(c.id);
                else n.add(c.id);
                return n;
              })
            }
            className={`min-h-24 rounded-xl border p-4 text-left transition ${open ? "border-sky-200 bg-sky-50" : "border-stone-200 hover:bg-stone-50"}`}
          >
            <div className="text-xs text-stone-400">{open ? "Answer" : "Card"}</div>
            <div className="mt-1 text-stone-900">{open ? c.answer : c.prompt}</div>
            {open && c.atMs != null && (
              <span
                onClick={(e) => {
                  e.stopPropagation();
                  onSeek(c.atMs!);
                }}
                className="mt-2 inline-flex items-center gap-1 text-xs text-stone-500 hover:text-stone-900"
              >
                <Play size={11} /> {clock(c.atMs)}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
