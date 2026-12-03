import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";

import { useAppStore } from "../store/useAppStore";

export function ToastStack() {
  const toasts = useAppStore((s) => s.toasts);
  const dismissToast = useAppStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="fixed bottom-5 right-5 z-40 flex flex-col gap-2 max-w-sm w-full pointer-events-none">
      {toasts.map((toast) => {
        const tone =
          toast.kind === "success"
            ? "border-emerald-500/30 bg-zinc-900/95 text-emerald-200"
            : toast.kind === "error"
              ? "border-rose-500/35 bg-zinc-900/95 text-rose-200"
              : toast.kind === "warning"
                ? "border-amber-500/30 bg-zinc-900/95 text-amber-200"
                : "border-white/15 bg-zinc-900/95 text-zinc-100";

        return (
          <div
            key={toast.id}
            className={`pointer-events-auto flex items-start gap-2.5 px-4 py-3 rounded-xl border text-xs shadow-2xl backdrop-blur-md ${tone}`}
          >
            {toast.kind === "success" ? (
              <CheckCircle2 className="w-4 h-4 shrink-0 text-emerald-400 mt-0.5" />
            ) : toast.kind === "error" || toast.kind === "warning" ? (
              <AlertCircle
                className={`w-4 h-4 shrink-0 mt-0.5 ${
                  toast.kind === "error" ? "text-rose-400" : "text-amber-400"
                }`}
              />
            ) : (
              <Info className="w-4 h-4 shrink-0 text-sky-400 mt-0.5" />
            )}
            <span className="flex-1 leading-relaxed">{toast.text}</span>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              className="text-zinc-500 hover:text-zinc-200 transition cursor-pointer"
              aria-label="Dismiss notification"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
