import { useMemo, useState } from "react";
import {
  ExternalLink,
  FileText,
  RefreshCw,
  Search,
  Settings as SettingsIcon,
} from "lucide-react";

import {
  getModDownloadUrl,
  getModTypeTags,
  modDependsOnUe4ss,
  type ModTypeTag,
} from "../lib/modHelpers";
import { useAppStore } from "../store/useAppStore";
import type { ModUe4ssCompatibility, ModsTxtEntry, Ue4ssModSource } from "../types";
import { ModUpdateProgressBar } from "./ModUpdateProgressBar";
import { Ue4ssRequirementPill } from "./Ue4ssCompatibilityAlert";

type ModFilter = "ALL" | "ATTENTION" | ModTypeTag;

function getUe4ssModDisplay(entry: ModsTxtEntry): {
  source: Ue4ssModSource;
  badgeLabel: string | null;
  badgeClass: string;
  statusLabel: string;
} {
  const source: Ue4ssModSource = entry.source ?? "mods_txt";
  switch (source) {
    case "enabled_txt":
      return {
        source,
        badgeLabel: "enabled.txt",
        badgeClass: "bg-sky-500/10 text-sky-300 font-mono-tech",
        statusLabel: "enabled.txt · Active",
      };
    case "folder_only":
      return {
        source,
        badgeLabel: "Folder only",
        badgeClass: "bg-white/[0.05] text-zinc-400",
        statusLabel: "Inactive",
      };
    case "mods_txt":
      return {
        source,
        badgeLabel: null,
        badgeClass: "",
        statusLabel: entry.enabled ? "1 · Enabled" : "0 · Disabled",
      };
  }
}

