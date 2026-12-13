import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";

import {
  DOWNLOADS_WATCHER_EVENT,
  MOD_UPDATE_PROGRESS_EVENT,
  NXM_LINK_RECEIVED_EVENT,
  type AdoptModsReport,
  type AppSettings,
  type AppUpdateCheckResult,
  type ApplyModUpdateOutcome,
  type ArchiveInspection,
  type CleanDisabledModsReport,
  type ClearArchiveCacheReport,
  type ConfigSyncReport,
  type CuratorDraft,
  type CuratorUpdateReport,
  type DirectoryStatus,
  type DotnetRuntimeStatus,
  type DownloadsWatcherEvent,
  type DownloadsWatcherStatus,
  type ExistingModsScanReport,
  type ExportSquadPackReport,
  type ExportSquadPackRequest,
  type GameInstall,
  type IntakeResult,
  type KnownDirectoryTarget,
  type LaunchGameResult,
  type LaunchPreflightReport,
  type LocalArchiveIntakeReport,
  type LocalModToggleReport,
  type MergeRunReport,
  type ModEntry,
  type ModUpdateProgress,
  type ModsTxtSnapshot,
  type NexusModLookupResult,
  type NexusUserValidation,
  type NxmLink,
  type NxmProtocolStatus,
  type NxmRegistrationResult,
  type PlatformInfo,
  type PublishSquadPackReport,
  type PublishSquadPackRequest,
  type QuarantineReport,
  type RecentDownloadFile,
  type ResetModTrackingReport,
  type SquadPackManifest,
  type SquadPackSyncSnapshot,
  type Ue4ssSyncResult,
  type VanillaReport,
} from "../types";

export const NEXUS_API_KEYS_URL =
  "https://www.nexusmods.com/users/myaccount?tab=api";

