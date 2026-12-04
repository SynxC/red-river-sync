import { useEffect, useState } from "react";
import { Archive } from "lucide-react";

import { isTauriRuntime, tauriApi } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";

export function DropOverlay() {
  const [dragging, setDragging] = useState(false);
  const ingestArchives = useAppStore((s) => s.ingestArchives);

  useEffect(() => {
    if (!isTauriRuntime()) {
      const onDragOver = (e: DragEvent) => {
        e.preventDefault();
        setDragging(true);
      };
      const onDragLeave = (e: DragEvent) => {
        if (e.relatedTarget === null) {
          setDragging(false);
        }
      };
      const onDrop = (e: DragEvent) => {
        e.preventDefault();
        setDragging(false);
      };
      window.addEventListener("dragover", onDragOver);
      window.addEventListener("dragleave", onDragLeave);
      window.addEventListener("drop", onDrop);
      return () => {
        window.removeEventListener("dragover", onDragOver);
        window.removeEventListener("dragleave", onDragLeave);
        window.removeEventListener("drop", onDrop);
      };
    }

    let unlisten: (() => void) | null = null;
    void tauriApi
      .onDragDropEvent((payload) => {
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(true);
        } else if (payload.type === "leave" || payload.type === "cancel") {
          setDragging(false);
        } else if (payload.type === "drop") {
          setDragging(false);
          if (payload.paths && payload.paths.length > 0) {
            void ingestArchives(payload.paths);
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      });

    return () => {
      if (unlisten) unlisten();
    };
  }, [ingestArchives]);

  if (!dragging) return null;

  return (
    <div className="fixed inset-0 z-50 bg-[#0D0E12]/85 backdrop-blur-md flex items-center justify-center p-6 pointer-events-none">
      <div className="max-w-md w-full rounded-2xl border-2 border-dashed border-emerald-400/60 bg-emerald-500/[0.06] p-10 text-center space-y-3 shadow-2xl">
        <div className="w-12 h-12 rounded-xl bg-emerald-500/15 border border-emerald-400/30 flex items-center justify-center mx-auto">
          <Archive className="w-6 h-6 text-emerald-400" />
        </div>
        <h2 className="text-lg font-semibold text-white">
          Drop mod archives here
        </h2>
        <p className="text-xs text-zinc-400 leading-relaxed">
          Drop <span className="font-mono-tech text-zinc-200">.zip</span>,{" "}
          <span className="font-mono-tech text-zinc-200">.7z</span>, or{" "}
          <span className="font-mono-tech text-zinc-200">.rar</span> files to
          verify SHA-256 against the active Squad Pack, stage, and deploy
          automatically.
        </p>
      </div>
    </div>
  );
}
