import type { ReactNode } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  ExternalLink,
  FolderSearch,
  Loader2,
  SkipForward,
  X,
  XCircle,
} from "lucide-react";

import { getQueueProgress, type UpdateQueueItemStatus } from "../lib/updateQueue";
import { useAppStore } from "../store/useAppStore";
import { ModUpdateProgressBar } from "./ModUpdateProgressBar";

const STATUS_META: Record<
  UpdateQueueItemStatus,
  { label: string; className: string; icon: ReactNode }
> = {
  waiting: {
    label: "Waiting",
    className: "bg-white/[0.06] text-zinc-400",
    icon: <Clock className="w-3.5 h-3.5 text-zinc-500 shrink-0" />,
  },
  awaiting_download: {
    label: "Awaiting Manual Download",
    className: "bg-amber-500/15 text-amber-300",
    icon: <span className="w-2 h-2 rounded-full bg-amber-400 shrink-0 ml-0.5 mr-1" />,
  },
  ingesting: {
    label: "Ingesting",
    className: "bg-sky-500/15 text-sky-300",
    icon: <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin shrink-0" />,
  },
  done: {
    label: "Done",
    className: "bg-emerald-500/15 text-emerald-300",
    icon: <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />,
  },
  skipped: {
    label: "Skipped",
    className: "bg-zinc-700/60 text-zinc-300",
    icon: <Clock className="w-3.5 h-3.5 text-zinc-500 shrink-0" />,
  },
  failed: {
    label: "Failed",
    className: "bg-rose-500/15 text-rose-300",
    icon: <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />,
  },
};

export function UpdateQueuePanel() {
  const updateQueue = useAppStore((s) => s.updateQueue);
  const manifest = useAppStore((s) => s.manifest);
  const modUpdateProgress = useAppStore((s) => s.modUpdateProgress);
  const clearModUpdateProgress = useAppStore((s) => s.clearModUpdateProgress);
  const skipUpdateQueueItem = useAppStore((s) => s.skipUpdateQueueItem);
  const reopenActiveQueuePage = useAppStore((s) => s.reopenActiveQueuePage);
  const cancelUpdateQueue = useAppStore((s) => s.cancelUpdateQueue);

  if (!updateQueue || !manifest) return null;

  const progress = getQueueProgress(updateQueue);
  const modById = new Map(manifest.mods.map((m) => [m.id, m]));
  const activeItem =
    updateQueue.active_index !== null
      ? updateQueue.items[updateQueue.active_index] ?? null
      : null;

  return (
    <section className="rounded-2xl border border-sky-500/25 bg-sky-500/[0.04] p-5 space-y-4">
      <div className="flex flex-col sm:flex-row sm:items-start justify-between gap-3">
        <div className="space-y-1 min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-sm font-semibold text-white">Update Queue</h2>
            <span className="px-2 py-0.5 rounded-full bg-white/[0.08] font-mono-tech text-[11px] text-zinc-200">
              {progress.done} / {progress.total}
            </span>
            {progress.isFinished && (
              <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[11px] font-medium">
                Queue Complete
              </span>
            )}
          </div>

          {!progress.isFinished && updateQueue.watcher_active && updateQueue.watched_dir && (
            <div className="flex items-center gap-2 text-xs text-zinc-400 min-w-0">
              <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse shrink-0" />
              <FolderSearch className="w-3.5 h-3.5 text-emerald-400/80 shrink-0" />
              <span className="truncate">
                Watching{" "}
                <span className="font-mono-tech text-zinc-200">
                  {updateQueue.watched_dir}
                </span>
              </span>
            </div>
          )}

          {!progress.isFinished && !updateQueue.watcher_active && !updateQueue.watcher_error && (
            <p className="text-xs text-zinc-400">
              Click Manual Download on Nexus and save the archive, or drag-and-drop it onto this window.
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2 shrink-0">
          {!progress.isFinished && activeItem && (
            <>
              <button
                type="button"
                onClick={() => void reopenActiveQueuePage()}
                className="px-3 py-1.5 rounded-xl border border-white/10 bg-white/[0.05] hover:bg-white/[0.1] text-xs text-zinc-100 font-medium transition cursor-pointer inline-flex items-center gap-1.5"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                <span>Reopen Page</span>
              </button>
              <button
                type="button"
                onClick={() => void skipUpdateQueueItem()}
                className="px-3 py-1.5 rounded-xl border border-white/10 bg-white/[0.05] hover:bg-white/[0.1] text-xs text-zinc-200 font-medium transition cursor-pointer inline-flex items-center gap-1.5"
              >
                <SkipForward className="w-3.5 h-3.5" />
                <span>Skip</span>
              </button>
            </>
          )}

          <button
            type="button"
            onClick={() => void cancelUpdateQueue()}
            className="px-3 py-1.5 rounded-xl border border-rose-500/30 bg-rose-500/10 hover:bg-rose-500/20 text-xs text-rose-200 font-medium transition cursor-pointer inline-flex items-center gap-1.5"
          >
            <X className="w-3.5 h-3.5" />
            <span>{progress.isFinished ? "Close" : "Cancel Queue"}</span>
          </button>
        </div>
      </div>

      {updateQueue.watcher_error && (
        <div className="rounded-xl border border-amber-500/30 bg-amber-500/[0.07] px-3.5 py-2.5 flex items-start gap-2.5 text-xs text-amber-200">
          <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
          <div className="space-y-0.5 min-w-0">
            <div className="font-medium">
              Could not watch Downloads folder — drag-and-drop still works
            </div>
            <div className="text-[11px] text-amber-200/80 break-words">
              {updateQueue.watcher_error}
            </div>
          </div>
        </div>
      )}

      <div className="rounded-xl border border-white/[0.06] bg-black/25 divide-y divide-white/[0.05] overflow-hidden">
        {updateQueue.items.map((item, idx) => {
          const mod = modById.get(item.mod_id);
          const statusMeta = STATUS_META[item.status];
          const isActive = idx === updateQueue.active_index;
          const itemProgress = modUpdateProgress[item.mod_id];

          return (
            <div
              key={item.mod_id}
              className={`px-3.5 py-2.5 space-y-2 ${
                isActive ? "bg-white/[0.03]" : ""
              }`}
            >
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2.5 min-w-0">
                  {statusMeta.icon}
                  <span className="text-xs font-medium text-zinc-100 truncate">
                    {mod?.name ?? item.mod_id}
                  </span>
                  {mod && (
                    <span className="font-mono-tech text-[11px] text-zinc-500 shrink-0">
                      v{mod.version}
                    </span>
                  )}
                </div>

                <span
                  className={`px-2 py-0.5 rounded-full text-[10px] font-medium shrink-0 ${statusMeta.className}`}
                >
                  {statusMeta.label}
                </span>
              </div>

              {item.status === "failed" && item.error && (
                <div className="text-[11px] text-rose-300/90 pl-6 break-words">
                  {item.error}
                </div>
              )}

              {item.status === "ingesting" && itemProgress && (
                <div className="pl-6">
                  <ModUpdateProgressBar
                    progress={itemProgress}
                    onDismiss={() => clearModUpdateProgress(item.mod_id)}
                  />
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
