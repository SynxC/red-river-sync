import { useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Download,
  ExternalLink,
  FileCode2,
  FolderOpen,
  FolderSearch,
  Layers,
  Play,
  RefreshCw,
  RotateCcw,
  Settings as SettingsIcon,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";

import { getModDownloadUrl, getModTypeTags } from "../lib/modHelpers";
import { getEligibleUpdateQueueMods, getQueueProgress } from "../lib/updateQueue";
import { useAppStore } from "../store/useAppStore";
import type { LaunchWarningKind } from "../types";
import { ModUpdateProgressBar } from "./ModUpdateProgressBar";
import { Ue4ssCompatibilityAlert } from "./Ue4ssCompatibilityAlert";
import { UpdateQueuePanel } from "./UpdateQueuePanel";

const WARNING_KIND_LABEL: Record<LaunchWarningKind, string> = {
  missing_mods: "Missing Mods",
  outdated_mods: "Outdated Mods",
  required_mods_disabled: "Required Mods Disabled",
  config_drift: "Config Drift",
  merge_required: "Stale Merge",
  build_mismatch: "Build Mismatch",
  ue4ss_missing: "UE4SS Missing",
  ue4ss_outdated: "UE4SS Outdated",
  ue4ss_incompatible: "UE4SS Compatibility",
};

function formatVersionLabel(version: string): string {
  const trimmed = version.trim();
  return /^v/i.test(trimmed) ? trimmed : `v${trimmed}`;
}

export function SyncView() {
  const manifest = useAppStore((s) => s.manifest);
  const curatorDraft = useAppStore((s) => s.curatorDraft);
  const syncReport = useAppStore((s) => s.syncReport);
  const installedMods = useAppStore((s) => s.installedMods);
  const gameInstall = useAppStore((s) => s.gameInstall);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const busyAction = useAppStore((s) => s.busyAction);
  const fetchingSquadPack = useAppStore((s) => s.fetchingSquadPack);
  const unmanagedFiles = useAppStore((s) => s.unmanagedFiles);
  const detectedExistingMods = useAppStore((s) => s.detectedExistingMods);
  const scanningExistingMods = useAppStore((s) => s.scanningExistingMods);
  const adoptingModIds = useAppStore((s) => s.adoptingModIds);
  const quarantineDismissed = useAppStore((s) => s.quarantineDismissed);
  const quarantining = useAppStore((s) => s.quarantining);
  const restoringQuarantine = useAppStore((s) => s.restoringQuarantine);
  const directoryStatus = useAppStore((s) => s.directoryStatus);
  const settings = useAppStore((s) => s.settings);
  const platform = useAppStore((s) => s.platform);
  const launchPreflight = useAppStore((s) => s.launchPreflight);
  const launchingGame = useAppStore((s) => s.launchingGame);
  const cleaningDisabledMods = useAppStore((s) => s.cleaningDisabledMods);
  const modUpdateProgress = useAppStore((s) => s.modUpdateProgress);
  const clearModUpdateProgress = useAppStore((s) => s.clearModUpdateProgress);
  const updateQueue = useAppStore((s) => s.updateQueue);
  const startUpdateQueue = useAppStore((s) => s.startUpdateQueue);

  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const refreshSquadPack = useAppStore((s) => s.refreshSquadPack);
  const seedDevSandbox = useAppStore((s) => s.seedDevSandbox);
  const syncConfigs = useAppStore((s) => s.syncConfigs);
  const syncUe4ss = useAppStore((s) => s.syncUe4ss);
  const runMerger = useAppStore((s) => s.runMerger);
  const cleanupDisabledMods = useAppStore((s) => s.cleanupDisabledMods);
  const confirmQuarantine = useAppStore((s) => s.confirmQuarantine);
  const restoreQuarantinedFiles = useAppStore((s) => s.restoreQuarantinedFiles);
  const scanExistingMods = useAppStore((s) => s.scanExistingMods);
  const adoptExistingMods = useAppStore((s) => s.adoptExistingMods);
  const openDirectory = useAppStore((s) => s.openDirectory);
  const dismissQuarantinePrompt = useAppStore((s) => s.dismissQuarantinePrompt);
  const openExternal = useAppStore((s) => s.openExternal);
  const requestLaunchGame = useAppStore((s) => s.requestLaunchGame);
  const confirmLaunchGame = useAppStore((s) => s.confirmLaunchGame);
  const dismissLaunchPreflight = useAppStore((s) => s.dismissLaunchPreflight);

  const [expandedModId, setExpandedModId] = useState<string | null>(null);

  const missingIds = new Set(
    syncReport?.missing_mods.map((m) => m.mod_id) ?? [],
  );
  const outdatedMap = new Map(
    syncReport?.outdated_mods.map((m) => [m.mod_id, m]) ?? [],
  );
  const syncedIdSet = new Set(syncReport?.synced_mod_ids ?? []);

  const enabledMods = manifest?.mods.filter((m) => m.enabled) ?? [];
  const manifestModById = new Map(enabledMods.map((m) => [m.id, m]));
  const adoptableDetectedMods = detectedExistingMods.filter(
    (d) => d.confidence !== "version_mismatch",
  );
  const allAdoptableVerified =
    adoptableDetectedMods.length > 0 &&
    adoptableDetectedMods.every((d) => d.confidence === "verified");
  const attentionMods = enabledMods.filter(
    (m) => missingIds.has(m.id) || outdatedMap.has(m.id),
  );
  const queueEligibleMods =
    manifest && syncReport
      ? getEligibleUpdateQueueMods(manifest, syncReport)
      : [];
  const queueRunning = Boolean(
    updateQueue && !getQueueProgress(updateQueue).isFinished,
  );
  const syncedMods = enabledMods.filter((m) => syncedIdSet.has(m.id));
  const configDrifts = syncReport?.config_drifts ?? [];
  const disabledModsToClean = syncReport?.disabled_mods_to_clean ?? [];
  const locallyDisabledRequired =
    syncReport?.locally_disabled_required_mods ?? [];
  const allManifestModsById = new Map(
    (manifest?.mods ?? []).map((m) => [m.id, m]),
  );

  const needsModCount = attentionMods.length;
  const mergeRequired = syncReport?.merge_required ?? false;
  const buildMismatch = syncReport?.build_mismatch ?? null;
  const ue4ssStatus = syncReport?.ue4ss_status ?? null;
  const ue4ssNeedsAttention = Boolean(
    ue4ssStatus && ue4ssStatus.status !== "synced",
  );
  const ue4ssCompatibility = syncReport?.ue4ss_compatibility ?? null;
  const hasUe4ssConflict = ue4ssCompatibility?.has_incompatible ?? false;
  const incompatibleUe4ssModNames =
    ue4ssCompatibility?.entries
      .filter((entry) => entry.compatibility.status === "incompatible")
      .map((entry) => entry.mod_name) ?? [];
  const ue4ssConflictTooltip = hasUe4ssConflict
    ? `Blocked by UE4SS compatibility conflict (${incompatibleUe4ssModNames.join(", ")}). Update Mod Entries or pin a compatible UE4SS version first.`
    : undefined;
  const ue4ssProgress = modUpdateProgress["ue4ss"];
  const needsAttentionCount =
    (ue4ssNeedsAttention ? 1 : 0) + attentionMods.length + configDrifts.length;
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
        : hasUe4ssConflict
          ? "UE4SS compatibility conflict detected."
          : ue4ssNeedsAttention && needsModCount === 0
            ? ue4ssStatus?.status === "missing"
              ? "UE4SS runtime needs to be installed."
              : "UE4SS runtime needs an update."
            : needsModCount > 0
              ? `${needsModCount} mod${needsModCount === 1 ? "" : "s"} need attention before co-op.`
              : disabledModsToClean.length > 0
                ? `${disabledModsToClean.length} disabled mod${disabledModsToClean.length === 1 ? "" : "s"} can be cleaned up.`
                : locallyDisabledRequired.length > 0
                  ? `${locallyDisabledRequired.length} required mod${locallyDisabledRequired.length === 1 ? "" : "s"} disabled locally.`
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
        : hasUe4ssConflict
          ? "One or more enabled Mod Entries declare a UE4SS Requirement that excludes the pinned UE4SS version."
          : ue4ssNeedsAttention && needsModCount === 0
            ? `Install or update UE4SS to ${formatVersionLabel(manifest.ue4ss.version)} below. Your existing mods.txt and UE4SS-settings.ini will be preserved.`
            : needsModCount > 0
              ? "Start the Update Queue to download missing or outdated mods on Nexus automatically from your Downloads folder, or drop .zip / .7z / .rar archives onto this window."
              : disabledModsToClean.length > 0
                ? "The Curator disabled one or more mods in this Squad Pack that still have files installed on disk. Clean them up below before co-op."
                : locallyDisabledRequired.length > 0
                  ? "One or more co-op required Mod Entries are toggled off locally. Re-enable them in Mods View for squad co-op, or click Launch Game and choose Launch Anyway for solo play."
                  : configDrifts.length > 0
                    ? "Apply the latest curator-tuned Synced Configs (always_sync backs up local files before overwriting)."
                    : mergeRequired
                      ? "Active Merge Inputs changed since the last merge. Run IRR Mod Merger to refresh pakchunk999-irrmm_P."
                      : "Review the Steam build notice below before launching co-op.";

  const handleLaunchClick = () => {
    void requestLaunchGame();
  };

  const primaryIsSyncOrMerge =
    Boolean(manifest) &&
    !vanillaMode &&
    needsModCount === 0 &&
    (configDrifts.length > 0 || mergeRequired);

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
            {settings.curator_mode && curatorDraft && (
              <span className="px-2 py-0.5 rounded-full bg-violet-500/15 border border-violet-400/30 text-violet-300 text-[10px] font-medium">
                Curator Draft active
              </span>
            )}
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
            <>
              <button
                type="button"
                onClick={() => setActiveTab("settings")}
                className="px-5 py-3 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-sm transition cursor-pointer inline-flex items-center justify-center gap-2"
              >
                <SettingsIcon className="w-4 h-4" />
                <span>Configure Pack</span>
              </button>
              {platform?.is_mock_sandbox && (
                <button
                  type="button"
                  disabled={Boolean(busyAction)}
                  onClick={() => void seedDevSandbox()}
                  className="px-4 py-2 rounded-xl border border-sky-500/30 bg-sky-500/10 hover:bg-sky-500/20 text-sky-200 font-medium text-xs transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
                >
                  <FolderSearch className="w-3.5 h-3.5" />
                  <span>Load Dev Sandbox Pack</span>
                </button>
              )}
            </>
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
              disabled={launchingGame || Boolean(busyAction)}
              onClick={handleLaunchClick}
              className={`px-5 py-3 rounded-xl font-semibold text-sm transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-2 ${
                isClean || vanillaMode
                  ? "bg-emerald-400 hover:bg-emerald-300 text-zinc-950"
                  : "bg-white hover:bg-zinc-200 text-zinc-950"
              }`}
            >
              <Play className="w-4 h-4 fill-current" />
              <span>
                {launchingGame
                  ? "Checking Pre-Flight..."
                  : vanillaMode
                    ? "Launch (Vanilla)"
                    : "Launch Incursion Red River"}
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
                <RefreshCw
                  className={`w-3.5 h-3.5 ${fetchingSquadPack ? "animate-spin" : ""}`}
                />
                <span>
                  {fetchingSquadPack ? "Refreshing..." : "Refresh Pack"}
                </span>
              </button>
            )}
            {primaryIsSyncOrMerge && (
              <button
                type="button"
                disabled={launchingGame || Boolean(busyAction)}
                onClick={handleLaunchClick}
                className="flex-1 px-3.5 py-2 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
              >
                <Play className="w-3 h-3 fill-current" />
                <span>Launch</span>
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

      {/* Quick Folders & Quarantine Bar */}
      {(gameInstall || directoryStatus) && (
        <section className="flex flex-wrap items-center justify-between gap-2.5 px-1">
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={!directoryStatus?.game_root_exists}
              onClick={() => void openDirectory("game_root")}
              title={
                directoryStatus?.game_root_exists
                  ? `Open ${directoryStatus.game_root}`
                  : "Game folder not detected"
              }
              className="px-3 py-1.5 rounded-xl border border-white/[0.08] bg-white/[0.02] hover:bg-white/[0.06] text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
            >
              <FolderOpen className="w-3.5 h-3.5 text-zinc-400" />
              <span>Game Folder</span>
            </button>

            <button
              type="button"
              disabled={!directoryStatus?.paks_dir_exists}
              onClick={() => void openDirectory("paks_mods")}
              title={
                directoryStatus?.paks_dir_exists
                  ? `Open ${directoryStatus.paks_dir}`
                  : "Paks folder does not exist yet"
              }
              className="px-3 py-1.5 rounded-xl border border-white/[0.08] bg-white/[0.02] hover:bg-white/[0.06] text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
            >
              <FolderOpen className="w-3.5 h-3.5 text-zinc-400" />
              <span>Paks</span>
            </button>

            <button
              type="button"
              disabled={!directoryStatus?.ue4ss_mods_dir_exists}
              onClick={() => void openDirectory("ue4ss_mods")}
              title={
                directoryStatus?.ue4ss_mods_dir_exists
                  ? `Open ${directoryStatus.ue4ss_mods_dir}`
                  : "UE4SS Mods folder does not exist yet"
              }
              className="px-3 py-1.5 rounded-xl border border-white/[0.08] bg-white/[0.02] hover:bg-white/[0.06] text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center gap-1.5"
            >
              <FolderOpen className="w-3.5 h-3.5 text-zinc-400" />
              <span>UE4SS Mods</span>
            </button>

            <button
              type="button"
              onClick={() => void openDirectory("quarantine")}
              title={
                directoryStatus?.quarantine_dir
                  ? `Open ${directoryStatus.quarantine_dir}`
                  : "Open quarantine backup folder"
              }
              className="px-3 py-1.5 rounded-xl border border-white/[0.08] bg-white/[0.02] hover:bg-white/[0.06] text-xs text-zinc-300 hover:text-white transition cursor-pointer inline-flex items-center gap-1.5"
            >
              <FolderOpen className="w-3.5 h-3.5 text-amber-400/80" />
              <span>Quarantine</span>
              {(directoryStatus?.quarantined_files.length ?? 0) > 0 && (
                <span className="px-1.5 py-0.2 rounded-full bg-amber-500/20 text-amber-300 text-[10px] font-semibold">
                  {directoryStatus?.quarantined_files.length}
                </span>
              )}
            </button>

            {manifest && !vanillaMode && (
              <button
                type="button"
                disabled={scanningExistingMods || Boolean(busyAction)}
                onClick={() => void scanExistingMods()}
                title="Rescan your game folder to detect manually deleted files, adoptable Squad Pack mods, and unmanaged files"
                className="px-3 py-1.5 rounded-xl border border-white/[0.08] bg-white/[0.02] hover:bg-white/[0.06] text-xs text-zinc-300 hover:text-white transition cursor-pointer disabled:opacity-40 inline-flex items-center gap-1.5"
              >
                <FolderSearch
                  className={`w-3.5 h-3.5 text-sky-400/80 ${scanningExistingMods ? "animate-pulse" : ""}`}
                />
                <span>
                  {scanningExistingMods
                    ? "Rescanning..."
                    : "Rescan Game Folder"}
                </span>
              </button>
            )}
          </div>

          {(directoryStatus?.quarantined_files.length ?? 0) > 0 && (
            <button
              type="button"
              disabled={restoringQuarantine || Boolean(busyAction)}
              onClick={() => void restoreQuarantinedFiles()}
              className="px-3 py-1.5 rounded-xl border border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-xs text-amber-200 font-medium transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>
                {restoringQuarantine
                  ? "Restoring..."
                  : `Restore Quarantined (${directoryStatus?.quarantined_files.length})`}
              </span>
            </button>
          )}
        </section>
      )}

      {/* UE4SS Compatibility Alert */}
      {!vanillaMode && (
        <Ue4ssCompatibilityAlert report={ue4ssCompatibility} mode="sync" />
      )}

      {/* Curator-Disabled Mods Cleanup Prompt (R5) */}
      {manifest && !vanillaMode && disabledModsToClean.length > 0 && (
        <section className="rounded-2xl border border-amber-500/30 bg-amber-500/[0.06] p-5 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="flex items-start gap-3">
            <div className="w-8 h-8 rounded-lg bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
              <Trash2 className="w-4 h-4 text-amber-400" />
            </div>
            <div className="space-y-1">
              <h2 className="text-sm font-semibold text-white">
                {disabledModsToClean.length} Curator-disabled mod
                {disabledModsToClean.length === 1 ? "" : "s"} still on disk
              </h2>
              <p className="text-xs text-zinc-300 leading-relaxed">
                Disabled in the Squad Pack:{" "}
                <span className="font-medium text-white">
                  {disabledModsToClean
                    .map((id) => allManifestModsById.get(id)?.name ?? id)
                    .join(", ")}
                </span>
                . Clean up their managed files from your game directory to match
                the squad.
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={cleaningDisabledMods || Boolean(busyAction)}
            onClick={() => void cleanupDisabledMods()}
            className="shrink-0 px-4 py-2 rounded-xl bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
          >
            <Trash2 className="w-3.5 h-3.5" />
            <span>
              {cleaningDisabledMods ? "Cleaning up..." : "Clean Up Disabled Mods"}
            </span>
          </button>
        </section>
      )}

      {/* Required Mods Disabled Locally Notice (R5) */}
      {manifest && !vanillaMode && locallyDisabledRequired.length > 0 && (
        <section className="rounded-2xl border border-amber-500/25 bg-amber-500/[0.05] px-5 py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="flex items-start gap-3">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <div className="text-xs space-y-1">
              <div className="font-medium text-amber-200">
                {locallyDisabledRequired.length} required Mod{" "}
                {locallyDisabledRequired.length === 1 ? "Entry" : "Entries"}{" "}
                disabled locally
              </div>
              <p className="text-zinc-300 leading-relaxed">
                Turned off locally:{" "}
                <span className="font-medium text-white">
                  {locallyDisabledRequired
                    .map((id) => allManifestModsById.get(id)?.name ?? id)
                    .join(", ")}
                </span>
                . Re-enable before joining squad co-op, or launch anyway for solo
                play.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => setActiveTab("mods")}
            className="shrink-0 px-3.5 py-2 rounded-xl border border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 font-medium text-xs transition cursor-pointer"
          >
            Manage in Mods
          </button>
        </section>
      )}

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

      {/* Existing Installed Mods Detection & Adoption */}
      {manifest && !vanillaMode && detectedExistingMods.length > 0 && (
        <section className="rounded-2xl border border-sky-500/25 bg-sky-500/[0.04] p-5 space-y-4">
          <div className="flex flex-col sm:flex-row sm:items-start justify-between gap-4">
            <div className="flex items-start gap-3">
              <div className="w-8 h-8 rounded-lg bg-sky-500/15 border border-sky-500/30 flex items-center justify-center shrink-0">
                <FolderSearch className="w-4 h-4 text-sky-400" />
              </div>
              <div className="space-y-1">
                <h2 className="text-sm font-semibold text-white">
                  {detectedExistingMods.length} existing mod
                  {detectedExistingMods.length === 1 ? "" : "s"} detected in
                  game folder
                </h2>
                <p className="text-xs text-zinc-400 leading-relaxed">
                  Adopting existing mods copies their files into your Staging
                  Area and tracks them in the Deployment Ledger so you don&apos;t
                  need to re-download them (and Vanilla Mode stays reversible).
                </p>
              </div>
            </div>

            {adoptableDetectedMods.length > 0 && (
              <button
                type="button"
                disabled={Boolean(busyAction) || adoptingModIds.length > 0}
                onClick={() =>
                  void adoptExistingMods(
                    adoptableDetectedMods.map((d) => d.mod_id),
                  )
                }
                className={`shrink-0 px-4 py-2 rounded-xl text-xs font-semibold transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5 ${
                  allAdoptableVerified
                    ? "bg-emerald-400 hover:bg-emerald-300 text-zinc-950"
                    : "bg-sky-400 hover:bg-sky-300 text-zinc-950"
                }`}
              >
                <CheckCircle2 className="w-3.5 h-3.5" />
                <span>
                  {adoptingModIds.length > 1
                    ? "Adopting..."
                    : `Adopt All (${adoptableDetectedMods.length})`}
                </span>
              </button>
            )}
          </div>

          <div className="rounded-xl border border-white/[0.06] bg-black/25 divide-y divide-white/[0.05] overflow-hidden">
            {detectedExistingMods.map((detected) => {
              const isAdoptingThis = adoptingModIds.includes(detected.mod_id);
              const modEntry = manifestModById.get(detected.mod_id);
              const downloadUrl = modEntry ? getModDownloadUrl(modEntry) : null;

              return (
                <div
                  key={detected.mod_id}
                  className="p-3.5 sm:px-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
                >
                  <div className="space-y-1 min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-xs font-medium text-white">
                        {detected.mod_name}
                      </span>
                      <span className="font-mono-tech text-[11px] text-zinc-400">
                        v{detected.expected_version}
                      </span>
                      {detected.confidence === "verified" && (
                        <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[10px] font-medium">
                          SHA-256 Verified
                        </span>
                      )}
                      {detected.confidence === "heuristic" && (
                        <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[10px] font-medium">
                          Matched on Disk · Unverified
                        </span>
                      )}
                      {detected.confidence === "version_mismatch" && (
                        <span className="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-[10px] font-medium">
                          Version Mismatch
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-zinc-400">
                      {detected.reason}
                    </div>
                  </div>

                  {detected.confidence === "version_mismatch" ? (
                    downloadUrl && (
                      <button
                        type="button"
                        onClick={() => void openExternal(downloadUrl)}
                        className="shrink-0 px-3 py-1.5 rounded-xl border border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 text-xs font-medium transition cursor-pointer inline-flex items-center gap-1.5"
                      >
                        <span>Download Pinned</span>
                        <ExternalLink className="w-3 h-3" />
                      </button>
                    )
                  ) : (
                    <button
                      type="button"
                      disabled={Boolean(busyAction) || adoptingModIds.length > 0}
                      onClick={() => void adoptExistingMods([detected.mod_id])}
                      className="shrink-0 px-3 py-1.5 rounded-xl border border-white/10 bg-white/[0.06] hover:bg-white/[0.12] text-zinc-100 text-xs font-medium transition cursor-pointer disabled:opacity-50"
                    >
                      {isAdoptingThis ? "Adopting..." : "Adopt"}
                    </button>
                  )}
                </div>
              );
            })}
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

          <div className="rounded-xl bg-black/30 border border-white/[0.06] px-4 py-3 font-mono-tech text-[11px] text-zinc-300 space-y-1 max-h-40 overflow-y-auto">
            {unmanagedFiles.map((file) => (
              <div key={file} className="truncate" title={file}>
                {file}
              </div>
            ))}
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

      {/* Active Update Queue Panel */}
      {manifest && !vanillaMode && updateQueue && <UpdateQueuePanel />}

      {/* Needs Attention Block */}
      {manifest && needsAttentionCount > 0 && (
        <section className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2 px-1">
            <h2 className="text-xs font-medium uppercase tracking-wider text-zinc-500">
              Needs Attention ({needsAttentionCount})
            </h2>
            <div className="flex items-center gap-3">
              {queueEligibleMods.length > 0 && !vanillaMode && (
                <button
                  type="button"
                  disabled={queueRunning || Boolean(busyAction)}
                  onClick={() => void startUpdateQueue()}
                  className="px-3.5 py-1.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
                >
                  <Download className="w-3.5 h-3.5" />
                  <span>
                    {queueRunning
                      ? "Update Queue Active"
                      : `Update All (${queueEligibleMods.length})`}
                  </span>
                </button>
              )}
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
          </div>

          <div className="rounded-2xl border border-amber-500/20 bg-amber-500/[0.03] divide-y divide-white/[0.06] overflow-hidden">
            {ue4ssNeedsAttention && ue4ssStatus && ue4ssStatus.status !== "synced" && (
              <div className="p-4 sm:px-5 space-y-2">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-sm text-white">
                        UE4SS Runtime
                      </span>
                      <span className="text-[11px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 font-medium">
                        {ue4ssStatus.status === "outdated"
                          ? `${formatVersionLabel(ue4ssStatus.installed_version)} → ${formatVersionLabel(ue4ssStatus.expected_version)}`
                          : `Missing · ${formatVersionLabel(ue4ssStatus.expected_version)}`}
                      </span>
                      <span className="px-1.5 py-0.5 rounded-md bg-white/[0.05] text-zinc-400 font-mono-tech text-[10px]">
                        UE4SS
                      </span>
                      {manifest.ue4ss.settings_override && (
                        <span className="px-1.5 py-0.5 rounded-md bg-sky-500/10 text-sky-300 font-mono-tech text-[10px]">
                          settings_override
                        </span>
                      )}
                    </div>
                    <div className="text-xs text-zinc-400 flex flex-wrap items-center gap-2">
                      <span>Required by Squad Pack</span>
                      <span className="text-zinc-600">·</span>
                      <span className="font-mono-tech text-[11px] text-zinc-500">
                        SHA {manifest.ue4ss.sha256.slice(0, 10)}…
                      </span>
                    </div>
                  </div>

                  <span
                    className="inline-flex shrink-0"
                    title={
                      ue4ssConflictTooltip ??
                      (vanillaMode
                        ? "Disable Vanilla Mode to install or update UE4SS."
                        : undefined)
                    }
                  >
                    <button
                      type="button"
                      disabled={
                        hasUe4ssConflict || vanillaMode || Boolean(busyAction)
                      }
                      onClick={() => void syncUe4ss()}
                      className="px-4 py-2 rounded-xl bg-white text-zinc-950 hover:bg-zinc-200 text-xs font-semibold transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed inline-flex items-center justify-center gap-1.5"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>
                        {ue4ssStatus.status === "outdated"
                          ? "Update UE4SS"
                          : "Install UE4SS"}
                      </span>
                    </button>
                  </span>
                </div>

                {ue4ssProgress && (
                  <ModUpdateProgressBar
                    progress={ue4ssProgress}
                    onDismiss={() => clearModUpdateProgress("ue4ss")}
                  />
                )}
              </div>
            )}

            {attentionMods.map((mod) => {
              const outdated = outdatedMap.get(mod.id);
              const tags = getModTypeTags(mod);
              const downloadUrl = getModDownloadUrl(mod);
              const progress = modUpdateProgress[mod.id];

              return (
                <div
                  key={mod.id}
                  className="p-4 sm:px-5 space-y-2"
                >
                  <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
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

                    {mod.source.type === "nexus" && !vanillaMode ? (
                      <button
                        type="button"
                        disabled={queueRunning || Boolean(busyAction)}
                        onClick={() => void startUpdateQueue(mod.id)}
                        className="shrink-0 px-4 py-2 rounded-xl bg-white text-zinc-950 hover:bg-zinc-200 text-xs font-semibold transition cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
                      >
                        <Download className="w-3.5 h-3.5" />
                        <span>Update</span>
                      </button>
                    ) : (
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
                    )}
                  </div>

                  {progress && (
                    <ModUpdateProgressBar
                      progress={progress}
                      onDismiss={() => clearModUpdateProgress(mod.id)}
                    />
                  )}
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
                <span className="font-mono-tech text-zinc-200">.7z</span> /{" "}
                <span className="font-mono-tech text-zinc-200">.rar</span>{" "}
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

      {/* Soft Pre-Flight Launch Guard Modal */}
      {launchPreflight && !launchPreflight.can_launch_cleanly && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby="launch-guard-title"
          className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
        >
          <div className="w-full max-w-lg rounded-2xl border border-amber-500/25 bg-zinc-950/95 shadow-2xl p-6 space-y-5">
            <div className="flex items-start justify-between gap-4">
              <div className="flex items-start gap-3">
                <div className="w-9 h-9 rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
                  <AlertTriangle className="w-4 h-4 text-amber-400" />
                </div>
                <div className="space-y-1">
                  <h2
                    id="launch-guard-title"
                    className="text-base font-semibold text-white"
                  >
                    Pre-Flight Check Warnings
                  </h2>
                  <p className="text-xs text-zinc-400 leading-relaxed">
                    Your local installation does not fully match the Squad Pack.
                    Launching now may cause co-op version mismatches or missing
                    assets.
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={dismissLaunchPreflight}
                aria-label="Close launch warning"
                className="p-1.5 rounded-lg text-zinc-500 hover:text-zinc-200 hover:bg-white/[0.06] transition cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="space-y-2.5 max-h-72 overflow-y-auto pr-1">
              {launchPreflight.warnings.map((warning) => (
                <div
                  key={`${warning.kind}:${warning.title}`}
                  className="rounded-xl border border-amber-500/20 bg-amber-500/[0.05] px-4 py-3 space-y-1"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-semibold text-amber-200">
                      {warning.title}
                    </span>
                    <span className="px-2 py-0.5 rounded-md bg-amber-500/15 text-amber-300 font-mono-tech text-[10px]">
                      {WARNING_KIND_LABEL[warning.kind]}
                    </span>
                  </div>
                  <p className="text-xs text-zinc-300 leading-relaxed">
                    {warning.detail}
                  </p>
                </div>
              ))}
            </div>

            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 pt-1 border-t border-white/[0.06]">
              <span className="font-mono-tech text-[11px] text-zinc-500">
                {launchPreflight.launch_url}
              </span>
              <div className="flex items-center justify-end gap-2.5">
                <button
                  type="button"
                  onClick={dismissLaunchPreflight}
                  className="px-4 py-2 rounded-xl border border-white/10 text-xs text-zinc-300 hover:bg-white/[0.05] transition cursor-pointer"
                >
                  Cancel
                </button>
                <button
                  type="button"
                  disabled={launchingGame}
                  onClick={() => void confirmLaunchGame()}
                  className="px-4 py-2 rounded-xl bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-50 inline-flex items-center gap-1.5"
                >
                  <Play className="w-3.5 h-3.5 fill-current" />
                  <span>Launch Anyway</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
