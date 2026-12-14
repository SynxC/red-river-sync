import { create } from "zustand";

import {
  createCuratorDraft,
  isDraftPublishedOnRemote,
  resolveActiveManifest,
  updateDraftModFlags,
} from "../lib/curatorDraft";
import { getModDownloadUrl } from "../lib/modHelpers";
import { isTauriRuntime, tauriApi } from "../lib/tauri";
import {
  applyLocalArchiveIntake,
  buildUpdateQueue,
  cancelUpdateQueueState,
  completeQueueItem,
  failQueueItem,
  markQueueItemIngesting,
  skipActiveQueueItem,
  type UpdateQueueState,
  type UpdateQueueTransition,
} from "../lib/updateQueue";
import {
  SETTINGS_SCHEMA_VERSION,
  type AppSettings,
  type AppUpdateCheckResult,
  type ApplyModUpdateOutcome,
  type ArmedCuratorDropTarget,
  type CuratorDraft,
  type CuratorUpdateReport,
  type DeployedMod,
  type DetectedExistingMod,
  type DirectoryStatus,
  type DotnetRuntimeStatus,
  type DownloadsWatcherEvent,
  type ExportSquadPackReport,
  type ExportSquadPackRequest,
  type GameInstall,
  type InstallRuleMismatch,
  type KnownDirectoryTarget,
  type LaunchPreflightReport,
  type ModEntry,
  type ModUpdateProgress,
  type ModsTxtSnapshot,
  type NexusUserValidation,
  type NxmLink,
  type NxmProtocolStatus,
  type PlatformInfo,
  type PublishSquadPackReport,
  type PublishSquadPackRequest,
  type RecentDownloadFile,
  type SquadPackManifest,
  type SyncReport,
} from "../types";

export type NavTab = "sync" | "mods" | "curator" | "settings";

export interface ToastMessage {
  id: number;
  kind: "info" | "success" | "warning" | "error";
  text: string;
}

const DEFAULT_SETTINGS: AppSettings = {
  schema_version: SETTINGS_SCHEMA_VERSION,
  game_path_override: null,
  nexus_api_key: null,
  squad_pack_url: null,
  github_pat: null,
  irr_mod_merger_path: null,
  downloads_dir_override: null,
  curator_mode: false,
  nxm_registration: {
    enabled: false,
  },
};

let nextToastId = 1;
const MIN_SPIN_MS = 350;

function ensureMinDuration(startMs: number, minMs = MIN_SPIN_MS): Promise<void> {
  const remaining = minMs - (Date.now() - startMs);
  return remaining > 0
    ? new Promise((resolve) => window.setTimeout(resolve, remaining))
    : Promise.resolve();
}

function errorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return String(err);
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

function hasNewUnmanagedFiles(prev: string[], next: string[]): boolean {
  if (next.length === 0) return false;
  const prevSet = new Set(prev.map((p) => p.toLowerCase()));
  return next.some((p) => !prevSet.has(p.toLowerCase()));
}

async function fetchPostSyncState(
  manifest: SquadPackManifest,
  vanillaMode: boolean,
  prevUnmanaged: string[],
  prevDismissed: boolean,
  fallbackModsTxt: ModsTxtSnapshot | null,
) {
  const [existingScan, modsTxt] = await Promise.all([
    vanillaMode
      ? Promise.resolve(null)
      : tauriApi.scanExistingMods(manifest).catch(() => null),
    tauriApi.readModsTxt().catch(() => fallbackModsTxt),
  ]);
  const unmanagedFiles = existingScan
    ? existingScan.remaining_unmanaged_files
    : await tauriApi.scanUnmanagedFiles().catch(() => prevUnmanaged);
  return {
    detectedExistingMods: existingScan?.detected_mods ?? [],
    unmanagedFiles,
    quarantineDismissed: hasNewUnmanagedFiles(prevUnmanaged, unmanagedFiles)
      ? false
      : prevDismissed,
    modsTxt,
  };
}

interface AppState {
  activeTab: NavTab;
  initializing: boolean;
  busyAction: string | null;
  lastError: string | null;

  platform: PlatformInfo | null;
  settings: AppSettings;
  gameInstall: GameInstall | null;
  vanillaMode: boolean;

  remoteManifest: SquadPackManifest | null;
  curatorDraft: CuratorDraft | null;
  staleDraftDismissed: boolean;
  manifest: SquadPackManifest | null;
  syncReport: SyncReport | null;
  installedMods: Record<string, DeployedMod>;
  locallyDisabledMods: string[];
  togglingModId: string | null;
  cleaningDisabledMods: boolean;
  updatingDraftFlagsModId: string | null;
  expectedMergeFingerprint: string | null;
  modsTxt: ModsTxtSnapshot | null;
  modUpdateProgress: Record<string, ModUpdateProgress>;
  updateQueue: UpdateQueueState | null;
  defaultDownloadsDir: string | null;

  unmanagedFiles: string[];
  detectedExistingMods: DetectedExistingMod[];
  scanningExistingMods: boolean;
  adoptingModIds: string[];
  quarantineDismissed: boolean;
  quarantining: boolean;
  restoringQuarantine: boolean;
  directoryStatus: DirectoryStatus | null;

  dotnetStatus: DotnetRuntimeStatus | null;
  checkingDotnet: boolean;
  refreshingModsTxt: boolean;
  redetectingGame: boolean;
  fetchingSquadPack: boolean;
  nxmStatus: NxmProtocolStatus | null;
  nexusValidation: NexusUserValidation | null;
  verifyingNexusKey: boolean;

  curatorUpdateReport: CuratorUpdateReport | null;
  checkingCuratorUpdates: boolean;
  recentDownloads: RecentDownloadFile[];
  loadingRecentDownloads: boolean;
  armedCuratorDrop: ArmedCuratorDropTarget | null;
  droppedAddModArchivePath: string | null;
  applyingCuratorModId: string | null;
  curatorLayoutMismatches: Record<string, InstallRuleMismatch>;
  lastExportReport: ExportSquadPackReport | null;
  exportingSquadPack: boolean;
  lastPublishReport: PublishSquadPackReport | null;
  publishingSquadPack: boolean;

  launchPreflight: LaunchPreflightReport | null;
  launchingGame: boolean;

  appVersion: string | null;
  updateCheckResult: AppUpdateCheckResult | null;
  checkingAppUpdate: boolean;
  installingAppUpdate: boolean;
  clearingArchiveCache: boolean;
  resettingModTracking: boolean;

  toasts: ToastMessage[];

  setActiveTab: (tab: NavTab) => void;
  pushToast: (kind: ToastMessage["kind"], text: string) => void;
  dismissToast: (id: number) => void;
  clearError: () => void;
  dismissQuarantinePrompt: () => void;

  initialize: () => Promise<void>;
  refreshSquadPack: () => Promise<void>;
  seedDevSandbox: () => Promise<void>;
  recomputeDiff: () => Promise<void>;
  syncConfigs: () => Promise<void>;
  syncUe4ss: () => Promise<void>;
  runMerger: () => Promise<void>;
  toggleVanillaMode: () => Promise<void>;
  setLocalModEnabled: (modId: string, enabled: boolean) => Promise<void>;
  cleanupDisabledMods: () => Promise<void>;
  confirmQuarantine: () => Promise<void>;
  restoreQuarantinedFiles: () => Promise<void>;
  scanExistingMods: () => Promise<void>;
  adoptExistingMods: (modIds: string[]) => Promise<void>;
  refreshDirectoryStatus: () => Promise<void>;
  openDirectory: (target: KnownDirectoryTarget) => Promise<void>;
  ingestArchives: (paths: string[]) => Promise<void>;
  handleNxmLink: (link: NxmLink) => Promise<void>;
  handleModUpdateProgress: (progress: ModUpdateProgress) => void;
  clearModUpdateProgress: (modId: string) => void;
  startUpdateQueue: (onlyModId?: string) => Promise<void>;
  skipUpdateQueueItem: () => Promise<void>;
  reopenActiveQueuePage: () => Promise<void>;
  cancelUpdateQueue: () => Promise<void>;
  handleDownloadsWatcherEvent: (event: DownloadsWatcherEvent) => Promise<void>;

