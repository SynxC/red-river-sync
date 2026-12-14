import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  Compass,
  ExternalLink,
  FolderOutput,
  Gauge,
  GitCommitHorizontal,
  Layers,
  PackageCheck,
  RefreshCw,
  Settings as SettingsIcon,
  SlidersHorizontal,
  UploadCloud,
  X,
  XCircle,
} from "lucide-react";

import {
  defaultPublishCommitMessage,
  getGitHubPublishReadiness,
  isDraftStale,
  suggestNextPackVersion,
  summarizeDraftChanges,
} from "../lib/curatorDraft";
import { nexusFilePageUrl } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { ModUpdateResult, ModUpdateStatus, NexusModFile } from "../types";
import { CuratorAddModCard } from "./CuratorAddModCard";
import { ModUpdateProgressBar } from "./ModUpdateProgressBar";
import { RecentDownloadsPicker } from "./RecentDownloadsPicker";
import { Ue4ssCompatibilityAlert } from "./Ue4ssCompatibilityAlert";

const STATUS_META: Record<
  ModUpdateStatus,
  { label: string; pillClass: string }
> = {
  update_available: {
    label: "Update Available",
    pillClass: "bg-amber-500/15 text-amber-300 border-amber-500/25",
  },
  up_to_date: {
    label: "Up to Date",
    pillClass: "bg-emerald-500/15 text-emerald-300 border-emerald-500/25",
  },
  skipped: {
    label: "Skipped",
    pillClass: "bg-white/[0.06] text-zinc-400 border-white/10",
  },
  error: {
    label: "Error",
    pillClass: "bg-rose-500/15 text-rose-300 border-rose-500/25",
  },
};

function getDefaultSelectedFile(
  result: ModUpdateResult,
): NexusModFile | undefined {
  const candidates = result.candidate_files ?? [];
  if (candidates.length === 0) return undefined;
  if (result.latest_file_id != null) {
    const exact = candidates.find((f) => f.file_id === result.latest_file_id);
    if (exact) return exact;
  }
  return candidates[0];
}

