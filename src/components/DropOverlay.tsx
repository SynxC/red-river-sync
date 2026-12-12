import { useEffect, useState } from "react";
import { Archive } from "lucide-react";

import { isTauriRuntime, tauriApi } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";

export function DropOverlay() {
  const [dragging, setDragging] = useState(false);
  const ingestArchives = useAppStore((s) => s.ingestArchives);
  const armedCuratorDrop = useAppStore((s) => s.armedCuratorDrop);
  const applyCuratorModUpdate = useAppStore((s) => s.applyCuratorModUpdate);
  const setDroppedAddModArchivePath = useAppStore(
    (s) => s.setDroppedAddModArchivePath,
  );
  const pushToast = useAppStore((s) => s.pushToast);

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
            const armed = useAppStore.getState().armedCuratorDrop;
            if (armed) {
              const firstArchive = payload.paths.find((p) =>
                /\.(zip|7z|rar)$/i.test(p),
              );
              if (!firstArchive) {
                pushToast(
                  "warning",
                  "Only .zip, .7z, and .rar mod archives are supported.",
                );
                return;
              }
              if (armed.kind === "update_row") {
                void applyCuratorModUpdate(
                  armed.mod_id,
                  armed.target_file_id,
                  armed.target_version,
                  firstArchive,
                );
              } else {
                setDroppedAddModArchivePath(firstArchive);
              }
            } else {
              void ingestArchives(payload.paths);
            }
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      });

    return () => {
      if (unlisten) unlisten();
    };
  }, [
    ingestArchives,
    applyCuratorModUpdate,
    setDroppedAddModArchivePath,
    pushToast,
  ]);

  if (!dragging) return null;

  const isArmedUpdate = armedCuratorDrop?.kind === "update_row";
  const isArmedAdd = armedCuratorDrop?.kind === "add_mod";

  return (
    <div className="fixed inset-0 z-50 bg-[#0D0E12]/85 backdrop-blur-md flex items-center justify-center p-6 pointer-events-none">
      <div
        className={`max-w-md w-full rounded-2xl border-2 border-dashed p-10 text-center space-y-3 shadow-2xl ${
          armedCuratorDrop
            ? "border-violet-400/70 bg-violet-500/[0.08]"
            : "border-emerald-400/60 bg-emerald-500/[0.06]"
        }`}
      >
        <div
          className={`w-12 h-12 rounded-xl border flex items-center justify-center mx-auto ${
            armedCuratorDrop
              ? "bg-violet-500/15 border-violet-400/30"
              : "bg-emerald-500/15 border-emerald-400/30"
          }`}
        >
          <Archive
            className={`w-6 h-6 ${armedCuratorDrop ? "text-violet-300" : "text-emerald-400"}`}
          />
        </div>
        <h2 className="text-lg font-semibold text-white">
          {isArmedUpdate
            ? `Drop archive for ${armedCuratorDrop.mod_name}`
            : isArmedAdd
              ? "Drop archive to inspect new Mod Entry"
              : "Drop mod archives here"}
        </h2>
        <p className="text-xs text-zinc-400 leading-relaxed">
          {isArmedUpdate ? (
            <>
              Target file:{" "}
              <span className="font-mono-tech text-violet-200">
                v{armedCuratorDrop.target_version} (#
                {armedCuratorDrop.target_file_id})
              </span>
              . Layout will be validated before staging and updating your
              Curator Draft.
            </>
          ) : isArmedAdd ? (
            <>
              Drop a <span className="font-mono-tech text-zinc-200">.zip</span>,{" "}
              <span className="font-mono-tech text-zinc-200">.7z</span>, or{" "}
              <span className="font-mono-tech text-zinc-200">.rar</span> archive
              to hash and infer install rules for the new Mod Entry.
            </>
          ) : (
            <>
              Drop <span className="font-mono-tech text-zinc-200">.zip</span>,{" "}
              <span className="font-mono-tech text-zinc-200">.7z</span>, or{" "}
              <span className="font-mono-tech text-zinc-200">.rar</span> files
              to verify SHA-256 against the active Squad Pack, stage, and deploy
              automatically.
            </>
          )}
        </p>
      </div>
    </div>
  );
}