  saveSettings: (next: AppSettings) => Promise<boolean>;
  redetectGameInstall: (
    overridePath?: string | null,
    forceAuto?: boolean,
  ) => Promise<void>;
  verifyNexusKey: (apiKey: string) => Promise<void>;
  toggleNxmHandler: (enable: boolean) => Promise<void>;
  simulateNxmLink: (rawUrl: string) => Promise<void>;
  refreshModsTxt: (notify?: boolean) => Promise<void>;
  refreshDotnetStatus: () => Promise<void>;
  openExternal: (url: string) => Promise<void>;

  checkCuratorUpdates: () => Promise<void>;
  refreshRecentDownloads: (limit?: number) => Promise<void>;
  setArmedCuratorDrop: (target: ArmedCuratorDropTarget | null) => void;
  setDroppedAddModArchivePath: (path: string | null) => void;
  applyCuratorModUpdate: (
    modId: string,
    targetFileId: number,
    targetVersion: string,
    archivePath: string,
  ) => Promise<boolean>;
  addModToCuratorDraft: (
    entry: ModEntry,
    archivePath: string,
  ) => Promise<ApplyModUpdateOutcome | null>;
  removeAddedModFromCuratorDraft: (modId: string) => Promise<boolean>;
  updateCuratorDraftModFlags: (
    modId: string,
    patch: { enabled?: boolean; optional?: boolean },
  ) => Promise<void>;
  clearCuratorLayoutMismatch: (modId: string) => void;
  discardCuratorDraft: () => Promise<void>;
  dismissStaleDraftWarning: () => void;
  ensureCuratorDraft: () => CuratorDraft | null;
  exportSquadPack: (
    request: ExportSquadPackRequest,
  ) => Promise<ExportSquadPackReport | null>;
  publishSquadPackToGitHub: (
    request: PublishSquadPackRequest,
  ) => Promise<PublishSquadPackReport | null>;

  requestLaunchGame: () => Promise<void>;
  confirmLaunchGame: () => Promise<void>;
  dismissLaunchPreflight: () => void;

  checkAppUpdate: () => Promise<void>;
  downloadAndInstallUpdate: () => Promise<void>;
  clearArchiveCache: () => Promise<void>;
  resetModTracking: () => Promise<void>;
}