export function CuratorView() {
  const manifest = useAppStore((s) => s.manifest);
  const remoteManifest = useAppStore((s) => s.remoteManifest);
  const curatorDraft = useAppStore((s) => s.curatorDraft);
  const staleDraftDismissed = useAppStore((s) => s.staleDraftDismissed);
  const syncReport = useAppStore((s) => s.syncReport);
  const gameInstall = useAppStore((s) => s.gameInstall);
  const vanillaMode = useAppStore((s) => s.vanillaMode);
  const settings = useAppStore((s) => s.settings);
  const nexusValidation = useAppStore((s) => s.nexusValidation);
  const curatorUpdateReport = useAppStore((s) => s.curatorUpdateReport);
  const checkingCuratorUpdates = useAppStore((s) => s.checkingCuratorUpdates);
  const recentDownloads = useAppStore((s) => s.recentDownloads);
  const loadingRecentDownloads = useAppStore((s) => s.loadingRecentDownloads);
  const armedCuratorDrop = useAppStore((s) => s.armedCuratorDrop);
  const applyingCuratorModId = useAppStore((s) => s.applyingCuratorModId);
  const curatorLayoutMismatches = useAppStore((s) => s.curatorLayoutMismatches);
  const modUpdateProgress = useAppStore((s) => s.modUpdateProgress);
  const lastExportReport = useAppStore((s) => s.lastExportReport);
  const exportingSquadPack = useAppStore((s) => s.exportingSquadPack);
  const lastPublishReport = useAppStore((s) => s.lastPublishReport);
  const publishingSquadPack = useAppStore((s) => s.publishingSquadPack);
  const updatingDraftFlagsModId = useAppStore((s) => s.updatingDraftFlagsModId);

  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const checkCuratorUpdates = useAppStore((s) => s.checkCuratorUpdates);
  const refreshRecentDownloads = useAppStore((s) => s.refreshRecentDownloads);
  const setArmedCuratorDrop = useAppStore((s) => s.setArmedCuratorDrop);
  const applyCuratorModUpdate = useAppStore((s) => s.applyCuratorModUpdate);
  const clearCuratorLayoutMismatch = useAppStore(
    (s) => s.clearCuratorLayoutMismatch,
  );
  const clearModUpdateProgress = useAppStore((s) => s.clearModUpdateProgress);
  const runMerger = useAppStore((s) => s.runMerger);
  const discardCuratorDraft = useAppStore((s) => s.discardCuratorDraft);
  const dismissStaleDraftWarning = useAppStore(
    (s) => s.dismissStaleDraftWarning,
  );
  const exportSquadPack = useAppStore((s) => s.exportSquadPack);
  const publishSquadPackToGitHub = useAppStore(
    (s) => s.publishSquadPackToGitHub,
  );
  const updateCuratorDraftModFlags = useAppStore(
    (s) => s.updateCuratorDraftModFlags,
  );
  const openExternal = useAppStore((s) => s.openExternal);

  const [confirmDiscardDraft, setConfirmDiscardDraft] = useState(false);
  const [selectedFileByMod, setSelectedFileByMod] = useState<
    Record<string, number>
  >({});
  const [openPickerModId, setOpenPickerModId] = useState<string | null>(null);
  const [confirmClearAfterExport, setConfirmClearAfterExport] = useState(false);

  // Close the recent-downloads picker when an armed drag-and-drop apply finishes
  // and disarms `armedCuratorDrop`.
  useEffect(() => {
    if (
      openPickerModId &&
      (!armedCuratorDrop ||
        armedCuratorDrop.kind !== "update_row" ||
        armedCuratorDrop.mod_id !== openPickerModId)
    ) {
      setOpenPickerModId(null);
    }
  }, [armedCuratorDrop, openPickerModId]);

  const [exportDir, setExportDir] = useState("");
  const [packVersion, setPackVersion] = useState(manifest?.pack_version ?? "");
  const [testedBuildId, setTestedBuildId] = useState(
    gameInstall?.steam_build_id ?? manifest?.tested_steam_build_id ?? "",
  );
  const [commitMessage, setCommitMessage] = useState(
    defaultPublishCommitMessage(manifest?.pack_version ?? ""),
  );
  const [commitMessageEdited, setCommitMessageEdited] = useState(false);

  useEffect(() => {
    if (curatorDraft) {
      setPackVersion(
        suggestNextPackVersion(
          curatorDraft.base_pack_version,
          curatorDraft.added_mod_ids.length > 0,
        ),
      );
      setTestedBuildId(
        gameInstall?.steam_build_id ?? curatorDraft.manifest.tested_steam_build_id,
      );
    } else if (manifest) {
      setPackVersion(manifest.pack_version);
      setTestedBuildId(
        gameInstall?.steam_build_id ?? manifest.tested_steam_build_id,
      );
    }
  }, [
    curatorDraft?.base_pack_version,
    curatorDraft?.added_mod_ids.length,
    manifest?.pack_version,
    manifest?.tested_steam_build_id,
    gameInstall?.steam_build_id,
  ]);

  useEffect(() => {
    if (!commitMessageEdited) {
      setCommitMessage(defaultPublishCommitMessage(packVersion));
    }
  }, [packVersion, commitMessageEdited]);

  const activeRateLimits =
    curatorUpdateReport?.rate_limits ?? nexusValidation?.rate_limits ?? null;

  const hasNexusKey = Boolean(settings.nexus_api_key?.trim());
  const isExportOrPublishBusy = exportingSquadPack || publishingSquadPack;
  const canExport =
    Boolean(manifest) &&
    exportDir.trim().length > 0 &&
    packVersion.trim().length > 0 &&
    testedBuildId.trim().length > 0 &&
    !isExportOrPublishBusy;

  const hasUe4ssIncompatible = Boolean(
    syncReport?.ue4ss_compatibility?.has_incompatible,
  );
  const publishReadiness = getGitHubPublishReadiness({
    hasManifest: Boolean(manifest),
    squadPackUrl: settings.squad_pack_url,
    githubPat: settings.github_pat,
    packVersion,
    testedSteamBuildId: testedBuildId,
    hasUe4ssIncompatible,
    busy: isExportOrPublishBusy,
  });

  const totalSyncedConfigs =
    manifest?.mods.reduce((acc, m) => acc + m.configs.length, 0) ?? 0;

  const handleExportSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!canExport) return;
    await exportSquadPack({
      export_dir: exportDir.trim(),
      pack_version: packVersion.trim(),
      tested_steam_build_id: testedBuildId.trim(),
    });
  };

  const handlePublishToGitHub = async () => {
    if (!publishReadiness.canPublish) return;
    const trimmedMessage = commitMessage.trim();
    const report = await publishSquadPackToGitHub({
      pack_version: packVersion.trim(),
      tested_steam_build_id: testedBuildId.trim(),
      commit_message:
        trimmedMessage.length > 0
          ? trimmedMessage
          : defaultPublishCommitMessage(packVersion),
    });
    if (report) {
      setCommitMessageEdited(false);
    }
  };

  if (!manifest) {
    return (
      <div className="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-10 text-center space-y-4">
        <div className="w-11 h-11 rounded-xl bg-white/[0.05] border border-white/[0.08] flex items-center justify-center mx-auto">
          <Compass className="w-5 h-5 text-emerald-400" />
        </div>
        <div className="space-y-1.5">
          <h1 className="text-xl font-semibold tracking-tight text-white">
            Curator Mode
          </h1>
          <p className="text-sm text-zinc-400 max-w-md mx-auto leading-relaxed">
            Load a Squad Pack manifest in Settings first to check Nexus Mods for
            updates or export tuned Synced Configs.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setActiveTab("settings")}
          className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer inline-flex items-center gap-2"
        >
          <SettingsIcon className="w-3.5 h-3.5" />
          <span>Open Settings</span>
        </button>
      </div>
    );
  }

  const draftIsStale = isDraftStale(remoteManifest, curatorDraft);
  const draftSummary = curatorDraft
    ? summarizeDraftChanges(curatorDraft.base_manifest, curatorDraft.manifest)
    : null;

  return (
    <div className="space-y-8">
      {/* C1: Curator Draft Banner */}
      {curatorDraft && (
        <div className="rounded-2xl border border-violet-400/30 bg-violet-500/[0.08] px-5 py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2 text-xs font-semibold text-violet-200">
              <span className="w-2 h-2 rounded-full bg-violet-400 shrink-0" />
              <span>
                Draft based on v{curatorDraft.base_pack_version} ·{" "}
                {curatorDraft.updated_mod_ids.length} updated ·{" "}
                {curatorDraft.added_mod_ids.length} added
              </span>
              {curatorDraft.exported_pack_version && (
                <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-400/30 text-emerald-300 text-[10px] font-medium">
                  Exported v{curatorDraft.exported_pack_version} · awaiting push
                </span>
              )}
            </div>
            <p className="text-[11px] text-violet-200/75 leading-relaxed">
              Sync, configs, and IRR Mod Merger are using this draft. Refresh
              Pack will auto-clear it once your exported version is live on
              GitHub.
            </p>
          </div>

          <div className="flex flex-col items-end gap-1.5 shrink-0">
            {confirmDiscardDraft ? (
              <>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setConfirmDiscardDraft(false);
                      void discardCuratorDraft();
                    }}
                    className="px-3 py-1.5 rounded-lg bg-rose-500 hover:bg-rose-400 text-white text-xs font-semibold transition cursor-pointer"
                  >
                    Confirm Clear Draft
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmDiscardDraft(false)}
                    className="px-3 py-1.5 rounded-lg border border-white/15 text-zinc-300 hover:bg-white/[0.06] text-xs font-medium transition cursor-pointer"
                  >
                    Cancel
                  </button>
                </div>
                <span className="text-[10px] text-amber-300 max-w-xs text-right">
                  Clearing before pushing reverts to remote v
                  {remoteManifest?.pack_version ?? curatorDraft.base_pack_version}{" "}
                  and flags your local install as outdated until you push.
                </span>
              </>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmDiscardDraft(true)}
                className="px-3 py-1.5 rounded-lg border border-violet-300/30 bg-violet-500/10 hover:bg-violet-500/20 text-violet-200 text-xs font-medium transition cursor-pointer"
              >
                {curatorDraft.exported_pack_version
                  ? "Clear Draft"
                  : "Discard Draft"}
              </button>
            )}
          </div>
        </div>
      )}

      {/* C1: Stale Draft Warning */}
      {curatorDraft && draftIsStale && !staleDraftDismissed && (
        <div className="rounded-2xl border border-amber-500/35 bg-amber-500/[0.08] px-5 py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <div className="space-y-0.5 text-xs text-amber-200">
              <div className="font-semibold">
                Remote Squad Pack changed since you started this draft
              </div>
              <p className="text-[11px] text-amber-200/80">
                Draft started from v{curatorDraft.base_pack_version}, but remote
                is now v{remoteManifest?.pack_version}. Exporting will overwrite
                remote changes unless you discard and start fresh.
              </p>
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={dismissStaleDraftWarning}
              className="px-3 py-1.5 rounded-lg border border-amber-400/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 text-xs font-medium transition cursor-pointer"
            >
              Keep Draft
            </button>
            <button
              type="button"
              onClick={() => void discardCuratorDraft()}
              className="px-3 py-1.5 rounded-lg bg-amber-400 hover:bg-amber-300 text-zinc-950 text-xs font-semibold transition cursor-pointer"
            >
              Discard Draft
            </button>
          </div>
        </div>
      )}

      {/* C2: Merge Reminder */}
      {syncReport?.merge_required && (
        <div className="rounded-2xl border border-amber-500/30 bg-amber-500/[0.07] px-5 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 text-xs text-amber-200">
            <Layers className="w-4 h-4 text-amber-400 shrink-0" />
            <span>
              <strong>Run IRR Mod Merger before testing in-game.</strong> Active
              Merge Inputs changed since the last merge.
            </span>
          </div>
          <button
            type="button"
            disabled={vanillaMode}
            onClick={() => void runMerger()}
            className="px-3.5 py-1.5 rounded-lg bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 shrink-0"
          >
            Run IRR Mod Merger
          </button>
        </div>
      )}

      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-end justify-between gap-4">
        <div className="space-y-1">
          <div className="flex items-center gap-2 text-xs text-emerald-400 font-medium">
            <Compass className="w-3.5 h-3.5" />
            <span>
              {manifest.pack_name} · v{manifest.pack_version}
            </span>
          </div>
          <h1 className="text-2xl font-semibold tracking-tight text-white">
            Curator Tools
          </h1>
          <p className="text-sm text-zinc-400">
            Check Nexus Mods for newer Mod Entry versions and export updated{" "}
            <span className="font-mono-tech text-zinc-300">manifest.json</span>{" "}
            + Synced Configs to your local Git repo.
          </p>
        </div>

        {/* Live Rate Limit Readout */}
        <div className="rounded-xl border border-white/[0.08] bg-white/[0.03] px-3.5 py-2.5 flex items-center gap-3 shrink-0">
          <Gauge className="w-4 h-4 text-sky-400 shrink-0" />
          <div className="text-xs">
            <div className="text-[10px] uppercase tracking-wider text-zinc-500 font-medium">
              Nexus API Quota
            </div>
            <div className="font-mono-tech text-zinc-200">
              {activeRateLimits ? (
                <>
                  <span>
                    {activeRateLimits.hourly_remaining ?? "—"}
                    {activeRateLimits.hourly_limit != null
                      ? `/${activeRateLimits.hourly_limit}`
                      : ""}{" "}
                    hr
                  </span>
                  <span className="text-zinc-600 mx-1.5">·</span>
                  <span>
                    {activeRateLimits.daily_remaining ?? "—"}
                    {activeRateLimits.daily_limit != null
                      ? `/${activeRateLimits.daily_limit}`
                      : ""}{" "}
                    day
                  </span>
                </>
              ) : (
                <span className="text-zinc-500">Not queried yet</span>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Section 1: Nexus Update Checker */}
      <section className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="space-y-1">
            <h2 className="text-sm font-semibold text-white">
              Nexus Mod Update Checker
            </h2>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Queries{" "}
              <span className="font-mono-tech text-zinc-300">
                /v1/games/…/files.json
              </span>{" "}
              for each Nexus-sourced Mod Entry and halts automatically before
              exhausting rate-limit quota.
            </p>
          </div>

          <button
            type="button"
            disabled={!hasNexusKey || checkingCuratorUpdates}
            onClick={() => void checkCuratorUpdates()}
            className="px-4 py-2.5 rounded-xl bg-white hover:bg-zinc-200 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 inline-flex items-center justify-center gap-2 shrink-0"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${checkingCuratorUpdates ? "animate-spin" : ""}`}
            />
            <span>
              {checkingCuratorUpdates
                ? "Checking Nexus..."
                : "Check Nexus Updates"}
            </span>
          </button>
        </div>

        {!hasNexusKey && (
          <div className="rounded-xl border border-amber-500/25 bg-amber-500/[0.06] px-4 py-3 text-xs text-amber-200 flex items-center justify-between gap-3">
            <span>
              Add your Nexus Personal API Key in Settings to check for mod
              updates.
            </span>
            <button
              type="button"
              onClick={() => setActiveTab("settings")}
              className="px-3 py-1.5 rounded-lg border border-amber-400/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-200 font-medium transition cursor-pointer shrink-0"
            >
              Configure Key
            </button>
          </div>
        )}

        {curatorUpdateReport?.halted_by_rate_limit && (
          <div className="rounded-xl border border-amber-500/30 bg-amber-500/[0.07] px-4 py-3 text-xs text-amber-200 flex items-start gap-2.5">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <span>
              Update check halted early to protect your Nexus API rate-limit
              quota. Wait for the hourly/daily reset before re-checking
              remaining Mod Entries.
            </span>
          </div>
        )}

        {curatorUpdateReport ? (
          <div className="space-y-4">
            {/* Summary counters */}
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span className="px-2.5 py-1 rounded-full bg-amber-500/10 border border-amber-500/20 text-amber-300 font-medium">
                {curatorUpdateReport.updates_available} update
                {curatorUpdateReport.updates_available === 1 ? "" : "s"}
              </span>
              <span className="px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/20 text-emerald-300 font-medium">
                {curatorUpdateReport.up_to_date} up to date
              </span>
              {curatorUpdateReport.skipped > 0 && (
                <span className="px-2.5 py-1 rounded-full bg-white/[0.05] border border-white/10 text-zinc-400 font-medium">
                  {curatorUpdateReport.skipped} skipped
                </span>
              )}
              {curatorUpdateReport.errors > 0 && (
                <span className="px-2.5 py-1 rounded-full bg-rose-500/10 border border-rose-500/20 text-rose-300 font-medium">
                  {curatorUpdateReport.errors} error
                  {curatorUpdateReport.errors === 1 ? "" : "s"}
                </span>
              )}
            </div>

            {/* Per-mod results */}
            <div className="rounded-xl border border-white/[0.07] bg-black/25 divide-y divide-white/[0.06] overflow-hidden">
              {curatorUpdateReport.results.map((result) => {
                const statusMeta = STATUS_META[result.status];
                const candidates = result.candidate_files ?? [];
                const defaultCandidate = getDefaultSelectedFile(result);
                const selectedFileId =
                  selectedFileByMod[result.mod_id] ??
                  defaultCandidate?.file_id ??
                  result.latest_file_id;
                const selectedCandidate =
                  candidates.find((f) => f.file_id === selectedFileId) ??
                  defaultCandidate;
                const manifestMod = manifest.mods.find(
                  (m) => m.id === result.mod_id,
                );
                const baseMod = curatorDraft?.base_manifest.mods.find(
                  (m) => m.id === result.mod_id,
                );
                const isUpdatedInDraft = Boolean(
                  curatorDraft?.updated_mod_ids.includes(result.mod_id),
                );
                const openUrl =
                  manifestMod?.source.type === "nexus" && selectedFileId != null
                    ? nexusFilePageUrl(
                        manifestMod.source.game_domain,
                        manifestMod.source.mod_id,
                        selectedFileId,
                      )
                    : result.nexus_url;
                const targetVersion =
                  selectedCandidate?.version?.trim() ||
                  result.latest_version ||
                  result.pinned_version;
                const isPickerOpen = openPickerModId === result.mod_id;
                const isArmed =
                  armedCuratorDrop?.kind === "update_row" &&
                  armedCuratorDrop.mod_id === result.mod_id;
                const isApplying = applyingCuratorModId === result.mod_id;
                const progress = modUpdateProgress[result.mod_id];
                const mismatch = curatorLayoutMismatches[result.mod_id];
                const canApplyRow =
                  manifestMod?.source.type === "nexus" &&
                  selectedFileId != null &&
                  candidates.length > 0 &&
                  !vanillaMode;

                return (
                  <div key={result.mod_id} className="p-4 space-y-3">
                    <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                      <div className="space-y-1 min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-sm font-medium text-white">
                            {result.mod_name}
                          </span>
                          <span
                            className={`px-2 py-0.5 rounded-full border text-[10px] font-medium ${statusMeta.pillClass}`}
                          >
                            {statusMeta.label}
                          </span>
                          {isUpdatedInDraft && manifestMod && (
                            <span className="px-2 py-0.5 rounded-full border border-violet-400/30 bg-violet-500/15 text-violet-200 text-[10px] font-medium font-mono-tech">
                              In Draft · v
                              {baseMod?.version ?? result.pinned_version} → v
                              {manifestMod.version}
                            </span>
                          )}
                        </div>

                        <div className="flex flex-wrap items-center gap-2 text-xs text-zinc-400 font-mono-tech">
                          <span>Pinned: v{result.pinned_version}</span>
                          {result.pinned_file_id != null && (
                            <span className="text-zinc-500">
                              (#{result.pinned_file_id})
                            </span>
                          )}
                          {result.latest_version && (
                            <>
                              <span className="text-zinc-600">→</span>
                              <span
                                className={
                                  result.status === "update_available"
                                    ? "text-amber-300"
                                    : "text-emerald-300"
                                }
                              >
                                Latest: v{result.latest_version}
                                {result.latest_file_id != null
                                  ? ` (#${result.latest_file_id})`
                                  : ""}
                              </span>
                            </>
                          )}
                        </div>

                        {result.message && (
                          <div className="text-[11px] text-zinc-400 flex items-center gap-1.5">
                            {result.status === "error" && (
                              <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                            )}
                            <span>{result.message}</span>
                          </div>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center gap-2 shrink-0">
                        {openUrl && (
                          <button
                            type="button"
                            onClick={() => void openExternal(openUrl)}
                            className={`px-3 py-2 rounded-xl text-xs font-medium transition cursor-pointer inline-flex items-center justify-center gap-1.5 ${
                              result.status === "update_available" &&
                              !canApplyRow
                                ? "bg-amber-400 hover:bg-amber-300 text-zinc-950 font-semibold"
                                : "border border-white/10 text-zinc-300 hover:bg-white/[0.05]"
                            }`}
                          >
                            <span>Open on Nexus</span>
                            <ExternalLink className="w-3.5 h-3.5" />
                          </button>
                        )}

                        {canApplyRow && (
                          <button
                            type="button"
                            disabled={isApplying}
                            onClick={() => {
                              if (isPickerOpen) {
                                setOpenPickerModId(null);
                                if (isArmed) setArmedCuratorDrop(null);
                              } else {
                                setOpenPickerModId(result.mod_id);
                                setArmedCuratorDrop({
                                  kind: "update_row",
                                  mod_id: result.mod_id,
                                  mod_name: result.mod_name,
                                  target_file_id: selectedFileId,
                                  target_version: targetVersion,
                                });
                                void refreshRecentDownloads();
                              }
                            }}
                            className={`px-3 py-2 rounded-xl text-xs font-semibold transition cursor-pointer disabled:opacity-40 inline-flex items-center justify-center gap-1.5 ${
                              isPickerOpen || isArmed
                                ? "bg-violet-400 hover:bg-violet-300 text-zinc-950"
                                : "bg-amber-400 hover:bg-amber-300 text-zinc-950"
                            }`}
                          >
                            <Archive className="w-3.5 h-3.5" />
                            <span>
                              {isApplying
                                ? "Applying..."
                                : isPickerOpen
                                  ? "Close Picker"
                                  : "Apply Archive"}
                            </span>
                          </button>
                        )}
                      </div>
                    </div>

                    {/* Target file selector (C2) */}
                    {candidates.length > 0 && (
                      <div className="flex flex-col sm:flex-row sm:items-center gap-2 text-xs">
                        <label
                          htmlFor={`target-file-${result.mod_id}`}
                          className="text-[11px] text-zinc-500 shrink-0"
                        >
                          Target file:
                        </label>
                        <select
                          id={`target-file-${result.mod_id}`}
                          value={selectedFileId ?? ""}
                          onChange={(e) => {
                            const nextId = Number(e.target.value);
                            setSelectedFileByMod((prev) => ({
                              ...prev,
                              [result.mod_id]: nextId,
                            }));
                            const nextFile = candidates.find(
                              (f) => f.file_id === nextId,
                            );
                            if (isArmed && nextFile) {
                              setArmedCuratorDrop({
                                kind: "update_row",
                                mod_id: result.mod_id,
                                mod_name: result.mod_name,
                                target_file_id: nextFile.file_id,
                                target_version:
                                  nextFile.version.trim() ||
                                  result.pinned_version,
                              });
                            }
                          }}
                          className="flex-1 min-w-0 px-3 py-1.5 rounded-lg bg-white/[0.04] border border-white/[0.08] font-mono-tech text-[11px] text-zinc-200 focus:outline-none focus:border-white/25"
                        >
                          {candidates.map((file) => (
                            <option
                              key={file.file_id}
                              value={file.file_id}
                              className="bg-zinc-900 text-zinc-100"
                            >
                              {file.name || file.file_name} · v
                              {file.version || "?"} ·{" "}
                              {file.category_name ?? "FILE"} · #{file.file_id}
                            </option>
                          ))}
                        </select>
                      </div>
                    )}

                    {/* Inline U1 progress */}
                    {progress && (
                      <ModUpdateProgressBar
                        progress={progress}
                        onDismiss={
                          progress.stage === "failed"
                            ? () => clearModUpdateProgress(result.mod_id)
                            : undefined
                        }
                      />
                    )}

                    {/* Layout mismatch details */}
                    {mismatch && (
                      <div className="rounded-xl border border-rose-500/30 bg-rose-500/[0.07] p-3 text-xs text-rose-200 space-y-2">
                        <div className="flex items-start justify-between gap-2">
                          <div className="font-semibold">
                            Archive layout mismatch — nothing was modified
                          </div>
                          <button
                            type="button"
                            onClick={() =>
                              clearCuratorLayoutMismatch(result.mod_id)
                            }
                            className="text-rose-300/70 hover:text-rose-100 cursor-pointer"
                            aria-label="Dismiss mismatch"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </div>
                        <div className="space-y-1 text-[11px]">
                          <div>
                            <span className="text-rose-300/80">
                              Missing install_rules paths:{" "}
                            </span>
                            <span className="font-mono-tech text-rose-100">
                              {mismatch.missing_from.join(", ")}
                            </span>
                          </div>
                          <div>
                            <span className="text-rose-300/80">
                              Archive top-level entries:{" "}
                            </span>
                            <span className="font-mono-tech text-zinc-200">
                              {mismatch.archive_top_level.length > 0
                                ? mismatch.archive_top_level.join(", ")
                                : "(empty)"}
                            </span>
                          </div>
                        </div>
                      </div>
                    )}

                    {/* Recent downloads picker + armed drag-drop notice */}
                    {isPickerOpen && selectedFileId != null && (
                      <RecentDownloadsPicker
                        files={recentDownloads}
                        loading={loadingRecentDownloads}
                        disabled={isApplying}
                        prompt="Pick a recent download or drop an archive onto this window"
                        emptyMessage="No recent .zip, .7z, or .rar archives found in your Downloads folder. Download the file on Nexus and click Refresh, or drag-and-drop it onto the window."
                        onRefresh={() => void refreshRecentDownloads()}
                        onSelect={async (dl) => {
                          const ok = await applyCuratorModUpdate(
                            result.mod_id,
                            selectedFileId,
                            targetVersion,
                            dl.path,
                          );
                          if (ok) {
                            setOpenPickerModId(null);
                          }
                        }}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        ) : (
          <div className="rounded-xl border border-dashed border-white/[0.08] bg-black/20 px-4 py-6 text-center text-xs text-zinc-500">
            Click <strong className="text-zinc-300">Check Nexus Updates</strong>{" "}
            to compare all {manifest.mods.length} Mod Entr
            {manifest.mods.length === 1 ? "y" : "ies"} against the latest main
            files on Nexus Mods.
          </div>
        )}
      </section>

      {/* Section 2: Add Mod Entry (C3) */}
      <CuratorAddModCard />

      {/* Section 2.5: Pack-Wide Mod Toggles (R5) */}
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
          {[...manifest.mods]
            .sort((a, b) => a.load_order - b.load_order)
            .map((mod) => {
              const isSaving = updatingDraftFlagsModId === mod.id;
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
                        disabled={updatingDraftFlagsModId !== null}
                        onChange={(e) =>
                          void updateCuratorDraftModFlags(mod.id, {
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
                        disabled={updatingDraftFlagsModId !== null}
                        onClick={() =>
                          void updateCuratorDraftModFlags(mod.id, {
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

      {/* Section 3: Publish & Export Squad Pack */}
      <form
        onSubmit={(e) => void handleExportSubmit(e)}
        className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-6 space-y-5"
      >
        <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <FolderOutput className="w-4 h-4 text-emerald-400" />
              <h2 className="text-sm font-semibold text-white">
                Publish &amp; Export Squad Pack
              </h2>
            </div>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Snapshots {totalSyncedConfigs} local tuned Synced Config
              {totalSyncedConfigs === 1 ? "" : "s"} from your game folder,
              recomputes SHA-256 hashes, fingerprints installed mods, validates{" "}
              <span className="font-mono-tech text-zinc-300">
                manifest.json
              </span>
              , and either publishes one atomic commit directly to GitHub or
              exports to a local Git folder.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2.5 shrink-0">
            <button
              type="button"
              onClick={() => void handlePublishToGitHub()}
              disabled={!publishReadiness.canPublish}
              title={publishReadiness.reason ?? "Publish one atomic commit directly to GitHub"}
              className="px-4 py-2.5 rounded-xl bg-emerald-400 hover:bg-emerald-300 text-zinc-950 font-semibold text-xs transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center justify-center gap-2 shrink-0"
            >
              <UploadCloud className="w-3.5 h-3.5" />
              <span>
                {publishingSquadPack ? "Publishing..." : "Publish to GitHub"}
              </span>
            </button>

            <button
              type="submit"
              disabled={!canExport}
              title={
                exportDir.trim().length === 0
                  ? "Enter a Target Local Git Repository Folder below to export locally"
                  : undefined
              }
              className="px-4 py-2.5 rounded-xl border border-white/15 bg-white/[0.04] hover:bg-white/[0.08] text-zinc-100 font-semibold text-xs transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed inline-flex items-center justify-center gap-2 shrink-0"
            >
              <PackageCheck className="w-3.5 h-3.5" />
              <span>
                {exportingSquadPack
                  ? "Exporting..."
                  : "Export to Local Folder"}
              </span>
            </button>
          </div>
        </div>

        <Ue4ssCompatibilityAlert
          report={
            lastPublishReport?.ue4ss_compatibility ??
            lastExportReport?.ue4ss_compatibility ??
            syncReport?.ue4ss_compatibility
          }
          mode="curator"
        />

        {/* C4: Pre-export Draft Summary */}
        {curatorDraft && draftSummary && (
          <div className="rounded-xl border border-violet-400/25 bg-violet-500/[0.06] p-4 text-xs space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="font-semibold text-violet-200">
                Draft Changes Summary (from v{curatorDraft.base_pack_version})
              </div>
              <div className="flex flex-wrap items-center gap-2 font-mono-tech text-[11px]">
                <span className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/25 text-amber-200">
                  {draftSummary.updated.length} updated
                </span>
                <span className="px-2 py-0.5 rounded-full bg-violet-500/15 border border-violet-400/30 text-violet-200">
                  {draftSummary.added.length} added
                </span>
                {draftSummary.toggled.length > 0 && (
                  <span className="px-2 py-0.5 rounded-full bg-sky-500/15 border border-sky-400/30 text-sky-200">
                    {draftSummary.toggled.length} flag change
                    {draftSummary.toggled.length === 1 ? "" : "s"}
                  </span>
                )}
                <span className="px-2 py-0.5 rounded-full bg-white/[0.06] border border-white/10 text-zinc-300">
                  {draftSummary.syncedConfigCount} synced config
                  {draftSummary.syncedConfigCount === 1 ? "" : "s"}
                </span>
              </div>
            </div>

            {draftSummary.updated.length > 0 && (
              <div className="space-y-1">
                <div className="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">
                  Updated Mod Entries
                </div>
                <div className="rounded-lg bg-black/25 border border-white/[0.06] divide-y divide-white/[0.05]">
                  {draftSummary.updated.map((u) => (
                    <div
                      key={u.mod_id}
                      className="px-3 py-1.5 flex flex-wrap items-center justify-between gap-2"
                    >
                      <span className="text-zinc-200 font-medium">
                        {u.name}
                      </span>
                      <span className="font-mono-tech text-[11px] text-amber-300">
                        v{u.old_version}
                        {u.old_file_id != null ? ` (#${u.old_file_id})` : ""} →
                        v{u.new_version}
                        {u.new_file_id != null ? ` (#${u.new_file_id})` : ""}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {draftSummary.added.length > 0 && (
              <div className="space-y-1">
                <div className="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">
                  Added Mod Entries
                </div>
                <div className="rounded-lg bg-black/25 border border-white/[0.06] divide-y divide-white/[0.05]">
                  {draftSummary.added.map((a) => (
                    <div
                      key={a.mod_id}
                      className="px-3 py-1.5 flex flex-wrap items-center justify-between gap-2"
                    >
                      <span className="text-zinc-200 font-medium">
                        {a.name}
                      </span>
                      <span className="font-mono-tech text-[11px] text-violet-200">
                        v{a.version}
                        {a.file_id != null ? ` (#${a.file_id})` : ""}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {draftSummary.toggled.length > 0 && (
              <div className="space-y-1">
                <div className="text-[11px] uppercase tracking-wider text-zinc-500 font-medium">
                  Pack Flag Changes
                </div>
                <div className="rounded-lg bg-black/25 border border-white/[0.06] divide-y divide-white/[0.05]">
                  {draftSummary.toggled.map((t) => {
                    const parts: string[] = [];
                    if (t.enabled_changed) {
                      parts.push(
                        `${t.enabled_changed.from ? "Enabled" : "Disabled"} → ${t.enabled_changed.to ? "Enabled" : "Disabled"}`,
                      );
                    }
                    if (t.optional_changed) {
                      parts.push(
                        `${t.optional_changed.from ? "Optional" : "Required"} → ${t.optional_changed.to ? "Optional" : "Required"}`,
                      );
                    }
                    return (
                      <div
                        key={t.mod_id}
                        className="px-3 py-1.5 flex flex-wrap items-center justify-between gap-2"
                      >
                        <span className="text-zinc-200 font-medium">
                          {t.name}
                        </span>
                        <span className="font-mono-tech text-[11px] text-sky-300">
                          {parts.join(" · ")}
                        </span>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {draftIsStale && (
              <div className="rounded-lg border border-amber-500/30 bg-amber-500/[0.08] px-3 py-2 text-[11px] text-amber-200 flex items-start gap-2">
                <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0 mt-0.5" />
                <span>
                  Remote Squad Pack changed (v{curatorDraft.base_pack_version} →
                  v{remoteManifest?.pack_version}) since you started this draft.
                  Review git diff carefully before pushing.
                </span>
              </div>
            )}
          </div>
        )}

        <div className="space-y-3">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <label
                htmlFor="curator-pack-version"
                className="block text-xs text-zinc-400"
              >
                Pack Version
              </label>
              <input
                id="curator-pack-version"
                type="text"
                value={packVersion}
                onChange={(e) => setPackVersion(e.target.value)}
                placeholder="e.g. 1.2.0"
                className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="curator-steam-build"
                className="block text-xs text-zinc-400"
              >
                Tested Steam Build ID
                {gameInstall?.steam_build_id && (
                  <span className="text-zinc-500">
                    {" "}
                    (detected: {gameInstall.steam_build_id})
                  </span>
                )}
              </label>
              <input
                id="curator-steam-build"
                type="text"
                value={testedBuildId}
                onChange={(e) => setTestedBuildId(e.target.value)}
                placeholder="e.g. 15432100"
                className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
              />
            </div>
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="curator-commit-message"
              className="block text-xs text-zinc-400"
            >
              GitHub Commit Message{" "}
              <span className="text-zinc-500">(for Publish to GitHub)</span>
            </label>
            <input
              id="curator-commit-message"
              type="text"
              value={commitMessage}
              onChange={(e) => {
                setCommitMessage(e.target.value);
                setCommitMessageEdited(e.target.value.trim().length > 0);
              }}
              placeholder={defaultPublishCommitMessage(packVersion)}
              className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
            />
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-500">
              <span>
                Requires a GitHub fine-grained PAT with{" "}
                <span className="font-mono-tech text-zinc-300">
                  Contents: Read &amp; Write
                </span>{" "}
                permission in Settings.
              </span>
              {!publishReadiness.canPublish &&
                publishReadiness.reason &&
                (publishReadiness.needsSettings ? (
                  <button
                    type="button"
                    onClick={() => setActiveTab("settings")}
                    className="text-amber-300 hover:text-amber-200 underline underline-offset-2 cursor-pointer"
                  >
                    {publishReadiness.reason}
                  </button>
                ) : (
                  <span className="text-amber-300">
                    {publishReadiness.reason}
                  </span>
                ))}
            </div>
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="curator-export-dir"
              className="block text-xs text-zinc-400"
            >
              Target Local Git Repository Folder{" "}
              <span className="text-zinc-500">(for Export to Local Folder)</span>
            </label>
            <input
              id="curator-export-dir"
              type="text"
              value={exportDir}
              onChange={(e) => setExportDir(e.target.value)}
              placeholder="e.g. /Users/you/Projects/irr-squad-pack or C:\Repos\irr-squad-pack"
              className="w-full px-3.5 py-2.5 rounded-xl bg-white/[0.04] border border-white/[0.08] font-mono-tech text-xs text-zinc-100 placeholder:text-zinc-600 focus:outline-none focus:border-white/25"
            />
          </div>
        </div>

        {lastPublishReport && (
          <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/[0.08] p-4 text-xs space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-emerald-300 font-medium">
                <CheckCircle2 className="w-4 h-4 shrink-0" />
                <span>
                  Published Squad Pack v{lastPublishReport.pack_version} to{" "}
                  <span className="font-mono-tech text-white">
                    {lastPublishReport.owner}/{lastPublishReport.repo}@
                    {lastPublishReport.branch}
                  </span>
                </span>
              </div>

              <button
                type="button"
                onClick={() => void openExternal(lastPublishReport.commit_url)}
                className="px-2.5 py-1 rounded-lg border border-emerald-400/30 bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-200 font-mono-tech text-[11px] inline-flex items-center gap-1.5 transition cursor-pointer shrink-0"
              >
                <GitCommitHorizontal className="w-3.5 h-3.5" />
                <span>{lastPublishReport.commit_sha.slice(0, 7)}</span>
                <ExternalLink className="w-3 h-3" />
              </button>
            </div>

            <div className="space-y-1 text-zinc-300">
              <div>
                <span className="text-zinc-500">GitHub Commit: </span>
                <button
                  type="button"
                  onClick={() => void openExternal(lastPublishReport.commit_url)}
                  className="font-mono-tech text-emerald-300 hover:text-emerald-200 underline underline-offset-2 break-all text-left cursor-pointer"
                >
                  {lastPublishReport.commit_url}
                </button>
              </div>
              <div>
                <span className="text-zinc-500">Tested Steam Build ID: </span>
                <span className="font-mono-tech text-white">
                  {lastPublishReport.tested_steam_build_id}
                </span>
              </div>
              <div>
                <span className="text-zinc-500">Synced Configs published: </span>
                <span className="font-mono-tech text-white">
                  {lastPublishReport.exported_configs.length}
                </span>
              </div>
              {lastPublishReport.fingerprinted_mods > 0 && (
                <div>
                  <span className="text-zinc-500">
                    Mods fingerprinted (expected_files):{" "}
                  </span>
                  <span className="font-mono-tech text-white">
                    {lastPublishReport.fingerprinted_mods}
                  </span>
                </div>
              )}
            </div>

            {lastPublishReport.exported_configs.length > 0 && (
              <div className="rounded-lg bg-black/30 border border-white/[0.06] px-3 py-2 font-mono-tech text-[11px] text-zinc-300 space-y-1 max-h-32 overflow-y-auto">
                {lastPublishReport.exported_configs.map((cfg) => (
                  <div
                    key={`${cfg.mod_id}:${cfg.repo_path}`}
                    className="flex items-center justify-between gap-2"
                  >
                    <span className="truncate">{cfg.repo_path}</span>
                    <span className="text-zinc-500 shrink-0">
                      {cfg.sha256.slice(0, 12)}…
                    </span>
                  </div>
                ))}
              </div>
            )}

            {lastPublishReport.missing_local_configs.length > 0 && (
              <div className="text-[11px] text-amber-300">
                Skipped {lastPublishReport.missing_local_configs.length} missing
                config(s) from disabled mods.
              </div>
            )}

            <p className="text-[11px] text-zinc-400">
              Your Curator Draft has been cleared and the remote Squad Pack has
              been refreshed.
            </p>
          </div>
        )}

        {lastExportReport && (
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/[0.06] p-4 text-xs space-y-2.5">
            <div className="flex items-center gap-2 text-emerald-300 font-medium">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>
                Exported Squad Pack v{lastExportReport.pack_version} (Steam
                Build {lastExportReport.tested_steam_build_id})
              </span>
            </div>

            <div className="space-y-1 text-zinc-300">
              <div>
                <span className="text-zinc-500">Manifest written: </span>
                <span className="font-mono-tech break-all">
                  {lastExportReport.manifest_path}
                </span>
              </div>
              <div>
                <span className="text-zinc-500">Synced Configs exported: </span>
                <span className="font-mono-tech text-white">
                  {lastExportReport.exported_configs.length}
                </span>
              </div>
              {(lastExportReport.fingerprinted_mods ?? 0) > 0 && (
                <div>
                  <span className="text-zinc-500">
                    Mods fingerprinted (expected_files):{" "}
                  </span>
                  <span className="font-mono-tech text-white">
                    {lastExportReport.fingerprinted_mods}
                  </span>
                </div>
              )}
            </div>

            {lastExportReport.exported_configs.length > 0 && (
              <div className="rounded-lg bg-black/30 border border-white/[0.06] px-3 py-2 font-mono-tech text-[11px] text-zinc-300 space-y-1 max-h-32 overflow-y-auto">
                {lastExportReport.exported_configs.map((cfg) => (
                  <div
                    key={`${cfg.mod_id}:${cfg.repo_path}`}
                    className="flex items-center justify-between gap-2"
                  >
                    <span className="truncate">{cfg.repo_path}</span>
                    <span className="text-zinc-500 shrink-0">
                      {cfg.sha256.slice(0, 12)}…
                    </span>
                  </div>
                ))}
              </div>
            )}

            {lastExportReport.missing_local_configs.length > 0 && (
              <div className="text-[11px] text-amber-300">
                Skipped {lastExportReport.missing_local_configs.length} missing
                config(s) from disabled mods.
              </div>
            )}

            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2 pt-1">
              <p className="text-[11px] text-zinc-400">
                Review with{" "}
                <span className="font-mono-tech text-zinc-300">git diff</span>{" "}
                and commit/push manually when ready.
                {curatorDraft && (
                  <>
                    {" "}
                    Your Curator Draft is kept active until{" "}
                    <strong className="text-zinc-200">Refresh Pack</strong> sees
                    v{lastExportReport.pack_version} on remote (clearing early
                    would flag your local install as outdated against the old
                    remote manifest).
                  </>
                )}
              </p>
              {curatorDraft && (
                <div className="flex items-center gap-2 shrink-0">
                  {confirmClearAfterExport ? (
                    <>
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmClearAfterExport(false);
                          void discardCuratorDraft();
                        }}
                        className="px-2.5 py-1 rounded-lg bg-rose-500 hover:bg-rose-400 text-white text-[11px] font-semibold transition cursor-pointer"
                      >
                        Confirm Clear
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmClearAfterExport(false)}
                        className="px-2.5 py-1 rounded-lg border border-white/15 text-zinc-300 hover:bg-white/[0.06] text-[11px] transition cursor-pointer"
                      >
                        Cancel
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setConfirmClearAfterExport(true)}
                      className="px-2.5 py-1 rounded-lg border border-white/15 text-zinc-300 hover:bg-white/[0.06] text-[11px] font-medium transition cursor-pointer"
                    >
                      Clear Draft
                    </button>
                  )}
                </div>
              )}
            </div>
          </div>
        )}
      </form>
    </div>
  );
}