export function ModsView() {
  const manifest = useAppStore((s) => s.manifest);
  const syncReport = useAppStore((s) => s.syncReport);
  const installedMods = useAppStore((s) => s.installedMods);
  const locallyDisabledMods = useAppStore((s) => s.locallyDisabledMods);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const togglingModId = useAppStore((s) => s.togglingModId);
  const setLocalModEnabled = useAppStore((s) => s.setLocalModEnabled);
  const modsTxt = useAppStore((s) => s.modsTxt);
  const refreshingModsTxt = useAppStore((s) => s.refreshingModsTxt);
  const refreshModsTxt = useAppStore((s) => s.refreshModsTxt);
  const openExternal = useAppStore((s) => s.openExternal);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const modUpdateProgress = useAppStore((s) => s.modUpdateProgress);
  const clearModUpdateProgress = useAppStore((s) => s.clearModUpdateProgress);

  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<ModFilter>("ALL");

  const missingIds = useMemo(
    () => new Set(syncReport?.missing_mods.map((m) => m.mod_id) ?? []),
    [syncReport],
  );
  const outdatedIds = useMemo(
    () => new Set(syncReport?.outdated_mods.map((m) => m.mod_id) ?? []),
    [syncReport],
  );
  const syncedIds = useMemo(
    () => new Set(syncReport?.synced_mod_ids ?? []),
    [syncReport],
  );
  const locallyDisabledIds = useMemo(() => {
    const ids = new Set(locallyDisabledMods);
    for (const id of syncReport?.locally_disabled_required_mods ?? []) {
      ids.add(id);
    }
    for (const id of syncReport?.locally_disabled_optional_mods ?? []) {
      ids.add(id);
    }
    return ids;
  }, [locallyDisabledMods, syncReport]);
  const locallyDisabledRequiredIds = useMemo(
    () => new Set(syncReport?.locally_disabled_required_mods ?? []),
    [syncReport],
  );
  const ue4ssCompatByModId = useMemo(
    () =>
      new Map<string, ModUe4ssCompatibility>(
        syncReport?.ue4ss_compatibility?.entries.map((entry) => [
          entry.mod_id,
          entry,
        ]) ?? [],
      ),
    [syncReport],
  );

  const filteredMods = useMemo(() => {
    const mods = [...(manifest?.mods ?? [])].sort(
      (a, b) => a.load_order - b.load_order,
    );
    const q = query.trim().toLowerCase();

    return mods.filter((mod) => {
      if (q) {
        const hay = `${mod.name} ${mod.author} ${mod.id}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      if (filter === "ALL") return true;
      if (filter === "ATTENTION") {
        return (
          missingIds.has(mod.id) ||
          outdatedIds.has(mod.id) ||
          locallyDisabledRequiredIds.has(mod.id)
        );
      }
      return getModTypeTags(mod).includes(filter);
    });
  }, [manifest, query, filter, missingIds, outdatedIds, locallyDisabledRequiredIds]);

  const filterPills: { id: ModFilter; label: string }[] = [
    { id: "ALL", label: "All" },
    { id: "ATTENTION", label: "Needs Attention" },
    { id: "PAK", label: "PAK" },
    { id: "LOGIC", label: "LOGIC" },
    { id: "UE4SS", label: "UE4SS" },
    { id: "MERGE", label: "MERGE" },
  ];

  return (
    <div className="space-y-8">
      <div className="space-y-1">
        <h1 className="text-2xl font-semibold tracking-tight text-white">
          Mod Entries &amp; Load Order
        </h1>
        <p className="text-sm text-zinc-400">
          Inspect pinned Squad Pack mods, deployment targets, and live UE4SS{" "}
          <span className="font-mono-tech text-zinc-300">mods.txt</span> load
          order.
        </p>
      </div>

      {/* Search & Filter Controls */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div className="relative flex-1 max-w-md">
          <Search className="w-4 h-4 text-zinc-500 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter by mod name, author, or ID..."
            className="w-full pl-10 pr-4 py-2 rounded-xl bg-white/[0.04] border border-white/[0.08] text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-white/25 transition"
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {filterPills.map((pill) => {
            const active = filter === pill.id;
            return (
              <button
                key={pill.id}
                type="button"
                onClick={() => setFilter(pill.id)}
                className={`px-3 py-1.5 rounded-full text-xs transition cursor-pointer ${
                  active
                    ? "bg-white text-zinc-950 font-medium"
                    : "bg-white/[0.04] border border-white/[0.06] text-zinc-400 hover:text-white"
                }`}
              >
                {pill.label}
              </button>
            );
          })}
        </div>
      </div>

      {/* Mod Entries List */}
      <section className="space-y-3">
        <div className="flex items-center justify-between px-1">
          <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-500">
            Squad Pack Mod Entries ({filteredMods.length})
          </h2>
          {manifest && (
            <span className="text-xs font-mono-tech text-zinc-500">
              {manifest.pack_name} v{manifest.pack_version}
            </span>
          )}
        </div>

        {!manifest ? (
          <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-8 text-center space-y-3">
            <p className="text-sm text-zinc-400">
              No Squad Pack manifest is loaded yet.
            </p>
            <button
              type="button"
              onClick={() => setActiveTab("settings")}
              className="px-4 py-2 rounded-xl bg-white text-zinc-950 hover:bg-zinc-200 text-xs font-semibold transition cursor-pointer inline-flex items-center gap-1.5"
            >
              <SettingsIcon className="w-3.5 h-3.5" />
              <span>Open Settings</span>
            </button>
          </div>
        ) : filteredMods.length === 0 ? (
          <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-8 text-center text-xs text-zinc-400">
            No Mod Entries match your current search or filter.
          </div>
        ) : (
          <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] divide-y divide-white/[0.06] overflow-hidden">
            {filteredMods.map((mod) => {
              const tags = getModTypeTags(mod);
              const isSynced = syncedIds.has(mod.id);
              const isOutdated = outdatedIds.has(mod.id);
              const isMissing = missingIds.has(mod.id);
              const isLocallyDisabled = locallyDisabledIds.has(mod.id);
              const isRequiredDisabledLocally =
                mod.enabled && !mod.optional && isLocallyDisabled;
              const isOptionalDisabledLocally =
                mod.enabled && Boolean(mod.optional) && isLocallyDisabled;
              const isTogglingThis = togglingModId === mod.id;
              const toggleDisabled =
                !mod.enabled || vanillaMode || togglingModId !== null;
              const installed = installedMods[mod.id];
              const progress = modUpdateProgress[mod.id];

              const dotClass = !mod.enabled
                ? "bg-zinc-600"
                : isRequiredDisabledLocally
                  ? "bg-amber-400"
                  : isOptionalDisabledLocally
                    ? "bg-zinc-500"
                    : isSynced
                      ? "bg-emerald-400"
                      : isOutdated || isMissing
                        ? "bg-amber-400"
                        : "bg-zinc-500";

              return (
                <div
                  key={mod.id}
                  className="p-4 sm:px-5 space-y-2 hover:bg-white/[0.015] transition"
                >
                  <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                    <div className="space-y-1.5 min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span
                          className={`w-2 h-2 rounded-full shrink-0 ${dotClass}`}
                        />
                        <span className="font-medium text-sm text-white">
                          {mod.name}
                        </span>
                        <span className="text-xs text-zinc-500">
                          by {mod.author}
                        </span>
                        <span className="font-mono-tech text-[10px] text-zinc-500">
                          #{mod.load_order}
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
                        {isRequiredDisabledLocally && (
                          <span className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/30 text-amber-300 text-[10px] font-medium">
                            Required · Disabled locally
                          </span>
                        )}
                        {isOptionalDisabledLocally && (
                          <span className="px-2 py-0.5 rounded-full bg-zinc-800 text-zinc-400 text-[10px]">
                            Disabled locally
                          </span>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center gap-1.5 pl-4">
                        {tags.map((tag) => (
                          <span
                            key={tag}
                            className="px-2 py-0.5 rounded-md bg-white/[0.05] text-zinc-300 font-mono-tech text-[10px]"
                          >
                            {tag}
                          </span>
                        ))}
                        {modDependsOnUe4ss(mod) && (
                          <Ue4ssRequirementPill
                            mod={mod}
                            compat={ue4ssCompatByModId.get(mod.id)}
                            pinnedUe4ssVersion={
                              syncReport?.ue4ss_compatibility
                                .pinned_ue4ss_version
                            }
                          />
                        )}
                        {mod.configs.map((cfg) => (
                          <span
                            key={cfg.target_rel_path}
                            className="px-2 py-0.5 rounded-md bg-emerald-500/10 text-emerald-300 font-mono-tech text-[10px]"
                          >
                            {cfg.target_rel_path} ({cfg.policy})
                          </span>
                        ))}
                      </div>
                    </div>

                    <div className="flex items-center gap-3 shrink-0 pl-4 sm:pl-0">
                      <span className="font-mono-tech text-xs text-zinc-400">
                        {installed && installed.version !== mod.version
                          ? `v${installed.version} → v${mod.version}`
                          : `v${mod.version}`}
                      </span>
                      {(isMissing || isOutdated) &&
                      mod.enabled &&
                      !isLocallyDisabled ? (
                        <button
                          type="button"
                          onClick={() => void openExternal(getModDownloadUrl(mod))}
                          className="px-3 py-1.5 rounded-xl bg-white text-zinc-950 hover:bg-zinc-200 text-xs font-semibold transition cursor-pointer inline-flex items-center gap-1"
                        >
                          <span>Nexus</span>
                          <ExternalLink className="w-3 h-3" />
                        </button>
                      ) : (
                        <span
                          className={`px-2.5 py-1 rounded-full text-[11px] font-medium ${
                            isRequiredDisabledLocally
                              ? "bg-amber-500/10 text-amber-300"
                              : isLocallyDisabled
                                ? "bg-zinc-800 text-zinc-400"
                                : isSynced
                                  ? "bg-emerald-500/10 text-emerald-300"
                                  : "bg-white/[0.05] text-zinc-400"
                          }`}
                        >
                          {isLocallyDisabled
                            ? "Off locally"
                            : isSynced
                              ? "Synced"
                              : mod.enabled
                                ? "Pending"
                                : "Off"}
                        </span>
                      )}

                      <button
                        type="button"
                        role="switch"
                        aria-checked={mod.enabled && !isLocallyDisabled}
                        aria-label={`Toggle ${mod.name} locally`}
                        disabled={toggleDisabled}
                        title={
                          !mod.enabled
                            ? "Disabled by Curator in Squad Pack"
                            : vanillaMode
                              ? "Disable Vanilla Mode to toggle individual mods"
                              : isLocallyDisabled
                                ? "Enable mod locally (restores from Staging Area if available)"
                                : "Disable mod locally (keeps Staging Area intact for instant re-enable)"
                        }
                        onClick={() =>
                          void setLocalModEnabled(mod.id, isLocallyDisabled)
                        }
                        className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${
                          !mod.enabled || isLocallyDisabled
                            ? "border-white/10 bg-zinc-800"
                            : "border-emerald-400/40 bg-emerald-500/30"
                        } ${isTogglingThis ? "animate-pulse" : ""}`}
                      >
                        <span
                          className={`inline-block h-3.5 w-3.5 transform rounded-full transition ${
                            !mod.enabled || isLocallyDisabled
                              ? "translate-x-0.5 bg-zinc-400"
                              : "translate-x-4 bg-emerald-300"
                          }`}
                        />
                      </button>
                    </div>
                  </div>

                  {progress && (
                    <div className="pl-4">
                      <ModUpdateProgressBar
                        progress={progress}
                        onDismiss={() => clearModUpdateProgress(mod.id)}
                      />
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* UE4SS mods.txt Load Order Inspection Panel */}
      <section className="space-y-3">
        <div className="flex items-center justify-between px-1">
          <div className="flex items-center gap-2">
            <FileText className="w-3.5 h-3.5 text-zinc-500" />
            <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-500">
              UE4SS Mods &amp; mods.txt Load Order ({modsTxt?.entries.length ?? 0})
            </h2>
          </div>
          <button
            type="button"
            disabled={refreshingModsTxt}
            onClick={() => void refreshModsTxt(true)}
            className="text-xs text-zinc-400 hover:text-white transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
          >
            <RefreshCw
              className={`w-3 h-3 ${refreshingModsTxt ? "animate-spin" : ""}`}
            />
            <span>{refreshingModsTxt ? "Reloading..." : "Reload"}</span>
          </button>
        </div>

        <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] overflow-hidden">
          {modsTxt?.path && (
            <div className="px-5 py-2.5 border-b border-white/[0.05] bg-black/20 font-mono-tech text-[11px] text-zinc-500 truncate">
              {modsTxt.path}
            </div>
          )}

          {!modsTxt || modsTxt.entries.length === 0 ? (
            <div className="p-6 text-center text-xs text-zinc-500">
              No UE4SS mods found in{" "}
              <span className="font-mono-tech text-zinc-400">mods.txt</span> or{" "}
              <span className="font-mono-tech text-zinc-400">
                ue4ss/Mods/
              </span>{" "}
              yet. Lua mods enabled via{" "}
              <span className="font-mono-tech text-zinc-400">mods.txt</span> or{" "}
              <span className="font-mono-tech text-zinc-400">enabled.txt</span>{" "}
              will appear here.
            </div>
          ) : (
            <div className="divide-y divide-white/[0.05]">
              {modsTxt.entries.map((entry, idx) => {
                const isAnchor =
                  entry.name === "BPModLoaderMod" || entry.name === "Keybinds";
                const display = getUe4ssModDisplay(entry);
                const orderLabel =
                  display.source === "mods_txt"
                    ? String(idx + 1).padStart(2, "0")
                    : "—";
                return (
                  <div
                    key={`${entry.name}-${idx}`}
                    className="px-5 py-3 flex items-center justify-between gap-4 text-xs"
                  >
                    <div className="flex items-center gap-3 min-w-0">
                      <span className="font-mono-tech text-[11px] text-zinc-600 w-6 text-right">
                        {orderLabel}
                      </span>
                      <span className="font-mono-tech text-zinc-200 truncate">
                        {entry.name}
                      </span>
                      {isAnchor && (
                        <span className="px-1.5 py-0.5 rounded bg-white/[0.05] text-zinc-400 text-[10px]">
                          UE4SS Core
                        </span>
                      )}
                      {display.badgeLabel && (
                        <span
                          className={`px-1.5 py-0.5 rounded text-[10px] ${display.badgeClass}`}
                        >
                          {display.badgeLabel}
                        </span>
                      )}
                    </div>
                    <span
                      className={`font-mono-tech text-[11px] px-2 py-0.5 rounded-full ${
                        entry.enabled
                          ? "bg-emerald-500/10 text-emerald-300"
                          : "bg-zinc-800 text-zinc-400"
                      }`}
                    >
                      {display.statusLabel}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
