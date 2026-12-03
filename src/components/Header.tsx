import { Loader2 } from "lucide-react";

import { isTauriRuntime } from "../lib/tauri";
import { useAppStore, type NavTab } from "../store/useAppStore";

export function Header() {
  const activeTab = useAppStore((s) => s.activeTab);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const curatorMode = useAppStore((s) => s.settings.curator_mode);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const toggleVanillaMode = useAppStore((s) => s.toggleVanillaMode);
  const busyAction = useAppStore((s) => s.busyAction);
  const syncReport = useAppStore((s) => s.syncReport);
  const hasCustomTitleBar = isTauriRuntime();

  const tabs: { id: NavTab; label: string; badge?: number }[] = [
    {
      id: "sync",
      label: "Sync",
      badge: syncReport
        ? syncReport.missing_mods.length + syncReport.outdated_mods.length
        : undefined,
    },
    { id: "mods", label: "Mods" },
    ...(curatorMode ? [{ id: "curator" as const, label: "Curator" }] : []),
    { id: "settings", label: "Settings" },
  ];

  return (
    <header
      className={`sticky ${hasCustomTitleBar ? "top-8" : "top-0"} z-20 backdrop-blur-xl bg-[#0D0E12]/80 border-b border-white/[0.06]`}
    >
      <div className="max-w-4xl mx-auto px-6 h-16 grid grid-cols-[1fr_auto_1fr] items-center gap-4">
        <div className="flex items-center gap-2.5 min-w-0 justify-self-start">
          <img
            src="/logo.png"
            alt="Red River Sync"
            className="w-8 h-8 object-contain shrink-0"
          />
          <span className="font-semibold text-sm tracking-tight text-white truncate">
            Red River Sync
          </span>
        </div>

        <nav
          aria-label="Primary navigation"
          className="flex items-center gap-1 p-1 rounded-full bg-white/[0.04] border border-white/[0.06] text-xs justify-self-center"
        >
          {tabs.map((tab) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setActiveTab(tab.id)}
                className={`px-3.5 py-1.5 rounded-full transition cursor-pointer inline-flex items-center gap-1.5 ${
                  isActive
                    ? "bg-white text-zinc-950 font-medium"
                    : "text-zinc-400 hover:text-white"
                }`}
              >
                <span>{tab.label}</span>
                {tab.badge !== undefined && tab.badge > 0 && (
                  <span
                    className={`px-1.5 py-0.2 rounded-full text-[10px] font-semibold ${
                      isActive
                        ? "bg-amber-500/20 text-amber-800"
                        : "bg-amber-500/20 text-amber-300"
                    }`}
                  >
                    {tab.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>

        <div className="flex items-center justify-end gap-3 justify-self-end">
          {busyAction && (
            <span
              title={busyAction}
              className="inline-flex items-center text-emerald-400"
            >
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            </span>
          )}
          <button
            type="button"
            role="switch"
            aria-checked={vanillaMode}
            disabled={Boolean(busyAction)}
            onClick={() => void toggleVanillaMode()}
            title="Temporarily remove all managed files while preserving your Staging Area"
            className="flex items-center gap-2 text-xs text-zinc-400 hover:text-white transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed shrink-0"
          >
            <span className={vanillaMode ? "text-sky-300 font-medium" : ""}>
              Vanilla
            </span>
            <span
              className={`w-8 h-[18px] rounded-full p-0.5 flex items-center transition-colors ${
                vanillaMode
                  ? "bg-sky-500 justify-end"
                  : "bg-zinc-700 justify-start"
              }`}
            >
              <span className="w-3.5 h-3.5 rounded-full bg-white shadow" />
            </span>
          </button>
        </div>
      </div>
    </header>
  );
}
