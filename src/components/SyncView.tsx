import { useState } from "react";
import {
  AlertTriangle,
  Archive,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  FileCode2,
  Layers,
  Play,
  RefreshCw,
  Settings as SettingsIcon,
  ShieldAlert,
} from "lucide-react";

import { getModDownloadUrl, getModTypeTags } from "../lib/modHelpers";
import { useAppStore } from "../store/useAppStore";

export function SyncView() {
  const manifest = useAppStore((s) => s.manifest);
  const syncReport = useAppStore((s) => s.syncReport);
  const installedMods = useAppStore((s) => s.installedMods);
  const gameInstall = useAppStore((s) => s.gameInstall);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const busyAction = useAppStore((s) => s.busyAction);
  const unmanagedFiles = useAppStore((s) => s.unmanagedFiles);
  const quarantineDismissed = useAppStore((s) => s.quarantineDismissed);
  const quarantining = useAppStore((s) => s.quarantining);
  const settings = useAppStore((s) => s.settings);

  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const refreshSquadPack = useAppStore((s) => s.refreshSquadPack);
  const syncConfigs = useAppStore((s) => s.syncConfigs);
  const runMerger = useAppStore((s) => s.runMerger);
  const confirmQuarantine = useAppStore((s) => s.confirmQuarantine);
  const dismissQuarantinePrompt = useAppStore((s) => s.dismissQuarantinePrompt);
  const openExternal = useAppStore((s) => s.openExternal);
  const pushToast = useAppStore((s) => s.pushToast);

  const [expandedModId, setExpandedModId] = useState<string | null>(null);

  const missingIds = new Set(
    syncReport?.missing_mods.map((m) => m.mod_id) ?? [],
  );
  const outdatedMap = new Map(
    syncReport?.outdated_mods.map((m) => [m.mod_id, m]) ?? [],
  );
  const syncedIdSet = new Set(syncReport?.synced_mod_ids ?? []);

  const enabledMods = manifest?.mods.filter((m) => m.enabled) ?? [];
  const attentionMods = enabledMods.filter(
    (m) => missingIds.has(m.id) || outdatedMap.has(m.id),
  );
  const syncedMods = enabledMods.filter((m) => syncedIdSet.has(m.id));
  const configDrifts = syncReport?.config_drifts ?? [];

  const needsModCount = attentionMods.length;
  const mergeRequired = syncReport?.merge_required ?? false;
  const buildMismatch = syncReport?.build_mismatch ?? null;
  const isClean = syncReport?.is_clean ?? false;

  const statusTone = vanillaMode
    ? "sky"
    : !manifest
      ? "zinc"
      : isClean
        ? "emerald"
        : "amber";

  const heroHeadline = vanillaMode
    ? "Vanilla Mode is active."
    : !manifest
      ? "Connect your Squad Pack to get started."
      : isClean
        ? "Your squad pack is up to date."
        : needsModCount > 0
          ? `${needsModCount} mod${needsModCount === 1 ? "" : "s"} need attention before co-op.`
          : configDrifts.length > 0
            ? `${configDrifts.length} synced config${configDrifts.length === 1 ? "" : "s"} need an update.`
            : mergeRequired
              ? "Mods synced — one quick merge left."
              : buildMismatch
                ? "Steam game build differs from Squad Pack."
                : "Ready to sync.";

  const heroDescription = vanillaMode
    ? "All managed files are safely tucked in your Staging Area. Toggle Vanilla off in the header to restore your Squad Pack."
    : !manifest
      ? "Add your Squad Pack GitHub URL in Settings to fetch the manifest, compare versions, and sync tuned co-op configs."
      : isClean
        ? `All ${syncedMods.length} mods, Synced Configs, UE4SS, and merged assets match the squad manifest.`
        : needsModCount > 0
          ? "Download missing or outdated archives via Nexus (nxm://) or drop .zip / .7z files anywhere on this window."
          : configDrifts.length > 0
            ? "Apply the latest curator-tuned Synced Configs (always_sync backs up local files before overwriting)."
            : mergeRequired
              ? "Active Merge Inputs changed since the last merge. Run IRR Mod Merger to refresh pakchunk999-irrmm_P."
              : "Review the Steam build notice below before launching co-op.";

  const handleLaunchPlaceholder = () => {
    pushToast(
      "info",
      "Steam Launch Guard & steam://rungameid launch arrives in T9.",
    );
  };

  return (
    <div className="space-y-8">
      {/* Calm Hero Status Banner */}
      <section className="rounded-2xl border border-white/[0.08] bg-gradient-to-b from-white/[0.04] to-white/[0.015] p-7 sm:p-8 flex flex-col sm:flex-row sm:items-center justify-between gap-6">
        <div className="space-y-2.5 min-w-0">
          <div className="flex flex-wrap items-center gap-2 text-xs font-medium">
            <span
              className={`w-2 h-2 rounded-full shrink-0 ${
                statusTone === "sky"
                  ? "bg-sky-400"
                  : statusTone === "emerald"
                    ? "bg-emerald-400"
                    : statusTone === "amber"
                      ? "bg-amber-400"
                      : "bg-zinc-500"
              }`}
            />
            <span
              className={
                statusTone === "sky"
                  ? "text-sky-400"
                  : statusTone === "emerald"
                    ? "text-emerald-400"
                    : statusTone === "amber"
                      ? "text-amber-400"
                      : "text-zinc-400"
              }
            >
              {manifest
                ? `${manifest.pack_name} · v${manifest.pack_version}`
                : "No Squad Pack loaded"}
            </span>
            {gameInstall?.steam_build_id && (
              <span
                className={`px-2 py-0.5 rounded-full text-[11px] font-mono-tech border ${
                  buildMismatch
                    ? "border-amber-500/30 bg-amber-500/10 text-amber-300"
                    : "border-white/10 bg-white/[0.04] text-zinc-300"
                }`}
              >
                Steam Build {gameInstall.steam_build_id}
                {manifest
                  ? buildMismatch
                    ? " · Mismatch"
                    : " · Match"
                  : ""}
              </span>
            )}
          </div>

          <h1 className="text-2xl sm:text-3xl font-semibold tracking-tight text-white">
            {heroHeadline}
          </h1>
          <p className="text-sm text-zinc-400 max-w-xl leading-relaxed">
            {heroDescription}
          </p>
        </div>

        <div className="flex flex-col gap-2.5 shrink-0 sm:min-w-[200px]">
          {!manifest ? (
            <button
              type="button"
              onClick={() => setActiveTab("settings")}
              className="px-5 py-3 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-sm transition cursor-pointer inline-flex items-center justify-center gap-2"
            >
              <SettingsIcon className="w-4 h-4" />
              <span>Configure Pack</span>
            </button>
          ) : !vanillaMode && needsModCount === 0 && configDrifts.length > 0 ? (
            <button
              type="button"
              disabled={Boolean(busyAction)}
              onClick={() => void syncConfigs()}
              className="px-5 py-3 rounded-xl bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-sm transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-2"
            >
              <FileCode2 className="w-4 h-4" />
              <span>Sync Configs</span>
            </button>
          ) : !vanillaMode && needsModCount === 0 && mergeRequired ? (
            <button
              type="button"
              disabled={Boolean(busyAction)}
              onClick={() => void runMerger()}
              className="px-5 py-3 rounded-xl bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-sm transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-2"
            >
              <Layers className="w-4 h-4" />
              <span>Run IRR Mod Merger</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={handleLaunchPlaceholder}
              className={`px-5 py-3 rounded-xl font-semibold text-sm transition cursor-pointer inline-flex items-center justify-center gap-2 ${
                isClean || vanillaMode
                  ? "bg-emerald-400 hover:bg-emerald-300 text-zinc-950"
                  : "bg-white hover:bg-zinc-200 text-zinc-950"
              }`}
            >
              <Play className="w-4 h-4 fill-current" />
              <span>
                {vanillaMode ? "Launch (Vanilla)" : "Launch Incursion Red River"}
              </span>
            </button>
          )}

          <div className="flex items-center gap-2">
            {settings.squad_pack_url && (
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={() => void refreshSquadPack()}
                className="flex-1 px-3.5 py-2 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
              >
                <RefreshCw className="w-3.5 h-3.5" />
                <span>Refresh Pack</span>
              </button>
            )}
            {manifest && !vanillaMode && mergeRequired && needsModCount > 0 && (
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={() => void runMerger()}
                className="flex-1 px-3.5 py-2 rounded-xl border border-amber-500/30 bg-amber-500/10 text-xs text-amber-200 hover:bg-amber-500/20 transition cursor-pointer disabled:opacity-50"
              >
                Run Merger
              </button>
            )}
          </div>
        </div>
      </section>

      {/* Steam Build Mismatch Alert */}
      {buildMismatch && !vanillaMode && (
        <section className="rounded-2xl border border-amber-500/25 bg-amber-500/[0.06] px-5 py-4 flex items-start gap-3.5">
          <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
          <div className="text-xs space-y-1">
            <div className="font-medium text-amber-200">
              Steam Build Mismatch Detected
            </div>
            <p className="text-zinc-300 leading-relaxed">
              Your local Steam build is{" "}
              <span className="font-mono-tech text-white">
                {buildMismatch.installed_build_id ?? "unknown"}
              </span>
              , while this Squad Pack was tested against build{" "}
              <span className="font-mono-tech text-white">
                {buildMismatch.tested_build_id}
              </span>
              . Mods or UE4SS offsets may need a curator update after a game
              patch.
            </p>
          </div>
        </section>
      )}

      {/* Pre-existing Unmanaged Files Quarantine Prompt */}
      {unmanagedFiles.length > 0 && !quarantineDismissed && (
        <section className="rounded-2xl border border-amber-500/30 bg-amber-500/[0.05] p-5 space-y-4">
          <div className="flex items-start justify-between gap-4">
            <div className="flex items-start gap-3">
              <div className="w-8 h-8 rounded-lg bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
                <ShieldAlert className="w-4 h-4 text-amber-400" />
              </div>
              <div className="space-y-1">
                <h2 className="text-sm font-semibold text-white">
                  {unmanagedFiles.length} pre-existing unmanaged file
                  {unmanagedFiles.length === 1 ? "" : "s"} detected
                </h2>
                <p className="text-xs text-zinc-400 leading-relaxed">
                  Files outside the Deployment Ledger were found in{" "}
                  <span className="font-mono-tech text-zinc-300">~mods</span> or{" "}
                  <span className="font-mono-tech text-zinc-300">ue4ss</span>.
                  Quarantine moves them safely to{" "}
                  <span className="font-mono-tech text-zinc-300">
                    backups/pre-existing/
                  </span>{" "}
                  so co-op matches the Squad Pack cleanly.
                </p>
              </div>
            </div>
          </div>

          <div className="rounded-xl bg-black/30 border border-white/[0.06] px-4 py-3 font-mono-tech text-[11px] text-zinc-300 space-y-1 max-h-36 overflow-y-auto">
            {unmanagedFiles.slice(0, 8).map((file) => (
              <div key={file} className="truncate">
                {file}
              </div>
            ))}
            {unmanagedFiles.length > 8 && (
              <div className="text-zinc-500">
                +{unmanagedFiles.length - 8} more files
              </div>
            )}
          </div>

          <div className="flex items-center justify-end gap-2.5">
            <button
              type="button"
              onClick={dismissQuarantinePrompt}
              className="px-3.5 py-2 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer"
            >
              Not Now
            </button>
            <button
              type="button"
              disabled={quarantining}
              onClick={() => void confirmQuarantine()}
              className="px-4 py-2 rounded-xl bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50"
            >
              {quarantining ? "Quarantining..." : "Quarantine to Backup"}
            </button>
          </div>
        </section>
      )}

      {/* Needs Attention Block */}
      {manifest && (attentionMods.length > 0 || configDrifts.length > 0) && (
        <section className="space-y-3">
          <div className="flex items-center justify-between px-1">
            <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-500">
              Needs Attention ({attentionMods.length + configDrifts.length})
            </h2>
            {configDrifts.length > 0 && !vanillaMode && (
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={() => void syncConfigs()}
                className="text-xs text-amber-300 hover:text-amber-200 transition cursor-pointer disabled:opacity-50"
              >
                Sync {configDrifts.length} Config
                {configDrifts.length === 1 ? "" : "s"} →
              </button>
            )}
          </div>

          <div className="rounded-2xl border border-amber-500/20 bg-amber-500/[0.03] divide-y divide-white/[0.06] overflow-hidden">
            {attentionMods.map((mod) => {
              const outdated = outdatedMap.get(mod.id);
              const tags = getModTypeTags(mod);
              const downloadUrl = getModDownloadUrl(mod);

              return (
                <div
                  key={mod.id}
                  className="p-4 sm:px-5 flex flex-col sm:flex-row sm:items-center justify-between gap-4"
                >
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-sm text-white">
                        {mod.name}
                      </span>
                      <span className="text-[11px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 font-medium">
                        {outdated
                          ? outdated.installed_version
                            ? `v${outdated.installed_version} → v${mod.version}`
                            : `Update to v${mod.version}`
                          : `Missing · v${mod.version}`}
                      </span>
                      {tags.map((tag) => (
                        <span
                          key={tag}
                          className="px-1.5 py-0.5 rounded-md bg-white/[0.05] text-zinc-400 font-mono-tech text-[10px]"
                        >
                          {tag}
                        </span>
                      ))}
                    </div>
                    <div className="text-xs text-zinc-400 flex flex-wrap items-center gap-2">
                      <span>by {mod.author}</span>
                      <span className="text-zinc-600">·</span>
                      <span className="font-mono-tech text-[11px] text-zinc-500">
                        SHA {mod.sha256.slice(0, 10)}…
                      </span>
                    </div>
                  </div>

                  <button
                    type="button"
                    onClick={() => void openExternal(downloadUrl)}
                    className="shrink-0 px-4 py-2 rounded-xl bg-white text-zinc-950 hover:bg-zinc-200 text-xs font-semibold transition cursor-pointer inline-flex items-center justify-center gap-1.5"
                  >
                    <span>
                      {mod.source.type === "nexus"
                        ? "Download on Nexus"
                        : "Download Archive"}
                    </span>
                    <ExternalLink className="w-3.5 h-3.5" />
                  </button>
                </div>
              );
            })}

            {configDrifts.map((drift) => (
              <div
                key={`${drift.mod_id}:${drift.target_rel_path}`}
                className="p-4 sm:px-5 flex flex-col sm:flex-row sm:items-center justify-between gap-3 bg-white/[0.01]"
              >
                <div className="space-y-1 min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <FileCode2 className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                    <span className="font-mono-tech text-xs text-zinc-200 truncate">
                      {drift.target_rel_path}
                    </span>
                    <span className="text-[10px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 font-medium">
                      {drift.reason === "missing"
                        ? "Config Missing"
                        : "Config Drifted"}
                    </span>
                    <span
                      className={`px-2 py-0.5 rounded-md font-mono-tech text-[10px] ${
                        drift.policy === "always_sync"
                          ? "bg-sky-500/10 text-sky-300"
                          : "bg-purple-500/10 text-purple-300"
                      }`}
                    >
                      {drift.policy}
                    </span>
                  </div>
                  <div className="text-[11px] text-zinc-500 pl-5">
                    Mod: <span className="text-zinc-300">{drift.mod_id}</span> ·
                    Repo:{" "}
                    <span className="font-mono-tech">{drift.repo_path}</span>
                  </div>
                </div>
                <button
                  type="button"
                  disabled={Boolean(busyAction) || vanillaMode}
                  onClick={() => void syncConfigs()}
                  className="shrink-0 px-3.5 py-1.5 rounded-xl border border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 text-xs font-medium transition cursor-pointer disabled:opacity-50"
                >
                  Sync Config
                </button>
              </div>
            ))}
          </div>
        </section>
      )}

      {/* Synced & Ready Expandable Rows */}
      {manifest && (
        <section className="space-y-3">
          <div className="flex items-center justify-between px-1">
            <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-500">
              Synced & Ready ({syncedMods.length})
            </h2>
            <span className="text-xs text-zinc-500">
              Click any mod to inspect tags &amp; Synced Configs
            </span>
          </div>

          {syncedMods.length === 0 ? (
            <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-8 text-center space-y-2">
              <Archive className="w-5 h-5 text-zinc-500 mx-auto" />
              <p className="text-xs text-zinc-400">
                No mods are synced yet. Download mods above or drop{" "}
                <span className="font-mono-tech text-zinc-200">.zip</span> /{" "}
                <span className="font-mono-tech text-zinc-200">.7z</span>{" "}
                archives anywhere on this window.
              </p>
            </div>
          ) : (
            <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] divide-y divide-white/[0.06] overflow-hidden">
              {syncedMods.map((mod) => {
                const isOpen = expandedModId === mod.id;
                const tags = getModTypeTags(mod);
                const deployed = installedMods[mod.id];

                return (
                  <div key={mod.id}>
                    <button
                      type="button"
                      onClick={() =>
                        setExpandedModId(isOpen ? null : mod.id)
                      }
                      className="w-full p-4 sm:px-5 flex items-center justify-between gap-4 hover:bg-white/[0.02] transition text-left cursor-pointer"
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <span className="w-2 h-2 rounded-full bg-emerald-400 shrink-0" />
                        <span className="font-medium text-sm text-zinc-100 truncate">
                          {mod.name}
                        </span>
                        <span className="text-xs text-zinc-500 truncate">
                          by {mod.author}
                        </span>
                      </div>
                      <div className="flex items-center gap-3 shrink-0">
                        <span className="font-mono-tech text-xs text-zinc-400">
                          v{deployed?.version ?? mod.version}
                        </span>
                        {isOpen ? (
                          <ChevronUp className="w-4 h-4 text-zinc-500" />
                        ) : (
                          <ChevronDown className="w-4 h-4 text-zinc-500" />
                        )}
                      </div>
                    </button>

                    {isOpen && (
                      <div className="px-5 pb-4 pt-3 bg-black/25 text-xs space-y-3 border-t border-white/[0.04]">
                        <div className="flex flex-wrap items-center gap-2">
                          {tags.map((tag) => (
                            <span
                              key={tag}
                              className="px-2 py-0.5 rounded-md bg-white/[0.05] text-zinc-300 font-mono-tech text-[10px]"
                            >
                              {tag}
                            </span>
                          ))}
                          <span className="px-2 py-0.5 rounded-md bg-white/[0.04] text-zinc-400 font-mono-tech text-[10px]">
                            Load Order #{mod.load_order}
                          </span>
                          {mod.source.type === "nexus" && (
                            <span className="px-2 py-0.5 rounded-md bg-white/[0.04] text-zinc-400 font-mono-tech text-[10px]">
                              Nexus #{mod.source.mod_id}
                            </span>
                          )}
                        </div>

                        {mod.configs.length > 0 ? (
                          <div className="space-y-1.5">
                            <div className="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">
                              Synced Configs
                            </div>
                            <div className="flex flex-wrap gap-2">
                              {mod.configs.map((cfg) => (
                                <span
                                  key={cfg.target_rel_path}
                                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-emerald-500/10 border border-emerald-500/15 text-emerald-300 font-mono-tech text-[10px]"
                                >
                                  <span>{cfg.target_rel_path}</span>
                                  <span className="px-1.5 py-0.5 rounded bg-black/30 text-[9px] text-zinc-200">
                                    {cfg.policy}
                                  </span>
                                </span>
                              ))}
                            </div>
                          </div>
                        ) : (
                          <div className="text-zinc-500">
                            No Synced Configs attached to this Mod Entry.
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
