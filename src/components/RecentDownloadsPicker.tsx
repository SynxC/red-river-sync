import { RefreshCw } from "lucide-react";

import type { RecentDownloadFile } from "../types";

export function formatFileSize(bytes: number): string {
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${Math.round(bytes / 1024)} KB`;
  }
  return `${bytes} B`;
}

interface RecentDownloadsPickerProps {
  files: RecentDownloadFile[];
  loading: boolean;
  disabled?: boolean;
  prompt: string;
  emptyMessage: string;
  onRefresh: () => void;
  onSelect: (file: RecentDownloadFile) => void;
}

export function RecentDownloadsPicker({
  files,
  loading,
  disabled = false,
  prompt,
  emptyMessage,
  onRefresh,
  onSelect,
}: RecentDownloadsPickerProps) {
  return (
    <div className="rounded-xl border border-violet-400/25 bg-violet-500/[0.06] p-3.5 space-y-2.5">
      <div className="flex items-center justify-between gap-2 text-xs">
        <span className="text-violet-200 font-medium">{prompt}</span>
        <button
          type="button"
          disabled={loading}
          onClick={onRefresh}
          className="px-2.5 py-1 rounded-lg border border-white/10 text-[11px] text-zinc-300 hover:bg-white/[0.06] transition cursor-pointer inline-flex items-center gap-1"
        >
          <RefreshCw
            className={`w-3 h-3 ${loading ? "animate-spin" : ""}`}
          />
          <span>Refresh</span>
        </button>
      </div>

      {files.length === 0 ? (
        <div className="text-[11px] text-zinc-400 py-1.5">{emptyMessage}</div>
      ) : (
        <div className="rounded-lg border border-white/[0.07] bg-black/30 divide-y divide-white/[0.05] max-h-48 overflow-y-auto">
          {files.map((dl) => (
            <button
              key={dl.path}
              type="button"
              disabled={disabled}
              onClick={() => onSelect(dl)}
              className="w-full px-3 py-2 text-left hover:bg-white/[0.06] transition flex items-center justify-between gap-3 cursor-pointer disabled:opacity-40"
            >
              <span className="font-mono-tech text-[11px] text-zinc-200 truncate">
                {dl.name}
              </span>
              <span className="font-mono-tech text-[10px] text-zinc-500 shrink-0">
                {formatFileSize(dl.size_bytes)}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
