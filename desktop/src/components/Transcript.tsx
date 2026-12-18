import { useEffect, useRef, useState } from "react";
import { api, Segment } from "../api";
import { clock } from "../format";

/** Click a time to play from there; click the text to fix a mis-heard word. */
export default function Transcript({
  segments,
  currentMs,
  onSeek,
}: {
  segments: Segment[];
  currentMs: number;
  onSeek: (ms: number) => void;
}) {
  const [follow, setFollow] = useState(true);
  const active = segments.findIndex((s) => currentMs >= s.startMs && currentMs < s.endMs);
  const activeRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (follow && activeRef.current) activeRef.current.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [active, follow]);

  if (!segments.length) return <p className="text-stone-400">No transcript yet.</p>;

  return (
    <div>
      <label className="mb-3 flex items-center gap-2 text-xs text-stone-500">
        <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} /> Follow playback
      </label>
      <div className="space-y-1">
        {segments.map((s, i) => (
          <div
            key={s.id}
            ref={i === active ? activeRef : undefined}
            className={`flex gap-3 rounded-md px-2 py-1 ${i === active ? "bg-amber-50" : ""}`}
          >
            <button onClick={() => onSeek(s.startMs)} className="w-14 shrink-0 pt-0.5 text-right text-xs tabular-nums text-stone-400 hover:text-stone-900">
              {clock(s.startMs)}
            </button>
            <div
              contentEditable
              suppressContentEditableWarning
              spellCheck={false}
              className="flex-1 leading-relaxed text-stone-800 outline-none focus:rounded focus:bg-stone-50"
              onBlur={(e) => {
                const text = e.currentTarget.innerText.trim();
                if (text && text !== s.text) {
                  s.text = text;
                  api.updateSegment(s.id, text);
                }
              }}
            >
              {s.text}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
