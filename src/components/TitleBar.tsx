import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";

import { isTauriRuntime } from "../lib/tauri";

export function TitleBar() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let unlisten: (() => void) | null = null;

    void win
      .isMaximized()
      .then(setMaximized)
      .catch(() => {});

    void win
      .onResized(() => {
        void win
          .isMaximized()
          .then(setMaximized)
          .catch(() => {});
      })
      .then((fn) => {
        unlisten = fn;
      });

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  if (!isTauriRuntime()) {
    return null;
  }

  const handleMinimize = () => {
    void getCurrentWindow().minimize();
  };

  const handleToggleMaximize = () => {
    void getCurrentWindow()
      .toggleMaximize()
      .then(() => getCurrentWindow().isMaximized())
      .then(setMaximized)
      .catch(() => {});
  };

  const handleClose = () => {
    void getCurrentWindow().close();
  };

  return (
    <div
      data-tauri-drag-region
      onDoubleClick={handleToggleMaximize}
      className="sticky top-0 z-30 h-8 bg-[#0D0E12] border-b border-white/[0.05] flex items-center justify-between select-none"
    >
      <div
        data-tauri-drag-region
        className="flex items-center gap-2 px-3 text-[11px] font-medium text-zinc-400 pointer-events-none"
      >
        <img
          src="/logo.png"
          alt=""
          className="w-4 h-4 object-contain shrink-0"
        />
        <span>Red River Sync</span>
      </div>

      <div className="flex items-center h-full">
        <button
          type="button"
          onClick={handleMinimize}
          aria-label="Minimize window"
          className="h-full w-11 inline-flex items-center justify-center text-zinc-400 hover:text-white hover:bg-white/[0.07] transition cursor-pointer"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={handleToggleMaximize}
          aria-label={maximized ? "Restore window" : "Maximize window"}
          className="h-full w-11 inline-flex items-center justify-center text-zinc-400 hover:text-white hover:bg-white/[0.07] transition cursor-pointer"
        >
          {maximized ? (
            <Copy className="w-3 h-3" />
          ) : (
            <Square className="w-3 h-3" />
          )}
        </button>
        <button
          type="button"
          onClick={handleClose}
          aria-label="Close window"
          className="h-full w-11 inline-flex items-center justify-center text-zinc-400 hover:text-white hover:bg-rose-500/90 transition cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
}