export const useAppStore = create<AppState>((set, get) => {
  const openModDownloadPage = async (
    modId: string,
    manifest: SquadPackManifest | null,
  ) => {
    if (!manifest) return;
    const mod = manifest.mods.find((m) => m.id === modId);
    if (mod) {
      await get().openExternal(getModDownloadUrl(mod));
    }
  };

  const runQueueTransitionEffects = async (
    transition: UpdateQueueTransition,
    manifest: SquadPackManifest | null,
    untrackModId?: string,
  ) => {
    if (transition.finished) {
      if (isTauriRuntime()) {
        await tauriApi.stopDownloadsWatcher().catch(() => {});
      }
      return;
    }
    if (untrackModId && isTauriRuntime()) {
      await tauriApi.untrackDownloadsWatcherMod(untrackModId).catch(() => {});
    }
    const latestQueue = get().updateQueue;
    if (!latestQueue || !transition.nextModToOpen) return;
    const activeEntry =
      latestQueue.active_index !== null
        ? latestQueue.items[latestQueue.active_index]
        : null;
    if (
      activeEntry?.mod_id === transition.nextModToOpen &&
      activeEntry.status === "awaiting_download"
    ) {
      await openModDownloadPage(transition.nextModToOpen, manifest);
    }
  };

  const applyQueueTransition = async (
    transition: UpdateQueueTransition,
    manifest: SquadPackManifest | null,
    untrackModId?: string,
  ) => {
    set({ updateQueue: transition.queue });
    await runQueueTransitionEffects(transition, manifest, untrackModId);
  };

  return {
  activeTab: "sync",
  initializing: true,
  busyAction: null,
  lastError: null,

  platform: null,
  settings: DEFAULT_SETTINGS,
  gameInstall: null,
  vanillaMode: false,

  remoteManifest: null,
  curatorDraft: null,
  staleDraftDismissed: false,
  manifest: null,
  syncReport: null,
  installedMods: {},
  locallyDisabledMods: [],
  togglingModId: null,
  cleaningDisabledMods: false,
  updatingDraftFlagsModId: null,
  expectedMergeFingerprint: null,
  modsTxt: null,
  modUpdateProgress: {},
  updateQueue: null,
  defaultDownloadsDir: null,

  unmanagedFiles: [],
  detectedExistingMods: [],
  scanningExistingMods: false,
  adoptingModIds: [],
  quarantineDismissed: false,
  quarantining: false,
  restoringQuarantine: false,
  directoryStatus: null,

  dotnetStatus: null,
  checkingDotnet: false,
  refreshingModsTxt: false,
  redetectingGame: false,
  fetchingSquadPack: false,
  nxmStatus: null,
  nexusValidation: null,
  verifyingNexusKey: false,

  curatorUpdateReport: null,
  checkingCuratorUpdates: false,
  recentDownloads: [],
  loadingRecentDownloads: false,
  armedCuratorDrop: null,
  droppedAddModArchivePath: null,
  applyingCuratorModId: null,
  curatorLayoutMismatches: {},
  lastExportReport: null,
  exportingSquadPack: false,
  lastPublishReport: null,
  publishingSquadPack: false,

  launchPreflight: null,
  launchingGame: false,

  appVersion: null,
  updateCheckResult: null,
  checkingAppUpdate: false,
  installingAppUpdate: false,
  clearingArchiveCache: false,
  resettingModTracking: false,

  toasts: [],

  setActiveTab: (tab) =>
    set((state) => ({
      activeTab: tab,
      armedCuratorDrop: tab === "curator" ? state.armedCuratorDrop : null,
    })),

  pushToast: (kind, text) => {
    const id = nextToastId++;
    set((state) => ({
      toasts: [...state.toasts.slice(-3), { id, kind, text }],
    }));
    window.setTimeout(() => {
      set((state) => ({
        toasts: state.toasts.filter((t) => t.id !== id),
      }));
    }, 4500);
  },

  dismissToast: (id) =>
    set((state) => ({
      toasts: state.toasts.filter((t) => t.id !== id),
    })),

  clearError: () => set({ lastError: null }),

  dismissQuarantinePrompt: () => set({ quarantineDismissed: true }),

  initialize: async () => {
    if (!isTauriRuntime()) {
      set({
        initializing: false,
        appVersion: "0.1.0",
        platform: { os: "web", is_mock_sandbox: true },
        dotnetStatus: {
          installed: true,
          detected_versions: ["8.0.10"],
          source: "mock",
        },
        nxmStatus: { state: "unregistered" },
      });
      return;
    }

    set({ initializing: true, lastError: null });
    try {
      const [
        platform,
        settings,
        dotnetStatus,
        nxmStatus,
        vanillaMode,
        appVersion,
        defaultDownloadsDir,
        curatorDraft,
      ] = await Promise.all([
        tauriApi.getPlatformInfo(),
        tauriApi.loadSettings(),
        tauriApi.checkDotnetRuntime().catch(() => null),
        tauriApi.getNxmHandlerStatus().catch(() => null),
        tauriApi.getVanillaMode().catch(() => false),
        tauriApi.getAppVersion().catch(() => null),
        tauriApi.getDefaultDownloadsDir().catch(() => null),
        tauriApi.loadCuratorDraft().catch(() => null),
      ]);

      set({
        platform,
        settings,
        dotnetStatus,
        nxmStatus,
        vanillaMode,
        appVersion,
        defaultDownloadsDir,
        curatorDraft,
        manifest: resolveActiveManifest(
          settings.curator_mode,
          get().remoteManifest,
          curatorDraft,
        ),
      });

      try {
        const install = await tauriApi.detectGameInstall();
        set({ gameInstall: install });

        const [unmanaged, modsTxt, directoryStatus] = await Promise.all([
          tauriApi.scanUnmanagedFiles().catch(() => []),
          tauriApi.readModsTxt().catch(() => null),
          tauriApi.getDirectoryStatus().catch(() => null),
        ]);
        set({ unmanagedFiles: unmanaged, modsTxt, directoryStatus });
      } catch (err) {
        const directoryStatus = await tauriApi
          .getDirectoryStatus()
          .catch(() => null);
        set({
          gameInstall: null,
          directoryStatus,
          lastError: `Game directory not detected: ${errorMessage(err)}`,
        });
      }

      if (settings.squad_pack_url) {
        await get().refreshSquadPack();
      } else if (platform.is_mock_sandbox) {
        await get().seedDevSandbox();
      }

      const pendingLinks = await tauriApi
        .takePendingNxmLinks()
        .catch(() => [] as NxmLink[]);
      for (const link of pendingLinks) {
        await get().handleNxmLink(link);
      }
    } catch (err) {
      set({ lastError: errorMessage(err) });
    } finally {
      set({ initializing: false });
    }
  },

  refreshSquadPack: async () => {
    if (!isTauriRuntime()) return;
    const startedAt = Date.now();
    set({
      busyAction: "Fetching Squad Pack manifest...",
      fetchingSquadPack: true,
      lastError: null,
    });
    try {
      const snapshot = await tauriApi.fetchSquadPack();
      const remoteManifest = snapshot.manifest;
      let curatorDraft = get().curatorDraft;
      let publishedClearedVersion: string | null = null;

      if (isDraftPublishedOnRemote(remoteManifest, curatorDraft)) {
        publishedClearedVersion = remoteManifest.pack_version;
        await tauriApi.discardCuratorDraft().catch(() => {});
        curatorDraft = null;
      }

      const activeManifest = resolveActiveManifest(
        get().settings.curator_mode,
        remoteManifest,
        curatorDraft,
      );
      const usingDraft =
        Boolean(get().settings.curator_mode && curatorDraft) &&
        activeManifest !== remoteManifest;

      const postSync = await fetchPostSyncState(
        activeManifest ?? remoteManifest,
        snapshot.report.vanilla_mode,
        get().unmanagedFiles,
        get().quarantineDismissed,
        get().modsTxt,
      );
      await ensureMinDuration(startedAt);
      set({
        remoteManifest,
        curatorDraft,
        staleDraftDismissed: false,
        manifest: activeManifest,
        syncReport: snapshot.report,
        installedMods: snapshot.installed_mods,
        locallyDisabledMods: snapshot.locally_disabled_mods ?? [],
        expectedMergeFingerprint: snapshot.expected_merge_fingerprint,
        vanillaMode: snapshot.report.vanilla_mode,
        ...postSync,
      });

      if (usingDraft) {
        await get().recomputeDiff();
      }

      if (publishedClearedVersion) {
        get().pushToast(
          "success",
          `Squad Pack v${publishedClearedVersion} published — draft cleared`,
        );
      } else {
        get().pushToast(
          "success",
          `Loaded ${remoteManifest.pack_name} v${remoteManifest.pack_version}`,
        );
      }
    } catch (err) {
      await ensureMinDuration(startedAt);
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null, fetchingSquadPack: false });
    }
  },

  seedDevSandbox: async () => {
    if (!isTauriRuntime()) return;
    set({
      busyAction: "Seeding macOS Dev Sandbox Squad Pack...",
      fetchingSquadPack: true,
      lastError: null,
    });
    try {
      const snapshot = await tauriApi.seedDevSandbox();
      const [settings, postSync, directoryStatus] = await Promise.all([
        tauriApi.loadSettings().catch(() => get().settings),
        fetchPostSyncState(
          snapshot.manifest,
          snapshot.report.vanilla_mode,
          [],
          false,
          get().modsTxt,
        ),
        tauriApi.getDirectoryStatus().catch(() => get().directoryStatus),
      ]);
      const curatorDraft = get().curatorDraft;
      const activeManifest = resolveActiveManifest(
        settings.curator_mode,
        snapshot.manifest,
        curatorDraft,
      );
      set({
        settings,
        remoteManifest: snapshot.manifest,
        staleDraftDismissed: false,
        manifest: activeManifest,
        syncReport: snapshot.report,
        installedMods: snapshot.installed_mods,
        locallyDisabledMods: snapshot.locally_disabled_mods ?? [],
        expectedMergeFingerprint: snapshot.expected_merge_fingerprint,
        vanillaMode: snapshot.report.vanilla_mode,
        directoryStatus,
        ...postSync,
      });
      if (settings.curator_mode && curatorDraft) {
        await get().recomputeDiff();
      }
      get().pushToast(
        "success",
        `Seeded Dev Sandbox: ${snapshot.manifest.pack_name} v${snapshot.manifest.pack_version}`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null, fetchingSquadPack: false });
    }
  },

  recomputeDiff: async () => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime()) return;
    try {
      const snapshot = await tauriApi.computeSyncDiff(manifest);
      const postSync = await fetchPostSyncState(
        manifest,
        snapshot.report.vanilla_mode,
        get().unmanagedFiles,
        get().quarantineDismissed,
        get().modsTxt,
      );
      set({
        syncReport: snapshot.report,
        installedMods: snapshot.installed_mods,
        locallyDisabledMods: snapshot.locally_disabled_mods ?? [],
        expectedMergeFingerprint: snapshot.expected_merge_fingerprint,
        vanillaMode: snapshot.report.vanilla_mode,
        ...postSync,
      });
    } catch (err) {
      set({ lastError: errorMessage(err) });
    }
  },

  syncConfigs: async () => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime()) return;
    set({ busyAction: "Syncing configuration files...", lastError: null });
    try {
      const result = await tauriApi.syncConfigs(manifest);
      set({ syncReport: result.report });
      const count = result.synced_paths.length;
      get().pushToast(
        "success",
        count > 0
          ? `Synced ${count} configuration file${count === 1 ? "" : "s"}.`
          : "All Synced Configs are already up to date.",
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null });
    }
  },

  syncUe4ss: async () => {
    const manifest = get().manifest;
    const syncReport = get().syncReport;
    if (!manifest || !isTauriRuntime()) return;
    if (get().vanillaMode) {
      get().pushToast(
        "warning",
        "Disable Vanilla Mode before installing or updating UE4SS.",
      );
      return;
    }
    if (syncReport?.ue4ss_compatibility.has_incompatible) {
      get().pushToast(
        "warning",
        "Resolve UE4SS compatibility conflicts before installing or updating UE4SS.",
      );
      return;
    }

    const isUpdate = syncReport?.ue4ss_status.status === "outdated";
    const versionLabel = manifest.ue4ss.version.trim().replace(/^v/i, "");
    set({
      busyAction: isUpdate
        ? `Updating UE4SS to v${versionLabel}...`
        : `Installing UE4SS v${versionLabel}...`,
      lastError: null,
    });
    try {
      const result = await tauriApi.syncUe4ss(manifest);
      const installedLabel = result.version.trim().replace(/^v/i, "");
      await get().recomputeDiff();
      await Promise.all([
        get().refreshModsTxt(false),
        get().refreshDirectoryStatus(),
      ]);
      get().pushToast(
        "success",
        isUpdate
          ? `UE4SS updated to v${installedLabel}.`
          : `UE4SS v${installedLabel} installed.`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null });
    }
  },

  runMerger: async () => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime()) return;
    set({ busyAction: "Running IRR Mod Merger...", lastError: null });
    try {
      const report = await tauriApi.runMerger(manifest);
      await get().recomputeDiff();
      get().pushToast(
        "success",
        `IRR Mod Merger finished — updated ${report.output_files.length} merged output file${report.output_files.length === 1 ? "" : "s"}.`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null });
    }
  },

  toggleVanillaMode: async () => {
    if (!isTauriRuntime()) {
      set((s) => ({ vanillaMode: !s.vanillaMode }));
      return;
    }
    const target = !get().vanillaMode;
    if (target && get().updateQueue) {
      await get().cancelUpdateQueue();
    }
    set({
      busyAction: target
        ? "Enabling Vanilla Mode..."
        : "Restoring Squad Pack from Staging Area...",
      lastError: null,
    });
    try {
      const report = await tauriApi.setVanillaMode(target);
      set({ vanillaMode: report.vanilla_mode });
      await get().recomputeDiff();
      await Promise.all([
        get().refreshModsTxt(false),
        get().refreshDirectoryStatus(),
      ]);
      get().pushToast(
        "info",
        report.vanilla_mode
          ? `Vanilla Mode enabled (${report.files_affected.length} managed files removed).`
          : `Vanilla Mode disabled (${report.files_affected.length} files restored).`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null });
    }
  },

  setLocalModEnabled: async (modId, enabled) => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime()) return;
    if (get().vanillaMode) {
      get().pushToast(
        "warning",
        "Disable Vanilla Mode before toggling individual mods.",
      );
      return;
    }
    const modEntry = manifest.mods.find((m) => m.id === modId);
    const modLabel = modEntry?.name ?? modId;

    set({ togglingModId: modId, lastError: null });
    try {
      const report = await tauriApi.setLocalModEnabled(
        manifest,
        modId,
        enabled,
      );
      await get().recomputeDiff();
      await get().refreshModsTxt(false);

      if (report.status === "disabled") {
        const mergeNote = report.cleared_merge_fingerprint
          ? " Re-run IRR Mod Merger to update merged assets."
          : "";
        get().pushToast(
          modEntry?.optional ? "info" : "warning",
          `${modLabel} disabled locally (Staging Area kept intact).${mergeNote}`,
        );
      } else if (report.status === "restored_from_staging") {
        get().pushToast(
          "success",
          `${modLabel} re-enabled from Staging Area (${report.files_affected.length} file${report.files_affected.length === 1 ? "" : "s"}).`,
        );
      } else if (report.status === "restored_from_archive") {
        get().pushToast(
          "success",
          `${modLabel} re-enabled from cached archive (${report.files_affected.length} file${report.files_affected.length === 1 ? "" : "s"}).`,
        );
      } else if (report.status === "needs_install") {
        get().pushToast(
          "info",
          `${modLabel} re-enabled — download from Sync View to install.`,
        );
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ togglingModId: null });
    }
  },

  cleanupDisabledMods: async () => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime()) return;
    if (get().vanillaMode) {
      get().pushToast(
        "warning",
        "Disable Vanilla Mode before cleaning up disabled mods.",
      );
      return;
    }

    set({
      cleaningDisabledMods: true,
      busyAction: "Cleaning up Curator-disabled mods...",
      lastError: null,
    });
    try {
      const report = await tauriApi.cleanupDisabledMods(manifest);
      await get().recomputeDiff();
      await Promise.all([
        get().refreshModsTxt(false),
        get().refreshDirectoryStatus(),
      ]);
      const modCount = report.cleaned_mod_ids.length;
      const fileCount = report.removed_files.length;
      get().pushToast(
        "success",
        modCount > 0
          ? `Cleaned ${modCount} Curator-disabled mod${modCount === 1 ? "" : "s"} (${fileCount} file${fileCount === 1 ? "" : "s"} removed).`
          : "No stale Curator-disabled mod files found.",
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ cleaningDisabledMods: false, busyAction: null });
    }
  },

  confirmQuarantine: async () => {
    if (!isTauriRuntime()) return;
    const filesToQuarantine = get().unmanagedFiles;
    if (filesToQuarantine.length === 0) return;
    set({ quarantining: true, lastError: null });
    try {
      const report =
        await tauriApi.quarantinePreExistingFiles(filesToQuarantine);
      set({
        unmanagedFiles: [],
        quarantineDismissed: false,
      });
      await get().refreshDirectoryStatus();
      get().pushToast(
        "success",
        `Quarantined ${report.quarantined_files.length} pre-existing file${report.quarantined_files.length === 1 ? "" : "s"} to backups/pre-existing.`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ quarantining: false });
    }
  },

  scanExistingMods: async () => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime() || get().vanillaMode) return;
    const startedAt = Date.now();
    set({ scanningExistingMods: true });
    try {
      const report = await tauriApi.scanExistingMods(manifest);
      const [snapshot, modsTxt, directoryStatus] = await Promise.all([
        tauriApi.computeSyncDiff(manifest).catch(() => null),
        tauriApi.readModsTxt().catch(() => get().modsTxt),
        tauriApi.getDirectoryStatus().catch(() => get().directoryStatus),
      ]);
      await ensureMinDuration(startedAt);
      set({
        ...(snapshot
          ? {
              syncReport: snapshot.report,
              installedMods: snapshot.installed_mods,
              locallyDisabledMods: snapshot.locally_disabled_mods ?? [],
              expectedMergeFingerprint: snapshot.expected_merge_fingerprint,
              vanillaMode: snapshot.report.vanilla_mode,
            }
          : {}),
        detectedExistingMods: report.detected_mods,
        unmanagedFiles: report.remaining_unmanaged_files,
        quarantineDismissed: false,
        modsTxt,
        directoryStatus,
      });

      const detectedCount = report.detected_mods.length;
      const unmanagedCount = report.remaining_unmanaged_files.length;
      if (detectedCount > 0 && unmanagedCount > 0) {
        get().pushToast(
          "info",
          `Detected ${detectedCount} Squad Pack mod${detectedCount === 1 ? "" : "s"} and ${unmanagedCount} unmanaged file${unmanagedCount === 1 ? "" : "s"}.`,
        );
      } else if (detectedCount > 0) {
        get().pushToast(
          "success",
          `Detected ${detectedCount} existing Squad Pack mod${detectedCount === 1 ? "" : "s"} ready to adopt.`,
        );
      } else if (unmanagedCount > 0) {
        get().pushToast(
          "info",
          `No Squad Pack mods matched, but ${unmanagedCount} unmanaged file${unmanagedCount === 1 ? "" : "s"} found in your game folder.`,
        );
      } else if (snapshot && !snapshot.report.is_clean) {
        get().pushToast(
          "info",
          "Rescan complete — sync status updated.",
        );
      } else {
        get().pushToast(
          "info",
          "Rescan complete — game folder is in sync.",
        );
      }
    } catch (err) {
      await ensureMinDuration(startedAt);
      get().pushToast("error", errorMessage(err));
    } finally {
      set({ scanningExistingMods: false });
    }
  },

  adoptExistingMods: async (modIds) => {
    const manifest = get().manifest;
    if (!manifest || !isTauriRuntime() || modIds.length === 0) return;
    set({
      adoptingModIds: modIds,
      busyAction:
        modIds.length === 1
          ? "Adopting existing mod..."
          : `Adopting ${modIds.length} existing mods...`,
      lastError: null,
    });
    try {
      const report = await tauriApi.adoptExistingMods(manifest, modIds);
      await get().recomputeDiff();
      await get().refreshDirectoryStatus();
      const modCount = report.adopted_mods.length;
      get().pushToast(
        "success",
        `Adopted ${modCount} existing mod${modCount === 1 ? "" : "s"} (${report.total_files_adopted} file${report.total_files_adopted === 1 ? "" : "s"} staged & tracked).`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ adoptingModIds: [], busyAction: null });
    }
  },

  restoreQuarantinedFiles: async () => {
    if (!isTauriRuntime()) return;
    set({ restoringQuarantine: true, lastError: null });
    try {
      const report = await tauriApi.restoreQuarantinedFiles();
      const [unmanaged, modsTxt, directoryStatus] = await Promise.all([
        tauriApi.scanUnmanagedFiles().catch(() => get().unmanagedFiles),
        tauriApi.readModsTxt().catch(() => get().modsTxt),
        tauriApi.getDirectoryStatus().catch(() => get().directoryStatus),
      ]);
      set({
        unmanagedFiles: unmanaged,
        quarantineDismissed: true,
        modsTxt,
        directoryStatus,
      });
      await get().recomputeDiff();
      const count = report.quarantined_files.length;
      get().pushToast(
        count > 0 ? "success" : "info",
        count > 0
          ? `Restored ${count} quarantined file${count === 1 ? "" : "s"} back to your game folder.`
          : "No quarantined files were found to restore.",
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ restoringQuarantine: false });
    }
  },

  refreshDirectoryStatus: async () => {
    if (!isTauriRuntime()) return;
    try {
      const directoryStatus = await tauriApi.getDirectoryStatus();
      set({ directoryStatus });
    } catch {
      // Ignore transient errors when game install is not configured yet.
    }
  },

  openDirectory: async (target) => {
    if (!isTauriRuntime()) {
      get().pushToast("info", `Open folder (${target}) is available in the desktop app.`);
      return;
    }
    try {
      await tauriApi.openKnownDirectory(target);
    } catch (err) {
      get().pushToast("error", errorMessage(err));
    }
  },

  ingestArchives: async (paths) => {
    const manifest = get().manifest;
    if (!manifest) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest in Settings before dropping mod archives.",
      );
      return;
    }
    const archives = paths.filter((p) => /\.(zip|7z|rar)$/i.test(p));
    if (archives.length === 0) {
      get().pushToast(
        "warning",
        "Only .zip, .7z, and .rar mod archives are supported.",
      );
      return;
    }
    set({
      busyAction: `Ingesting ${archives.length} archive${archives.length === 1 ? "" : "s"}...`,
      lastError: null,
    });
    let succeeded = 0;
    let lastTransition: UpdateQueueTransition | null = null;
    const untrackedModIds: string[] = [];
    try {
      for (const archivePath of archives) {
        try {
          const result = await tauriApi.ingestArchiveFile(
            archivePath,
            manifest,
          );
          succeeded += 1;
          get().pushToast(
            "success",
            `Staged & deployed ${result.mod_name} v${result.version}`,
          );
          const currentQueue = get().updateQueue;
          if (currentQueue) {
            const transition = completeQueueItem(currentQueue, result.mod_id);
            set({ updateQueue: transition.queue });
            untrackedModIds.push(result.mod_id);
            lastTransition = transition;
          }
        } catch (err) {
          get().pushToast("error", errorMessage(err));
        }
      }
      if (succeeded > 0) {
        await get().recomputeDiff();
      }
      if (isTauriRuntime()) {
        for (const modId of untrackedModIds) {
          await tauriApi.untrackDownloadsWatcherMod(modId).catch(() => {});
        }
      }
      if (lastTransition) {
        await runQueueTransitionEffects(lastTransition, manifest);
      }
    } finally {
      set({ busyAction: null });
    }
  },

  handleNxmLink: async (link) => {
    const manifest = get().manifest;
    if (!manifest) {
      get().pushToast(
        "warning",
        `Received nxm:// link for mod #${link.mod_id}, but no Squad Pack is loaded yet.`,
      );
      return;
    }
    const matchedMod = manifest.mods.find(
      (entry) =>
        entry.source.type === "nexus" &&
        entry.source.game_domain.toLowerCase() === link.game_domain.toLowerCase() &&
        entry.source.mod_id === link.mod_id &&
        entry.source.file_id === link.file_id,
    );
    if (matchedMod && get().updateQueue) {
      set((state) => ({
        updateQueue: state.updateQueue
          ? markQueueItemIngesting(state.updateQueue, matchedMod.id)
          : null,
      }));
    }
    set({
      busyAction: `Downloading mod #${link.mod_id} via nxm://...`,
      lastError: null,
    });
    try {
      const result = await tauriApi.ingestNxmLink(link, manifest);
      await get().recomputeDiff();
      get().pushToast(
        "success",
        `Synced ${result.mod_name} v${result.version} via nxm://`,
      );
      const currentQueue = get().updateQueue;
      if (currentQueue) {
        const transition = completeQueueItem(currentQueue, result.mod_id);
        await applyQueueTransition(transition, manifest, result.mod_id);
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      const currentQueue = get().updateQueue;
      if (currentQueue && matchedMod) {
        const transition = failQueueItem(currentQueue, matchedMod.id, msg);
        await applyQueueTransition(transition, manifest);
      }
    } finally {
      set({ busyAction: null });
    }
  },

  handleModUpdateProgress: (progress) => {
    set((state) => ({
      modUpdateProgress: {
        ...state.modUpdateProgress,
        [progress.mod_id]: progress,
      },
    }));

    const currentQueue = get().updateQueue;
    if (currentQueue) {
      if (
        progress.stage === "verifying" ||
        progress.stage === "extracting" ||
        progress.stage === "deploying"
      ) {
        set({
          updateQueue: markQueueItemIngesting(currentQueue, progress.mod_id),
        });
      } else if (progress.stage === "failed") {
        const transition = failQueueItem(
          currentQueue,
          progress.mod_id,
          progress.message ?? "Mod ingestion failed.",
        );
        if (transition.queue !== currentQueue) {
          void applyQueueTransition(transition, get().manifest);
        }
      }
    }

    if (progress.stage === "done") {
      const modId = progress.mod_id;
      window.setTimeout(() => {
        const current = get().modUpdateProgress[modId];
        if (current && current.stage === "done") {
          get().clearModUpdateProgress(modId);
        }
      }, 2500);
    }
  },

  clearModUpdateProgress: (modId) => {
    set((state) => {
      if (!(modId in state.modUpdateProgress)) return state;
      const next = { ...state.modUpdateProgress };
      delete next[modId];
      return { modUpdateProgress: next };
    });
  },

  startUpdateQueue: async (onlyModId) => {
    const { manifest, syncReport, vanillaMode } = get();
    if (!manifest || !syncReport) return;
    if (vanillaMode) {
      get().pushToast(
        "warning",
        "Disable Vanilla Mode before starting an Update Queue.",
      );
      return;
    }

    const built = buildUpdateQueue(manifest, syncReport, onlyModId);
    if (!built) {
      get().pushToast(
        "info",
        "No enabled Nexus Mod Entries need an update.",
      );
      return;
    }

    // Clear any prior queue / watcher before scanning local archives so
    // pre-queue progress events never trigger stale queue transitions.
    if (get().updateQueue) {
      set({ updateQueue: null });
      if (isTauriRuntime()) {
        await tauriApi.stopDownloadsWatcher().catch(() => {});
      }
    }

    const queuedModIds = built.items.map((item) => item.mod_id);
    let nextQueue: UpdateQueueState = built;
    let nextModToOpen: string | null = built.items[0]?.mod_id ?? null;
    let remainingModIds: string[] = queuedModIds;

    if (isTauriRuntime()) {
      set({ busyAction: "Checking local archives...", lastError: null });
      try {
        const localReport = await tauriApi.ingestExistingLocalArchives(
          manifest,
          queuedModIds,
        );
        const applied = applyLocalArchiveIntake(built, localReport);
        nextQueue = applied.queue;
        nextModToOpen = applied.nextModToOpen;
        remainingModIds = localReport.remaining_mod_ids;

        if (localReport.ingested.length > 0) {
          await get().recomputeDiff();
        }

        for (const failure of localReport.failed) {
          get().pushToast(
            "error",
            `Failed to ingest local archive for ${failure.mod_id}: ${failure.error}`,
          );
        }

        if (applied.finished) {
          set({ updateQueue: nextQueue });
          if (localReport.ingested.length > 0) {
            const count = localReport.ingested.length;
            const noun = count === 1 ? "mod" : "mods";
            get().pushToast(
              "success",
              localReport.failed.length === 0
                ? `Installed ${count} ${noun} from local archives — no downloads needed.`
                : `Installed ${count} ${noun} from local archives (${localReport.failed.length} failed).`,
            );
          }
          return;
        }

        if (localReport.ingested.length > 0) {
          const count = localReport.ingested.length;
          const noun = count === 1 ? "mod" : "mods";
          get().pushToast(
            "success",
            `Installed ${count} ${noun} from local archives. ${remainingModIds.length} remaining to download.`,
          );
        }
      } catch (err) {
        const msg = errorMessage(err);
        set({ lastError: msg });
        get().pushToast("error", msg);
        return;
      } finally {
        set({ busyAction: null });
      }
    }

    let watchedDir: string | null =
      get().settings.downloads_dir_override ?? get().defaultDownloadsDir;
    let watcherActive = false;
    let watcherError: string | null = null;

    if (isTauriRuntime() && remainingModIds.length > 0) {
      try {
        const status = await tauriApi.startDownloadsWatcher(
          manifest,
          remainingModIds,
        );
        watchedDir = status.watched_dir ?? watchedDir;
        watcherActive = status.active;
        watcherError = status.error ?? null;
      } catch (err) {
        watcherActive = false;
        watcherError = errorMessage(err);
      }
    }

    const queue: UpdateQueueState = {
      ...nextQueue,
      watched_dir: watchedDir,
      watcher_active: watcherActive,
      watcher_error: watcherError,
    };
    set({ updateQueue: queue });

    if (nextModToOpen) {
      await openModDownloadPage(nextModToOpen, manifest);
    }
  },

  skipUpdateQueueItem: async () => {
    const { updateQueue, manifest } = get();
    if (!updateQueue) return;

    const skippedModId =
      updateQueue.active_index !== null
        ? updateQueue.items[updateQueue.active_index]?.mod_id
        : undefined;
    const transition = skipActiveQueueItem(updateQueue);
    await applyQueueTransition(transition, manifest, skippedModId);
  },

  reopenActiveQueuePage: async () => {
    const { updateQueue, manifest } = get();
    if (!updateQueue || updateQueue.active_index === null) return;
    const activeEntry = updateQueue.items[updateQueue.active_index];
    if (activeEntry) {
      await openModDownloadPage(activeEntry.mod_id, manifest);
    }
  },

  cancelUpdateQueue: async () => {
    const cancelled = cancelUpdateQueueState(get().updateQueue);
    set({ updateQueue: cancelled.queue });
    if (cancelled.shouldStopWatcher && isTauriRuntime()) {
      await tauriApi.stopDownloadsWatcher().catch(() => {});
    }
  },

  handleDownloadsWatcherEvent: async (event) => {
    const { updateQueue, manifest } = get();
    if (!updateQueue) return;

    if (event.kind === "matched_found") {
      set({ updateQueue: markQueueItemIngesting(updateQueue, event.mod_id) });
      return;
    }

    if (event.kind === "watch_dir_unavailable") {
      set({
        updateQueue: {
          ...updateQueue,
          watched_dir: event.path,
          watcher_active: false,
          watcher_error: event.reason,
        },
      });
      return;
    }

    if (event.kind === "matched_ingested") {
      const transition = completeQueueItem(updateQueue, event.mod_id);
      set({ updateQueue: transition.queue });
      get().pushToast(
        "success",
        `Staged & deployed ${event.result.mod_name} v${event.result.version} from Downloads`,
      );
      await get().recomputeDiff();
      await runQueueTransitionEffects(transition, manifest);
      return;
    }

    if (event.kind === "matched_failed") {
      const transition = failQueueItem(updateQueue, event.mod_id, event.error);
      get().pushToast("error", `Failed to ingest ${event.mod_id}: ${event.error}`);
      await applyQueueTransition(transition, manifest);
    }
  },

  saveSettings: async (next) => {
    if (!isTauriRuntime()) {
      const nextManifest = resolveActiveManifest(
        next.curator_mode,
        get().remoteManifest,
        get().curatorDraft,
      );
      set({
        settings: next,
        manifest: nextManifest,
        activeTab:
          !next.curator_mode && get().activeTab === "curator"
            ? "sync"
            : get().activeTab,
      });
      get().pushToast("success", "Settings saved.");
      return true;
    }

    const prev = get().settings;
    set({ busyAction: "Saving settings...", lastError: null });
    try {
      const saved = await tauriApi.saveSettings(next);
      const prevManifest = get().manifest;
      const nextManifest = resolveActiveManifest(
        saved.curator_mode,
        get().remoteManifest,
        get().curatorDraft,
      );
      set({
        settings: saved,
        manifest: nextManifest,
        activeTab:
          !saved.curator_mode && get().activeTab === "curator"
            ? "sync"
            : get().activeTab,
      });

      if (prev.game_path_override !== saved.game_path_override) {
        await get().redetectGameInstall(
          saved.game_path_override ?? null,
          !saved.game_path_override,
        );
      }
      if (
        saved.squad_pack_url &&
        prev.squad_pack_url !== saved.squad_pack_url
      ) {
        await get().refreshSquadPack();
      } else if (prev.curator_mode !== saved.curator_mode && prevManifest !== nextManifest) {
        await get().recomputeDiff();
      }
      get().pushToast("success", "Settings saved.");
      return true;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return false;
    } finally {
      set({ busyAction: null });
    }
  },

  redetectGameInstall: async (overridePath, forceAuto = false) => {
    if (!isTauriRuntime()) return;
    const startedAt = Date.now();
    set({
      busyAction: "Detecting game installation...",
      redetectingGame: true,
      lastError: null,
    });
    try {
      const cleanedOverride = overridePath?.trim() || null;
      const install = await tauriApi.detectGameInstall(
        cleanedOverride,
        forceAuto,
      );
      const currentSettings = get().settings;
      const targetOverride = forceAuto ? null : cleanedOverride;
      if (currentSettings.game_path_override !== targetOverride) {
        const saved = await tauriApi.saveSettings({
          ...currentSettings,
          game_path_override: targetOverride,
        });
        set({ settings: saved });
      }
      const [unmanaged, modsTxt, directoryStatus] = await Promise.all([
        tauriApi.scanUnmanagedFiles().catch(() => []),
        tauriApi.readModsTxt().catch(() => null),
        tauriApi.getDirectoryStatus().catch(() => null),
      ]);
      await ensureMinDuration(startedAt);
      set({
        gameInstall: install,
        unmanagedFiles: unmanaged,
        modsTxt,
        directoryStatus,
      });
      await get().recomputeDiff();
      get().pushToast("success", `Detected game at ${install.game_root}`);
    } catch (err) {
      await ensureMinDuration(startedAt);
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null, redetectingGame: false });
    }
  },

  verifyNexusKey: async (apiKey) => {
    if (!isTauriRuntime()) return;
    set({ verifyingNexusKey: true, lastError: null });
    try {
      const validation = await tauriApi.verifyNexusApiKey(apiKey);
      set({ nexusValidation: validation });
      get().pushToast(
        "success",
        `Verified Nexus key for ${validation.name} (${validation.is_premium ? "Premium" : "Free"}).`,
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ nexusValidation: null, lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ verifyingNexusKey: false });
    }
  },

  toggleNxmHandler: async (enable) => {
    if (!isTauriRuntime()) return;
    set({
      busyAction: enable
        ? "Registering nxm:// protocol handler..."
        : "Unregistering nxm:// protocol handler...",
      lastError: null,
    });
    try {
      const result = enable
        ? await tauriApi.registerNxmHandler()
        : await tauriApi.unregisterNxmHandler();
      set((state) => ({
        nxmStatus: result.status,
        settings: {
          ...state.settings,
          nxm_registration: result.registration,
        },
      }));
      get().pushToast(
        "success",
        enable
          ? "Red River Sync is now registered for nxm:// links."
          : "nxm:// handler unregistered (prior handler restored if present).",
      );
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ busyAction: null });
    }
  },

  simulateNxmLink: async (rawUrl) => {
    if (!isTauriRuntime()) return;
    try {
      await tauriApi.simulateNxmLink(rawUrl);
      get().pushToast("info", "Simulated nxm:// deep link dispatched.");
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    }
  },

  refreshModsTxt: async (notify = false) => {
    if (!isTauriRuntime()) return;
    const startedAt = Date.now();
    set({ refreshingModsTxt: true });
    try {
      const modsTxt = await tauriApi.readModsTxt();
      if (notify) {
        await ensureMinDuration(startedAt);
      }
      set({ modsTxt });
      if (notify) {
        get().pushToast(
          "info",
          `Reloaded mods.txt (${modsTxt.entries.length} ${modsTxt.entries.length === 1 ? "entry" : "entries"}).`,
        );
      }
    } catch (err) {
      if (notify) {
        await ensureMinDuration(startedAt);
        get().pushToast("error", errorMessage(err));
      }
    } finally {
      set({ refreshingModsTxt: false });
    }
  },

  refreshDotnetStatus: async () => {
    if (!isTauriRuntime()) return;
    const startedAt = Date.now();
    set({ checkingDotnet: true });
    try {
      const dotnetStatus = await tauriApi.checkDotnetRuntime();
      await ensureMinDuration(startedAt);
      set({ dotnetStatus });
      if (dotnetStatus.installed) {
        get().pushToast(
          "success",
          `.NET ${dotnetStatus.detected_versions[0] ?? "8.0"} Runtime detected.`,
        );
      } else {
        get().pushToast("warning", ".NET 8.0 Runtime was not detected.");
      }
    } catch (err) {
      await ensureMinDuration(startedAt);
      get().pushToast("error", errorMessage(err));
    } finally {
      set({ checkingDotnet: false });
    }
  },

  openExternal: async (url) => {
    if (!isTauriRuntime()) {
      window.open(url, "_blank", "noopener,noreferrer");
      return;
    }
    try {
      await tauriApi.openExternalUrl(url);
    } catch (err) {
      get().pushToast("error", errorMessage(err));
    }
  },

  checkCuratorUpdates: async () => {
    const manifest = get().manifest;
    if (!manifest) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before checking Nexus updates.",
      );
      return;
    }
    if (!isTauriRuntime()) return;

    set({ checkingCuratorUpdates: true, lastError: null });
    try {
      const report = await tauriApi.checkCuratorUpdates(manifest);
      set({ curatorUpdateReport: report });
      if (report.halted_by_rate_limit) {
        get().pushToast(
          "warning",
          "Nexus update check paused early to protect API rate-limit quota.",
        );
      } else if (report.updates_available > 0) {
        get().pushToast(
          "info",
          `${report.updates_available} Nexus mod update${report.updates_available === 1 ? "" : "s"} available.`,
        );
      } else {
        get().pushToast("success", "All checked Nexus Mod Entries are up to date.");
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ checkingCuratorUpdates: false });
    }
  },

  refreshRecentDownloads: async (limit = 20) => {
    if (!isTauriRuntime()) return;
    set({ loadingRecentDownloads: true });
    try {
      const files = await tauriApi.listRecentDownloads(limit);
      set({ recentDownloads: files });
    } catch (err) {
      get().pushToast("error", errorMessage(err));
    } finally {
      set({ loadingRecentDownloads: false });
    }
  },

  setArmedCuratorDrop: (target) => set({ armedCuratorDrop: target }),

  setDroppedAddModArchivePath: (path) =>
    set({ droppedAddModArchivePath: path }),

  clearCuratorLayoutMismatch: (modId) =>
    set((state) => {
      if (!(modId in state.curatorLayoutMismatches)) return state;
      const next = { ...state.curatorLayoutMismatches };
      delete next[modId];
      return { curatorLayoutMismatches: next };
    }),

  applyCuratorModUpdate: async (
    modId,
    targetFileId,
    targetVersion,
    archivePath,
  ) => {
    if (!isTauriRuntime()) return false;
    const draft = get().ensureCuratorDraft();
    if (!draft) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before applying Curator updates.",
      );
      return false;
    }

    set({ applyingCuratorModId: modId, lastError: null });
    try {
      const outcome = await tauriApi.applyCuratorModUpdate(
        draft,
        modId,
        targetFileId,
        targetVersion,
        archivePath,
      );
      if (outcome.status === "layout_mismatch") {
        set((state) => ({
          curatorLayoutMismatches: {
            ...state.curatorLayoutMismatches,
            [modId]: outcome.mismatch,
          },
        }));
        get().pushToast(
          "error",
          `Archive layout did not match install_rules for ${modId}.`,
        );
        return false;
      }

      const updatedDraft = outcome.draft;
      const activeManifest = resolveActiveManifest(
        get().settings.curator_mode,
        get().remoteManifest,
        updatedDraft,
      );
      set((state) => {
        const nextMismatches = { ...state.curatorLayoutMismatches };
        delete nextMismatches[modId];
        return {
          curatorDraft: updatedDraft,
          manifest: activeManifest,
          armedCuratorDrop: null,
          curatorLayoutMismatches: nextMismatches,
        };
      });
      await get().recomputeDiff();
      await get().refreshDirectoryStatus();
      get().pushToast(
        "success",
        `Applied ${modId} v${targetVersion} (#${targetFileId}) to Curator Draft.`,
      );
      return true;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return false;
    } finally {
      set({ applyingCuratorModId: null });
    }
  },

  addModToCuratorDraft: async (entry, archivePath) => {
    if (!isTauriRuntime()) return null;
    const draft = get().ensureCuratorDraft();
    if (!draft) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before adding a Mod Entry.",
      );
      return null;
    }

    set({ applyingCuratorModId: entry.id, lastError: null });
    try {
      const outcome = await tauriApi.addModToCuratorDraft(
        draft,
        entry,
        archivePath,
      );
      if (outcome.status === "layout_mismatch") {
        get().pushToast(
          "error",
          `Archive layout did not match install_rules for ${entry.name}.`,
        );
        return outcome;
      }

      const updatedDraft = outcome.draft;
      const activeManifest = resolveActiveManifest(
        get().settings.curator_mode,
        get().remoteManifest,
        updatedDraft,
      );
      set({
        curatorDraft: updatedDraft,
        manifest: activeManifest,
        armedCuratorDrop: null,
        droppedAddModArchivePath: null,
      });
      await get().recomputeDiff();
      await Promise.all([
        get().refreshModsTxt(false),
        get().refreshDirectoryStatus(),
      ]);
      get().pushToast(
        "success",
        `Installed & added ${entry.name} v${entry.version} to Curator Draft.`,
      );
      return outcome;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return null;
    } finally {
      set({ applyingCuratorModId: null });
    }
  },

  removeAddedModFromCuratorDraft: async (modId) => {
    if (!isTauriRuntime()) return false;
    const draft = get().curatorDraft;
    if (!draft) return false;

    set({ applyingCuratorModId: modId, lastError: null });
    try {
      const updatedDraft = await tauriApi.removeAddedModFromCuratorDraft(
        draft,
        modId,
      );
      const activeManifest = resolveActiveManifest(
        get().settings.curator_mode,
        get().remoteManifest,
        updatedDraft,
      );
      set({
        curatorDraft: updatedDraft,
        manifest: activeManifest,
      });
      await get().recomputeDiff();
      await Promise.all([
        get().refreshModsTxt(false),
        get().refreshDirectoryStatus(),
      ]);
      get().pushToast("info", `Removed ${modId} from Curator Draft.`);
      return true;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return false;
    } finally {
      set({ applyingCuratorModId: null });
    }
  },

  discardCuratorDraft: async () => {
    const remoteManifest = get().remoteManifest;
    if (isTauriRuntime()) {
      try {
        await tauriApi.discardCuratorDraft();
      } catch (err) {
        const msg = errorMessage(err);
        set({ lastError: msg });
        get().pushToast("error", msg);
        return;
      }
    }
    set({
      curatorDraft: null,
      staleDraftDismissed: false,
      manifest: resolveActiveManifest(
        get().settings.curator_mode,
        remoteManifest,
        null,
      ),
    });
    await get().recomputeDiff();
    get().pushToast("info", "Curator Draft discarded.");
  },

  dismissStaleDraftWarning: () => set({ staleDraftDismissed: true }),

  ensureCuratorDraft: () => {
    const existing = get().curatorDraft;
    if (existing) return existing;
    const remote = get().remoteManifest;
    if (!remote) return null;
    return createCuratorDraft(remote);
  },

  updateCuratorDraftModFlags: async (modId, patch) => {
    const draft = get().ensureCuratorDraft();
    if (!draft) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before editing Curator Draft flags.",
      );
      return;
    }

    const nextDraft = updateDraftModFlags(draft, modId, patch);
    set({ updatingDraftFlagsModId: modId, lastError: null });
    try {
      const savedDraft = isTauriRuntime()
        ? await tauriApi.saveCuratorDraft(nextDraft)
        : nextDraft;
      set({
        curatorDraft: savedDraft,
        manifest: resolveActiveManifest(
          get().settings.curator_mode,
          get().remoteManifest,
          savedDraft,
        ),
      });
      await get().recomputeDiff();
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ updatingDraftFlagsModId: null });
    }
  },

  exportSquadPack: async (request) => {
    const manifest = get().manifest;
    if (!manifest) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before exporting.",
      );
      return null;
    }
    if (!isTauriRuntime()) return null;

    set({ exportingSquadPack: true, lastError: null });
    try {
      const report = await tauriApi.exportSquadPack(manifest, request);
      const currentDraft = get().curatorDraft;
      if (currentDraft && get().settings.curator_mode) {
        const nextDraft: CuratorDraft = {
          ...currentDraft,
          exported_pack_version: report.pack_version,
        };
        try {
          const savedDraft = await tauriApi.saveCuratorDraft(nextDraft);
          set({
            curatorDraft: savedDraft,
            manifest: resolveActiveManifest(
              get().settings.curator_mode,
              get().remoteManifest,
              savedDraft,
            ),
          });
        } catch {
          set({ curatorDraft: nextDraft });
        }
      }
      set({ lastExportReport: report });
      const count = report.exported_configs.length;
      get().pushToast(
        "success",
        `Exported Squad Pack v${report.pack_version} (${count} Synced Config${count === 1 ? "" : "s"}).`,
      );
      return report;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return null;
    } finally {
      set({ exportingSquadPack: false });
    }
  },

  publishSquadPackToGitHub: async (request) => {
    const manifest = get().manifest;
    if (!manifest) {
      get().pushToast(
        "warning",
        "Load a Squad Pack manifest before publishing.",
      );
      return null;
    }
    if (!isTauriRuntime()) return null;

    set({ publishingSquadPack: true, lastError: null });
    try {
      const report = await tauriApi.publishSquadPackToGitHub(manifest, request);
      if (get().curatorDraft) {
        await tauriApi.discardCuratorDraft().catch(() => {});
      }
      set({
        lastPublishReport: report,
        curatorDraft: null,
        staleDraftDismissed: false,
      });
      const count = report.exported_configs.length;
      get().pushToast(
        "success",
        `Published Squad Pack v${report.pack_version} to ${report.owner}/${report.repo}@${report.branch} (${count} Synced Config${count === 1 ? "" : "s"}).`,
      );
      await get().refreshSquadPack();
      return report;
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
      return null;
    } finally {
      set({ publishingSquadPack: false });
    }
  },

  requestLaunchGame: async () => {
    if (!isTauriRuntime()) {
      get().pushToast(
        "info",
        "Simulated Steam launch (steam://rungameid/2116120).",
      );
      return;
    }
    set({ launchingGame: true, lastError: null });
    try {
      const preflight = await tauriApi.checkLaunchPreflight(get().manifest);
      if (preflight.can_launch_cleanly) {
        const result = await tauriApi.launchGame();
        get().pushToast(result.simulated ? "info" : "success", result.message);
      } else {
        set({ launchPreflight: preflight });
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ launchingGame: false });
    }
  },

  confirmLaunchGame: async () => {
    set({ launchPreflight: null });
    if (!isTauriRuntime()) {
      get().pushToast(
        "info",
        "Simulated Steam launch (steam://rungameid/2116120).",
      );
      return;
    }
    set({ launchingGame: true, lastError: null });
    try {
      const result = await tauriApi.launchGame();
      get().pushToast(result.simulated ? "info" : "success", result.message);
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ launchingGame: false });
    }
  },

  dismissLaunchPreflight: () => set({ launchPreflight: null }),

  checkAppUpdate: async () => {
    if (!isTauriRuntime()) {
      set({
        updateCheckResult: {
          status: "unconfigured",
          current_version: get().appVersion ?? "0.1.0",
          reason:
            "Auto-updater checks are only available inside the Tauri desktop app.",
        },
      });
      return;
    }

    set({ checkingAppUpdate: true, lastError: null });
    try {
      const result = await tauriApi.checkAppUpdate();
      set({
        updateCheckResult: result,
        appVersion: result.current_version,
      });
      if (result.status === "update_available") {
        get().pushToast(
          "info",
          `Red River Sync v${result.version} is available.`,
        );
      } else if (result.status === "up_to_date") {
        get().pushToast(
          "success",
          `Red River Sync v${result.current_version} is up to date.`,
        );
      } else {
        get().pushToast("info", result.reason);
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ checkingAppUpdate: false });
    }
  },

  downloadAndInstallUpdate: async () => {
    if (!isTauriRuntime()) return;
    set({ installingAppUpdate: true, lastError: null });
    try {
      await tauriApi.downloadAndInstallUpdate();
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ installingAppUpdate: false });
    }
  },

  clearArchiveCache: async () => {
    if (!isTauriRuntime() || get().vanillaMode) return;
    set({
      clearingArchiveCache: true,
      busyAction: "Clearing download cache...",
      lastError: null,
    });
    try {
      const report = await tauriApi.clearArchiveCache();
      if (report.removed_files > 0) {
        get().pushToast(
          "success",
          `Cleared ${report.removed_files} cached archive${report.removed_files === 1 ? "" : "s"} (${formatBytes(report.freed_bytes)} freed).`,
        );
      } else {
        get().pushToast("info", "Download cache is already empty.");
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ clearingArchiveCache: false, busyAction: null });
    }
  },

  resetModTracking: async () => {
    if (!isTauriRuntime() || get().vanillaMode) return;
    set({
      resettingModTracking: true,
      busyAction: "Resetting mod tracking...",
      lastError: null,
    });
    try {
      const report = await tauriApi.resetModTracking();
      if (get().manifest) {
        await get().recomputeDiff();
      } else {
        set({ installedMods: {}, locallyDisabledMods: [], syncReport: null });
      }
      await Promise.all([
        get().refreshDirectoryStatus(),
        get().refreshModsTxt(false),
      ]);
      if (report.removed_ledger || report.removed_staged_files > 0) {
        get().pushToast(
          "success",
          `Reset mod tracking (${report.removed_staged_files} staged file${report.removed_staged_files === 1 ? "" : "s"} removed). Settings and backups were preserved.`,
        );
      } else {
        get().pushToast("info", "Mod tracking is already clear.");
      }
    } catch (err) {
      const msg = errorMessage(err);
      set({ lastError: msg });
      get().pushToast("error", msg);
    } finally {
      set({ resettingModTracking: false, busyAction: null });
    }
  },
  };
});