export function nexusFilePageUrl(
  gameDomain: string,
  modId: number,
  fileId: number,
): string {
  return `https://www.nexusmods.com/${gameDomain}/mods/${modId}?tab=files&file_id=${fileId}`;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export const tauriApi = {
  getPlatformInfo(): Promise<PlatformInfo> {
    return invoke<PlatformInfo>("get_platform_info");
  },

  loadSettings(): Promise<AppSettings> {
    return invoke<AppSettings>("load_settings");
  },

  saveSettings(settings: AppSettings): Promise<AppSettings> {
    return invoke<AppSettings>("save_settings", { settings });
  },

  detectGameInstall(
    overridePath?: string | null,
    forceAuto?: boolean,
  ): Promise<GameInstall> {
    return invoke<GameInstall>("detect_game_install", {
      overridePath: overridePath ?? null,
      forceAuto: forceAuto ?? false,
    });
  },

  scanUnmanagedFiles(): Promise<string[]> {
    return invoke<string[]>("scan_unmanaged_files");
  },

  scanExistingMods(
    manifest: SquadPackManifest,
  ): Promise<ExistingModsScanReport> {
    return invoke<ExistingModsScanReport>("scan_existing_mods", { manifest });
  },

  adoptExistingMods(
    manifest: SquadPackManifest,
    modIds: string[],
  ): Promise<AdoptModsReport> {
    return invoke<AdoptModsReport>("adopt_existing_mods", {
      manifest,
      modIds,
    });
  },

  quarantinePreExistingFiles(relPaths?: string[]): Promise<QuarantineReport> {
    return invoke<QuarantineReport>("quarantine_pre_existing_files", {
      relPaths: relPaths ?? null,
    });
  },

  getDirectoryStatus(): Promise<DirectoryStatus> {
    return invoke<DirectoryStatus>("get_directory_status");
  },

  openKnownDirectory(target: KnownDirectoryTarget): Promise<void> {
    return invoke<void>("open_known_directory", { target });
  },

  restoreQuarantinedFiles(): Promise<QuarantineReport> {
    return invoke<QuarantineReport>("restore_quarantined_files");
  },

  fetchSquadPack(): Promise<SquadPackSyncSnapshot> {
    return invoke<SquadPackSyncSnapshot>("fetch_squad_pack");
  },

  seedDevSandbox(): Promise<SquadPackSyncSnapshot> {
    return invoke<SquadPackSyncSnapshot>("seed_dev_sandbox");
  },

  computeSyncDiff(manifest: SquadPackManifest): Promise<SquadPackSyncSnapshot> {
    return invoke<SquadPackSyncSnapshot>("compute_sync_diff", { manifest });
  },

  syncConfigs(manifest: SquadPackManifest): Promise<ConfigSyncReport> {
    return invoke<ConfigSyncReport>("sync_configs", { manifest });
  },

  syncUe4ss(manifest: SquadPackManifest): Promise<Ue4ssSyncResult> {
    return invoke<Ue4ssSyncResult>("sync_ue4ss", { manifest });
  },

  getDefaultDownloadsDir(): Promise<string | null> {
    return invoke<string | null>("get_default_downloads_dir");
  },

  ingestExistingLocalArchives(
    manifest: SquadPackManifest,
    queuedModIds: string[],
  ): Promise<LocalArchiveIntakeReport> {
    return invoke<LocalArchiveIntakeReport>("ingest_existing_local_archives", {
      manifest,
      queuedModIds,
    });
  },

  startDownloadsWatcher(
    manifest: SquadPackManifest,
    queuedModIds: string[],
  ): Promise<DownloadsWatcherStatus> {
    return invoke<DownloadsWatcherStatus>("start_downloads_watcher", {
      manifest,
      queuedModIds,
    });
  },

  untrackDownloadsWatcherMod(modId: string): Promise<void> {
    return invoke<void>("untrack_downloads_watcher_mod", { modId });
  },

  stopDownloadsWatcher(): Promise<void> {
    return invoke<void>("stop_downloads_watcher");
  },

  ingestArchiveFile(
    archivePath: string,
    manifest: SquadPackManifest,
  ): Promise<IntakeResult> {
    return invoke<IntakeResult>("ingest_archive_file", {
      archivePath,
      manifest,
    });
  },

  ingestNxmLink(
    link: NxmLink,
    manifest: SquadPackManifest,
  ): Promise<IntakeResult> {
    return invoke<IntakeResult>("ingest_nxm_link", { link, manifest });
  },

  simulateNxmLink(rawUrl: string): Promise<NxmLink> {
    return invoke<NxmLink>("simulate_nxm_link", { rawUrl });
  },

  takePendingNxmLinks(): Promise<NxmLink[]> {
    return invoke<NxmLink[]>("take_pending_nxm_links");
  },

  verifyNexusApiKey(apiKey: string): Promise<NexusUserValidation> {
    return invoke<NexusUserValidation>("verify_nexus_api_key", { apiKey });
  },

  getNxmHandlerStatus(): Promise<NxmProtocolStatus> {
    return invoke<NxmProtocolStatus>("get_nxm_handler_status");
  },

  registerNxmHandler(): Promise<NxmRegistrationResult> {
    return invoke<NxmRegistrationResult>("register_nxm_handler");
  },

  unregisterNxmHandler(): Promise<NxmRegistrationResult> {
    return invoke<NxmRegistrationResult>("unregister_nxm_handler");
  },

  checkDotnetRuntime(): Promise<DotnetRuntimeStatus> {
    return invoke<DotnetRuntimeStatus>("check_dotnet_runtime");
  },

  runMerger(manifest: SquadPackManifest): Promise<MergeRunReport> {
    return invoke<MergeRunReport>("run_merger", { manifest });
  },

  readModsTxt(): Promise<ModsTxtSnapshot> {
    return invoke<ModsTxtSnapshot>("read_mods_txt");
  },

  getVanillaMode(): Promise<boolean> {
    return invoke<boolean>("get_vanilla_mode");
  },

  setVanillaMode(enabled: boolean): Promise<VanillaReport> {
    return invoke<VanillaReport>("set_vanilla_mode", { enabled });
  },

  setLocalModEnabled(
    manifest: SquadPackManifest,
    modId: string,
    enabled: boolean,
  ): Promise<LocalModToggleReport> {
    return invoke<LocalModToggleReport>("set_local_mod_enabled", {
      manifest,
      modId,
      enabled,
    });
  },

  cleanupDisabledMods(
    manifest: SquadPackManifest,
  ): Promise<CleanDisabledModsReport> {
    return invoke<CleanDisabledModsReport>("cleanup_disabled_mods", {
      manifest,
    });
  },

  clearArchiveCache(): Promise<ClearArchiveCacheReport> {
    return invoke<ClearArchiveCacheReport>("clear_archive_cache");
  },

  resetModTracking(): Promise<ResetModTrackingReport> {
    return invoke<ResetModTrackingReport>("reset_mod_tracking");
  },

  openExternalUrl(url: string): Promise<void> {
    return invoke<void>("open_external_url", { url });
  },

  checkCuratorUpdates(
    manifest: SquadPackManifest,
  ): Promise<CuratorUpdateReport> {
    return invoke<CuratorUpdateReport>("check_curator_updates", { manifest });
  },

  loadCuratorDraft(): Promise<CuratorDraft | null> {
    return invoke<CuratorDraft | null>("load_curator_draft");
  },

  saveCuratorDraft(draft: CuratorDraft): Promise<CuratorDraft> {
    return invoke<CuratorDraft>("save_curator_draft", { draft });
  },

  discardCuratorDraft(): Promise<void> {
    return invoke<void>("discard_curator_draft");
  },

  listRecentDownloads(limit?: number): Promise<RecentDownloadFile[]> {
    return invoke<RecentDownloadFile[]>("list_recent_downloads", {
      limit: limit ?? null,
    });
  },

  applyCuratorModUpdate(
    draft: CuratorDraft,
    modId: string,
    targetFileId: number,
    targetVersion: string,
    archivePath: string,
  ): Promise<ApplyModUpdateOutcome> {
    return invoke<ApplyModUpdateOutcome>("apply_curator_mod_update", {
      draft,
      modId,
      targetFileId,
      targetVersion,
      archivePath,
    });
  },

  fetchNexusModInfo(
    gameDomain: string,
    modId: number,
  ): Promise<NexusModLookupResult> {
    return invoke<NexusModLookupResult>("fetch_nexus_mod_info", {
      gameDomain,
      modId,
    });
  },

  inspectModArchive(archivePath: string): Promise<ArchiveInspection> {
    return invoke<ArchiveInspection>("inspect_mod_archive", { archivePath });
  },

  addModToCuratorDraft(
    draft: CuratorDraft,
    entry: ModEntry,
    archivePath: string,
  ): Promise<ApplyModUpdateOutcome> {
    return invoke<ApplyModUpdateOutcome>("add_mod_to_curator_draft", {
      draft,
      entry,
      archivePath,
    });
  },

  removeAddedModFromCuratorDraft(
    draft: CuratorDraft,
    modId: string,
  ): Promise<CuratorDraft> {
    return invoke<CuratorDraft>("remove_added_mod_from_curator_draft", {
      draft,
      modId,
    });
  },

  exportSquadPack(
    manifest: SquadPackManifest,
    request: ExportSquadPackRequest,
  ): Promise<ExportSquadPackReport> {
    return invoke<ExportSquadPackReport>("export_squad_pack", {
      manifest,
      request,
    });
  },

  publishSquadPackToGitHub(
    manifest: SquadPackManifest,
    request: PublishSquadPackRequest,
  ): Promise<PublishSquadPackReport> {
    return invoke<PublishSquadPackReport>("publish_squad_pack_to_github", {
      manifest,
      request,
    });
  },

  checkLaunchPreflight(
    manifest: SquadPackManifest | null,
  ): Promise<LaunchPreflightReport> {
    return invoke<LaunchPreflightReport>("check_launch_preflight", {
      manifest,
    });
  },

  launchGame(): Promise<LaunchGameResult> {
    return invoke<LaunchGameResult>("launch_game");
  },

  getAppVersion(): Promise<string> {
    return invoke<string>("get_app_version");
  },

  checkAppUpdate(): Promise<AppUpdateCheckResult> {
    return invoke<AppUpdateCheckResult>("check_app_update");
  },

  downloadAndInstallUpdate(): Promise<void> {
    return invoke<void>("download_and_install_update");
  },

  onNxmLinkReceived(handler: (link: NxmLink) => void): Promise<UnlistenFn> {
    return listen<NxmLink>(NXM_LINK_RECEIVED_EVENT, (event) => {
      handler(event.payload);
    });
  },

  onModUpdateProgress(
    handler: (progress: ModUpdateProgress) => void,
  ): Promise<UnlistenFn> {
    return listen<ModUpdateProgress>(MOD_UPDATE_PROGRESS_EVENT, (event) => {
      handler(event.payload);
    });
  },

  onDownloadsWatcherEvent(
    handler: (event: DownloadsWatcherEvent) => void,
  ): Promise<UnlistenFn> {
    return listen<DownloadsWatcherEvent>(DOWNLOADS_WATCHER_EVENT, (event) => {
      handler(event.payload);
    });
  },

  onDragDropEvent(
    handler: (payload: { type: string; paths?: string[] }) => void,
  ): Promise<UnlistenFn> {
    return getCurrentWebview().onDragDropEvent((event) => {
      handler(event.payload as { type: string; paths?: string[] });
    });
  },
};
