import { AlertCircle, CheckCircle2, Loader2, X } from "lucide-react";

import type { ModUpdateProgress, ModUpdateStage } from "../types";

interface StageMeta {
  label: string;
  barColor: string;
  textColor: string;
  active: boolean;
}

const STAGE_META: Record<ModUpdateStage, StageMeta> = {
  downloading: {
    label: "Downloading archive…",
    barColor: "bg-sky-400",
    textColor: "text-zinc-200 font-medium",
    active: true,
  },
  verifying: {
    label: "Verifying SHA-256…",
    barColor: "bg-amber-400",
    textColor: "text-zinc-200 font-medium",
    active: true,
  },
  extracting: {
    label: "Extracting to Staging Area…",
    barColor: "bg-amber-400",
    textColor: "text-zinc-200 font-medium",
    active: true,
  },
  deploying: {
    label: "Deploying Mod Entry…",
    barColor: "bg-amber-400",
    textColor: "text-zinc-200 font-medium",
    active: true,
  },
  done: {
    label: "Synced",
    barColor: "bg-emerald-400",
    textColor: "text-emerald-300 font-medium",
    active: false,
  },
  failed: {
    label: "Update failed",
    barColor: "bg-rose-400",
    textColor: "text-rose-300 font-medium",
    active: false,
  },
};

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

interface ModUpdateProgressBarProps {
  progress: ModUpdateProgress;
  onDismiss?: () => void;
}

export function ModUpdateProgressBar({
  progress,
  onDismiss,
}: ModUpdateProgressBarProps) {
  const { stage, downloaded_bytes, total_bytes, message } = progress;
  const meta = STAGE_META[stage];
  const hasTotal = typeof total_bytes === "number" && total_bytes > 0;
  const percent = hasTotal
    ? Math.min(100, Math.round((downloaded_bytes / total_bytes) * 100))
    : null;

  const isDeterminate = stage === "downloading" && percent !== null;
  const barWidth = isDeterminate ? percent : 100;
  const isIndeterminate = meta.active && !isDeterminate;

  return (
    <div className="mt-2.5 space-y-1.5 w-full">
      <div className="flex items-center justify-between gap-2 text-[11px]">
        <div className="flex items-center gap-1.5 min-w-0">
          {stage === "done" ? (
            <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
          ) : stage === "failed" ? (
            <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
          ) : (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-sky-400 shrink-0" />
          )}
          <span className={meta.textColor}>{meta.label}</span>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          {stage === "downloading" && (
            <span className="font-mono-tech text-zinc-400">
              {hasTotal
                ? `${formatBytes(downloaded_bytes)} / ${formatBytes(total_bytes)} (${percent}%)`
                : formatBytes(downloaded_bytes)}
            </span>
          )}
          {stage === "failed" && onDismiss && (
            <button
              type="button"
              onClick={onDismiss}
              aria-label="Dismiss progress error"
              className="text-zinc-500 hover:text-zinc-200 transition cursor-pointer"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      <div
        role="progressbar"
        aria-label={meta.label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={isDeterminate ? percent : undefined}
        className="h-1.5 w-full rounded-full bg-white/[0.08] overflow-hidden"
      >
        <div
          className={`h-full rounded-full transition-all duration-200 ${meta.barColor} ${
            isIndeterminate ? "animate-pulse" : ""
          }`}
          style={{ width: `${barWidth}%` }}
        />
      </div>

      {stage === "failed" && message && (
        <p className="text-[11px] text-rose-300/90 leading-snug break-words">
          {message}
        </p>
      )}
    </div>
  );
}
