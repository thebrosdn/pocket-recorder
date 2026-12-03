export interface Toast {
  id: number;
  text: string;
  kind: "info" | "success" | "error";
}

const STYLE: Record<Toast["kind"], string> = {
  info: "bg-stone-900 text-white",
  success: "bg-emerald-700 text-white",
  error: "bg-red-700 text-white",
};

export default function Toasts({ toasts }: { toasts: Toast[] }) {
  return (
    <div className="fixed bottom-4 right-4 z-50 flex w-96 flex-col gap-2">
      {toasts.map((t) => (
        <div key={t.id} className={`rounded-lg px-4 py-3 text-sm shadow-lg ${STYLE[t.kind]}`}>
          {t.text}
        </div>
      ))}
    </div>
  );
}
