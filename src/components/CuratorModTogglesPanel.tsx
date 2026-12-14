import { SlidersHorizontal } from "lucide-react";
import type { ModEntry } from "../types";

interface CuratorModTogglesPanelProps {
  mods: ModEntry[];
  updatingModId: string | null;
  onUpdateFlags: (
    modId: string,
    patch: { enabled?: boolean; optional?: boolean },
  ) => void | Promise<void>;
}

export function CuratorModTogglesPanel({
  mods,
  updatingModId,
  onUpdateFlags,
}: CuratorModTogglesPanelProps) {
  return (
    <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-4">
      <div className="space-y-1">
        <div className="flex items-center gap-2">
          <SlidersHorizontal className="w-4 h-4 text-sky-400" />
          <h2 className="text-sm font-semibold text-white">
            Squad Pack Mod Toggles
          </h2>
        </div>
        <p className="text-xs text-zinc-400 leading-relaxed">
          Control which Mod Entries are enabled pack-wide and mark client-side
          mods as <span className="text-sky-300">Optional</span> so players can
          toggle them off locally without triggering a co-op launch warning.
          Changes are saved to your Curator Draft until published.
        </p>
      </div>

      <div className="rounded-xl border border-white/[0.06] bg-black/25 divide-y divide-white/[0.05] overflow-hidden">
        {[...mods]
          .sort((a, b) => a.load_order - b.load_order)
          .map((mod) => {
            const isSaving = updatingModId === mod.id;
            return (
              <div
                key={mod.id}
                className="px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs"
              >
                <div className="flex flex-wrap items-center gap-2 min-w-0">
                  <span className="font-mono-tech text-[10px] text-zinc-500">
                    #{mod.load_order}
                  </span>
                  <span
                    className={`font-medium truncate ${
                      mod.enabled ? "text-zinc-100" : "text-zinc-500 line-through"
                    }`}
                  >
                    {mod.name}
                  </span>
                  <span className="font-mono-tech text-[11px] text-zinc-500">
                    v{mod.version}
                  </span>
                  {mod.optional && (
                    <span className="px-2 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/25 text-sky-300 text-[10px] font-medium">
                      Optional
                    </span>
                  )}
                  {!mod.enabled && (
                    <span className="px-2 py-0.5 rounded-full bg-zinc-800 text-zinc-400 text-[10px]">
                      Disabled in Pack
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-4 shrink-0">
                  <label className="inline-flex items-center gap-2 text-[11px] text-zinc-300 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={Boolean(mod.optional)}
                      disabled={updatingModId !== null}
                      onChange={(e) =>
                        void onUpdateFlags(mod.id, {
                          optional: e.target.checked,
                        })
                      }
                      className="rounded border-white/20 bg-white/5"
                    />
                    <span>Optional</span>
                  </label>

                  <div className="inline-flex items-center gap-2">
                    <span className="text-[11px] text-zinc-400">
                      {mod.enabled ? "Enabled" : "Disabled"}
                    </span>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={mod.enabled}
                      aria-label={`Toggle ${mod.name} pack-wide`}
                      disabled={updatingModId !== null}
                      onClick={() =>
                        void onUpdateFlags(mod.id, {
                          enabled: !mod.enabled,
                        })
                      }
                      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition cursor-pointer disabled:opacity-40 ${
                        mod.enabled
                          ? "border-emerald-400/40 bg-emerald-500/30"
                          : "border-white/10 bg-zinc-800"
                      } ${isSaving ? "animate-pulse" : ""}`}
                    >
                      <span
                        className={`inline-block h-3.5 w-3.5 transform rounded-full transition ${
                          mod.enabled
                            ? "translate-x-4 bg-emerald-300"
                            : "translate-x-0.5 bg-zinc-400"
                        }`}
                      />
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
      </div>
    </section>
  );
}
