import { Recording } from "../api";

/**
 * A progress bar for a recording being processed: transcribing is step 1,
 * writing notes is step 2. The bar covers both steps.
 */
export default function JobProgress({
  r,
  compact = false,
}: {
  r: Pick<Recording, "status" | "progress">;
  compact?: boolean;
}) {
  const p = Math.max(0, Math.min(100, r.progress || 0));
  let label: string;
  let overall: number;
  if (r.status === "transcribing") {
    label = `Step 1 of 2 · Transcribing ${p}%`;
    overall = p / 2;
  } else if (r.status === "generating") {
    label = `Step 2 of 2 · Writing notes ${p}%`;
    overall = 50 + p / 2;
  } else if (r.status === "queued") {
    label = "Waiting to start";
    overall = 0;
  } else {
    return null;
  }
  return (
    <div className={compact ? "mt-2" : "mt-4 rounded-xl border border-stone-200 px-4 py-3"}>
      <div className={`flex justify-between tabular-nums text-stone-500 ${compact ? "text-xs" : "mb-2 text-sm"}`}>
        <span>{label}</span>
        {!compact && <span>{Math.round(overall)}% overall</span>}
      </div>
      <div className={`overflow-hidden rounded-full bg-stone-100 ${compact ? "mt-1 h-1" : "h-2"}`}>
        <div
          className={`h-full rounded-full bg-sky-500 transition-[width] duration-700 ease-out ${r.status === "queued" ? "animate-pulse" : ""}`}
          style={{ width: `${Math.max(overall, r.status === "queued" ? 3 : 1)}%` }}
        />
      </div>
    </div>
  );
}
