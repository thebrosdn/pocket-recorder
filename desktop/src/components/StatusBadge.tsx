import { Recording } from "../api";
import { STATUS_LABEL } from "../format";

export default function StatusBadge({ r }: { r: Pick<Recording, "status" | "progress" | "error"> }) {
  if (r.status === "ready") {
    return r.error ? <span className="text-xs text-stone-400">{r.error}</span> : null;
  }
  const busy = r.status === "transcribing" || r.status === "generating";
  const color =
    r.status === "error" ? "bg-red-50 text-red-700" : busy ? "bg-sky-50 text-sky-700" : "bg-stone-100 text-stone-600";
  return (
    <span className={`inline-flex items-center gap-2 rounded-full px-2 py-0.5 text-xs font-medium ${color}`}>
      {busy && <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-sky-500" />}
      {STATUS_LABEL[r.status]}
      {r.status === "transcribing" && r.progress > 0 && <span className="tabular-nums">{r.progress}%</span>}
    </span>
  );
}
