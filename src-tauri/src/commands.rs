use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State, Url};

use crate::adopt::{
    adopt_existing_mods as run_adopt_existing_mods, scan_existing_mods as run_scan_existing_mods,
    AdoptModsReport, ExistingModsScanReport,
};
use crate::curator::{
    check_squad_pack_updates, export_squad_pack_with_ledger as run_export_squad_pack_with_ledger,
    prepare_squad_pack_export, select_candidate_files, CuratorUpdateReport, ExportSquadPackReport,
    ExportSquadPackRequest, PrepareSquadPackRequest,
};
use crate::curator_apply::{
    add_mod_to_curator_draft as run_add_mod_to_curator_draft,
    apply_curator_mod_update as run_apply_curator_mod_update,
    inspect_mod_archive as run_inspect_mod_archive, list_recent_downloads_in_dir,
    remove_added_mod_from_curator_draft as run_remove_added_mod_from_curator_draft,
    ApplyModUpdateOutcome, ArchiveInspection, CuratorApplyError, RecentDownloadFile,
};
use crate::curator_draft::CuratorDraft;
use crate::deploy::{
    deploy_synced_config, migrate_legacy_paks_mods_to_paks_dir, ConfigDeployOutcome, DeployError,
};
use crate::diff::{diff_against_game_install, SyncReport};
use crate::downloader::ReqwestDownloadTransport;
use crate::downloads_watcher::{
    resolve_downloads_dir, start_downloads_watcher as run_start_downloads_watcher,
    DownloadsWatcherHandle, DownloadsWatcherParams, DownloadsWatcherStatus, WatcherConfig,
};
use crate::github::{
    parse_github_repo_target, publish_prepared_squad_pack_with_transport, GitHubFetcher,
    PublishError, PublishSquadPackReport, PublishSquadPackRequest, ReqwestTransport,
};
use crate::intake::{
    download_and_deploy_mod, ingest_dropped_archive_with_progress,
    ingest_existing_local_archives as run_ingest_existing_local_archives, IntakeResult,
    LocalArchiveIntakeReport,
};
use crate::launch::{
    evaluate_launch_preflight, launch_game as platform_launch_game, LaunchGameResult,
    LaunchPreflightReport,
};
use crate::layout::AppDataLayout;
use crate::ledger::{
    clear_archive_cache_in_layout, normalize_rel_path, reconcile_ledger_with_disk,
    reset_mod_tracking_in_layout, with_locked_ledger, with_locked_ledger_if_changed,
    ClearArchiveCacheReport, DeployedMod, DeploymentLedger, LedgerError, ResetModTrackingReport,
};
use crate::manifest::{ModEntry, SquadPackManifest};
use crate::merger::{
    compute_merge_fingerprint_excluding, default_dotnet_detector, default_merger_exe_fallback,
    default_merger_runner, run_irr_mod_merger, DotnetRuntimeStatus, MergeRunReport,
};
use crate::mod_toggle::{
    cleanup_disabled_mods as run_cleanup_disabled_mods,
    set_local_mod_enabled as run_set_local_mod_enabled, CleanDisabledModsReport,
    LocalModToggleReport,
};
use crate::mods_txt::{discover_ue4ss_mods, Ue4ssDiscoveredMod};
use crate::nexus::{NexusClient, NexusModFile, NexusModInfo, NexusRateLimits, NexusUserValidation};
use crate::nxm::NxmLink;
use crate::nxm_registry::{
    platform_nxm_registrar, InMemoryNxmRegistryStore, NxmProtocolStatus, NxmRegistrationState,
};
use crate::platform::macos::{
    dev_sandbox_pack_dir, seed_dev_sandbox as run_seed_dev_sandbox, DEV_SANDBOX_PACK_URL,
};
use crate::platform::{
    current_platform, open_directory as platform_open_directory,
    open_external_url as platform_open_url, GameInstall,
};
use crate::quarantine::{
    detect_unmanaged_files, list_quarantined_files, quarantine_selected_unmanaged_files,
    quarantine_unmanaged_files, restore_quarantined_files as run_restore_quarantined_files,
    QuarantineReport,
};
use crate::settings::AppSettings;
use crate::ue4ss_sync::{
    ensure_ue4ss_sync_allowed, sync_ue4ss as run_sync_ue4ss, Ue4ssSyncResult,
};
use crate::vanilla::{disable_vanilla_mode, enable_vanilla_mode, VanillaReport};

#[derive(Debug, Default)]
pub struct DevNxmRegistryState(pub InMemoryNxmRegistryStore);

#[derive(Debug, Default)]
pub struct DownloadsWatcherState(pub Mutex<Option<DownloadsWatcherHandle>>);

impl DownloadsWatcherState {
    pub fn stop_current(&self) -> Result<(), String> {
        let handle = self
            .0
            .lock()
            .map_err(|_| "Downloads watcher state lock poisoned".to_string())?
            .take();
        if let Some(handle) = handle {
            handle.stop();
        }
        Ok(())
    }

    pub fn replace(&self, handle: DownloadsWatcherHandle) -> Result<(), String> {
        let mut guard = self
            .0
            .lock()
            .map_err(|_| "Downloads watcher state lock poisoned".to_string())?;
        let previous = guard.replace(handle);
        drop(guard);
        if let Some(prev) = previous {
            prev.stop();
        }
        Ok(())
    }

    pub fn untrack_mod(&self, mod_id: &str) -> Result<(), String> {
        let guard = self
            .0
            .lock()
            .map_err(|_| "Downloads watcher state lock poisoned".to_string())?;
        if let Some(handle) = guard.as_ref() {
            handle.untrack_mod(mod_id);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformInfo {
    pub os: String,
    pub is_mock_sandbox: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SquadPackSyncSnapshot {
    pub manifest: SquadPackManifest,
    pub report: SyncReport,
    pub installed_mods: BTreeMap<String, DeployedMod>,
    #[serde(default)]
    pub locally_disabled_mods: Vec<String>,
    pub expected_merge_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigSyncReport {
    pub synced_paths: Vec<String>,
    pub skipped_paths: Vec<String>,
    pub report: SyncReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NxmRegistrationResult {
    pub registration: NxmRegistrationState,
    pub status: NxmProtocolStatus,
}

pub type ModsTxtEntry = Ue4ssDiscoveredMod;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModsTxtSnapshot {
    pub path: String,
    pub entries: Vec<ModsTxtEntry>,
}

struct CommandContext {
    layout: AppDataLayout,
    settings: AppSettings,
    install: GameInstall,
}

pub fn app_data_layout(app: &AppHandle) -> Result<AppDataLayout, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("failed to resolve app data directory: {err}"))?;
    Ok(AppDataLayout::new(dir))
}

pub fn current_exe_path_string() -> Result<String, String> {
    let exe = std::env::current_exe()
        .map_err(|err| format!("failed to resolve current executable path: {err}"))?;
    Ok(exe.to_string_lossy().into_owned())
}

pub fn resolve_install_for_settings(settings: &AppSettings) -> Result<GameInstall, String> {
    let platform = current_platform();
    if let Some(ref override_path) = settings.game_path_override {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return platform
                .resolve_game_install(Path::new(trimmed))
                .map_err(|err| err.to_string());
        }
    }
    platform.discover_game().map_err(|err| err.to_string())
}

fn load_command_context(app: &AppHandle) -> Result<CommandContext, String> {
    let layout = app_data_layout(app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let install = resolve_install_for_settings(&settings)?;
    Ok(CommandContext {
        layout,
        settings,
        install,
    })
}

pub fn build_sync_snapshot(
    manifest: SquadPackManifest,
    ledger: &DeploymentLedger,
    install: &GameInstall,
) -> Result<SquadPackSyncSnapshot, String> {
    let expected_merge_fingerprint =
        compute_merge_fingerprint_excluding(&manifest, &ledger.locally_disabled_mods);
    let report = diff_against_game_install(
        &manifest,
        ledger,
        install,
        expected_merge_fingerprint.as_deref(),
    )
    .map_err(|err| err.to_string())?;

    Ok(SquadPackSyncSnapshot {
        manifest,
        report,
        installed_mods: ledger.mods.clone(),
        locally_disabled_mods: ledger.locally_disabled_mods.iter().cloned().collect(),
        expected_merge_fingerprint,
    })
}

enum PrepareLedgerError {
    Ledger(LedgerError),
    Deploy(DeployError),
}

impl From<LedgerError> for PrepareLedgerError {
    fn from(err: LedgerError) -> Self {
        Self::Ledger(err)
    }
}

impl From<DeployError> for PrepareLedgerError {
    fn from(err: DeployError) -> Self {
        Self::Deploy(err)
    }
}

impl std::fmt::Display for PrepareLedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ledger(err) => write!(f, "{err}"),
            Self::Deploy(err) => write!(f, "{err}"),
        }
    }
}

/// Loads the **Deployment Ledger** under the process-wide ledger I/O lock, runs any
/// automatic pre-diff maintenance (legacy `Content/Paks/~mods/` → `Content/Paks/`
/// migration and disk reconciliation when **Vanilla Mode** is off), and persists
/// `ledger.json` only when state actually changed.
pub fn load_and_prepare_ledger(
    install: &GameInstall,
    layout: &AppDataLayout,
    manifest: Option<&SquadPackManifest>,
) -> Result<DeploymentLedger, String> {
    with_locked_ledger_if_changed(&layout.ledger_path(), |ledger| {
        let migration = migrate_legacy_paks_mods_to_paks_dir(install, ledger)?;
        let reconcile = reconcile_ledger_with_disk(install, manifest, ledger);
        let changed = migration.changed() || reconcile.changed();
        Ok::<_, PrepareLedgerError>((ledger.clone(), changed))
    })
    .map_err(|err| err.to_string())
}

pub fn validate_external_url(raw_url: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|err| format!("invalid URL: {err}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(format!("unsupported external URL scheme: '{other}'")),
    }
}

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        is_mock_sandbox: !cfg!(windows),
    }
}

#[tauri::command]
pub fn load_settings(app: AppHandle) -> Result<AppSettings, String> {
    let layout = app_data_layout(&app)?;
    AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: AppSettings) -> Result<AppSettings, String> {
    let layout = app_data_layout(&app)?;
    let normalized = settings.normalized();
    normalized
        .save_atomic(&layout.settings_path())
        .map_err(|err| err.to_string())?;
    Ok(normalized)
}

#[tauri::command]
pub fn detect_game_install(
    app: AppHandle,
    override_path: Option<String>,
    force_auto: Option<bool>,
) -> Result<GameInstall, String> {
    let platform = current_platform();
    if force_auto.unwrap_or(false) {
        return platform.discover_game().map_err(|err| err.to_string());
    }
    if let Some(raw) = override_path {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return platform
                .resolve_game_install(Path::new(trimmed))
                .map_err(|err| err.to_string());
        }
    }

    let layout = app_data_layout(&app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    resolve_install_for_settings(&settings)
}

#[tauri::command]
pub fn scan_unmanaged_files(app: AppHandle) -> Result<Vec<String>, String> {
    let ctx = load_command_context(&app)?;
    let ledger =
        DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;

    let unmanaged = detect_unmanaged_files(&ctx.install, &ledger).map_err(|err| err.to_string())?;
    Ok(unmanaged.into_iter().map(normalize_rel_path).collect())
}

#[tauri::command]
pub async fn scan_existing_mods(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<ExistingModsScanReport, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        let ledger = load_and_prepare_ledger(&ctx.install, &ctx.layout, Some(&manifest))?;
        run_scan_existing_mods(&manifest, &ctx.install, &ledger).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("existing mod scan task failed: {err}"))?
}

#[tauri::command]
pub async fn adopt_existing_mods(
    app: AppHandle,
    manifest: SquadPackManifest,
    mod_ids: Vec<String>,
) -> Result<AdoptModsReport, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        let mut ledger =
            DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
        let report =
            run_adopt_existing_mods(&manifest, &mod_ids, &ctx.install, &ctx.layout, &mut ledger)
                .map_err(|err| err.to_string())?;
        ledger
            .save_atomic(&ctx.layout.ledger_path())
            .map_err(|err| err.to_string())?;
        Ok(report)
    })
    .await
    .map_err(|err| format!("adopt existing mods task failed: {err}"))?
}

#[tauri::command]
pub fn quarantine_pre_existing_files(
    app: AppHandle,
    rel_paths: Option<Vec<String>>,
) -> Result<QuarantineReport, String> {
    let ctx = load_command_context(&app)?;
    let ledger =
        DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
    let backup_dir = ctx.layout.pre_existing_backup_dir();

    match rel_paths {
        Some(paths) => quarantine_selected_unmanaged_files(&ctx.install, &ledger, &paths, &backup_dir),
        None => quarantine_unmanaged_files(&ctx.install, &ledger, &backup_dir),
    }
    .map_err(|err| err.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryStatus {
    pub game_root: Option<String>,
    pub game_root_exists: bool,
    pub paks_dir: Option<String>,
    pub paks_dir_exists: bool,
    pub mods_dir: Option<String>,
    pub mods_dir_exists: bool,
    pub ue4ss_mods_dir: Option<String>,
    pub ue4ss_mods_dir_exists: bool,
    pub quarantine_dir: String,
    pub quarantine_dir_exists: bool,
    pub quarantined_files: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownDirectoryTarget {
    GameRoot,
    Paks,
    PaksMods,
    Ue4ssMods,
    Quarantine,
}

#[tauri::command]
pub fn get_directory_status(app: AppHandle) -> Result<DirectoryStatus, String> {
    let layout = app_data_layout(&app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let install = resolve_install_for_settings(&settings).ok();

    let quarantine_dir = layout.pre_existing_backup_dir();
    let quarantine_dir_exists = quarantine_dir.is_dir();
    let quarantined_files = list_quarantined_files(&quarantine_dir)
        .map_err(|err| err.to_string())?
        .into_iter()
        .map(normalize_rel_path)
        .collect();

    if let Some(install) = install {
        let ue4ss_mods = install.ue4ss_dir.join("Mods");
        Ok(DirectoryStatus {
            game_root_exists: install.game_root.is_dir(),
            game_root: Some(install.game_root.to_string_lossy().into_owned()),
            paks_dir_exists: install.paks_dir.is_dir(),
            paks_dir: Some(install.paks_dir.to_string_lossy().into_owned()),
            mods_dir_exists: install.mods_dir.is_dir(),
            mods_dir: Some(install.mods_dir.to_string_lossy().into_owned()),
            ue4ss_mods_dir_exists: ue4ss_mods.is_dir(),
            ue4ss_mods_dir: Some(ue4ss_mods.to_string_lossy().into_owned()),
            quarantine_dir: quarantine_dir.to_string_lossy().into_owned(),
            quarantine_dir_exists,
            quarantined_files,
        })
    } else {
        Ok(DirectoryStatus {
            game_root: None,
            game_root_exists: false,
            paks_dir: None,
            paks_dir_exists: false,
            mods_dir: None,
            mods_dir_exists: false,
            ue4ss_mods_dir: None,
            ue4ss_mods_dir_exists: false,
            quarantine_dir: quarantine_dir.to_string_lossy().into_owned(),
            quarantine_dir_exists,
            quarantined_files,
        })
    }
}

pub fn resolve_known_directory_path(
    target: KnownDirectoryTarget,
    install: &GameInstall,
    layout: &AppDataLayout,
) -> Result<PathBuf, String> {
    match target {
        KnownDirectoryTarget::Quarantine => {
            let dir = layout.pre_existing_backup_dir();
            if !dir.is_dir() {
                fs::create_dir_all(&dir)
                    .map_err(|err| format!("failed to create quarantine directory: {err}"))?;
            }
            Ok(dir)
        }
        KnownDirectoryTarget::GameRoot => Ok(install.game_root.clone()),
        KnownDirectoryTarget::Paks | KnownDirectoryTarget::PaksMods => Ok(install.paks_dir.clone()),
        KnownDirectoryTarget::Ue4ssMods => Ok(install.ue4ss_dir.join("Mods")),
    }
}

#[tauri::command]
pub fn open_known_directory(app: AppHandle, target: KnownDirectoryTarget) -> Result<(), String> {
    let layout = app_data_layout(&app)?;
    let path = match target {
        KnownDirectoryTarget::Quarantine => {
            let dir = layout.pre_existing_backup_dir();
            if !dir.is_dir() {
                fs::create_dir_all(&dir)
                    .map_err(|err| format!("failed to create quarantine directory: {err}"))?;
            }
            dir
        }
        _ => {
            let settings =
                AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
            let install = resolve_install_for_settings(&settings)?;
            resolve_known_directory_path(target, &install, &layout)?
        }
    };

    platform_open_directory(&path).map_err(|err| format!("failed to open directory: {err}"))
}

#[tauri::command]
pub fn restore_quarantined_files(app: AppHandle) -> Result<QuarantineReport, String> {
    let ctx = load_command_context(&app)?;
    run_restore_quarantined_files(&ctx.install, &ctx.layout.pre_existing_backup_dir())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn fetch_squad_pack(app: AppHandle) -> Result<SquadPackSyncSnapshot, String> {
    let ctx = load_command_context(&app)?;
    let repo_url = ctx
        .settings
        .squad_pack_url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| "Squad Pack GitHub URL is not configured in Settings.".to_string())?;

    let manifest = if repo_url.trim() == DEV_SANDBOX_PACK_URL {
        if cfg!(windows) {
            return Err("Dev sandbox Squad Pack is only available in the macOS mock sandbox.".into());
        }
        let manifest_path = dev_sandbox_pack_dir().join("manifest.json");
        if manifest_path.is_file() {
            let raw = fs::read_to_string(&manifest_path)
                .map_err(|err| format!("failed to read dev sandbox manifest: {err}"))?;
            SquadPackManifest::parse_and_validate(&raw).map_err(|err| err.to_string())?
        } else {
            run_seed_dev_sandbox(&ctx.install, &ctx.layout)?
        }
    } else {
        let fetcher = GitHubFetcher::new(&repo_url, ctx.settings.github_pat.clone())
            .map_err(|err| err.to_string())?;
        fetcher.fetch_manifest().await.map_err(|err| err.to_string())?
    };

    let ledger = load_and_prepare_ledger(&ctx.install, &ctx.layout, Some(&manifest))?;
    build_sync_snapshot(manifest, &ledger, &ctx.install)
}

#[tauri::command]
pub async fn seed_dev_sandbox(app: AppHandle) -> Result<SquadPackSyncSnapshot, String> {
    if cfg!(windows) {
        return Err("Dev sandbox seeding is only available in the macOS mock sandbox.".into());
    }
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        let manifest = run_seed_dev_sandbox(&ctx.install, &ctx.layout)?;
        let mut settings = ctx.settings;
        settings.squad_pack_url = Some(DEV_SANDBOX_PACK_URL.to_string());
        settings.curator_mode = true;
        settings
            .save_atomic(&ctx.layout.settings_path())
            .map_err(|err| err.to_string())?;

        let ledger =
            DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
        build_sync_snapshot(manifest, &ledger, &ctx.install)
    })
    .await
    .map_err(|err| format!("dev sandbox seed task failed: {err}"))?
}

#[tauri::command]
pub fn compute_sync_diff(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<SquadPackSyncSnapshot, String> {
    let ctx = load_command_context(&app)?;
    let ledger = load_and_prepare_ledger(&ctx.install, &ctx.layout, Some(&manifest))?;
    build_sync_snapshot(manifest, &ledger, &ctx.install)
}

#[tauri::command]
pub async fn sync_configs(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<ConfigSyncReport, String> {
    let ctx = load_command_context(&app)?;
    let repo_url = ctx
        .settings
        .squad_pack_url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| "Squad Pack GitHub URL is not configured in Settings.".to_string())?;

    let mut ledger =
        DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
    if ledger.vanilla_mode {
        return Err("Cannot sync configs while Vanilla Mode is active.".to_string());
    }

    let is_dev_sandbox_pack = !cfg!(windows) && repo_url.trim() == DEV_SANDBOX_PACK_URL;
    let fetcher = if is_dev_sandbox_pack {
        None
    } else {
        Some(
            GitHubFetcher::new(&repo_url, ctx.settings.github_pat.clone())
                .map_err(|err| err.to_string())?,
        )
    };
    let sandbox_pack_dir = dev_sandbox_pack_dir();
    let staged_configs_dir = ctx.layout.staged_root().join("_configs");

    let mut synced_paths = Vec::new();
    let mut skipped_paths = Vec::new();

    for mod_entry in manifest.mods.iter().filter(|m| m.enabled) {
        if ledger.locally_disabled_mods.contains(&mod_entry.id) {
            continue;
        }
        for cfg in &mod_entry.configs {
            let bytes = if let Some(ref fetcher) = fetcher {
                fetcher
                    .fetch_synced_config(cfg)
                    .await
                    .map_err(|err| err.to_string())?
            } else {
                let norm_repo = normalize_rel_path(&cfg.repo_path);
                let local_cfg = sandbox_pack_dir.join(&norm_repo);
                fs::read(&local_cfg).map_err(|err| {
                    format!("failed to read sandbox synced config '{norm_repo}': {err}")
                })?
            };

            let staged_cfg_path = staged_configs_dir
                .join(&mod_entry.id)
                .join(normalize_rel_path(&cfg.target_rel_path));
            if let Some(parent) = staged_cfg_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("failed to prepare staged config directory: {err}"))?;
            }
            fs::write(&staged_cfg_path, &bytes)
                .map_err(|err| format!("failed to write staged synced config: {err}"))?;

            let outcome = deploy_synced_config(
                &ctx.install,
                &ctx.layout,
                &staged_cfg_path,
                Path::new(&cfg.target_rel_path),
                cfg.policy,
                &mod_entry.id,
                &mut ledger,
            )
            .map_err(|err| err.to_string())?;

            let norm_target = normalize_rel_path(&cfg.target_rel_path);
            match outcome {
                ConfigDeployOutcome::Written | ConfigDeployOutcome::Overwritten { .. } => {
                    synced_paths.push(norm_target);
                }
                ConfigDeployOutcome::Unchanged | ConfigDeployOutcome::SkippedExisting => {
                    skipped_paths.push(norm_target);
                }
            }
        }
    }

    ledger
        .save_atomic(&ctx.layout.ledger_path())
        .map_err(|err| err.to_string())?;

    let expected_fp = compute_merge_fingerprint_excluding(&manifest, &ledger.locally_disabled_mods);
    let report =
        diff_against_game_install(&manifest, &ledger, &ctx.install, expected_fp.as_deref())
            .map_err(|err| err.to_string())?;

    Ok(ConfigSyncReport {
        synced_paths,
        skipped_paths,
        report,
    })
}

#[tauri::command]
pub async fn sync_ue4ss(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<Ue4ssSyncResult, String> {
    let ctx = load_command_context(&app)?;

    // Refuse immediately on U3 compatibility conflicts or Vanilla Mode before
    // fetching settings_override or starting any network request.
    let initial_ledger =
        DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
    ensure_ue4ss_sync_allowed(&manifest, &initial_ledger).map_err(|err| err.to_string())?;

    let settings_override_bytes = if let Some(ref repo_path) = manifest.ue4ss.settings_override {
        let repo_url = ctx
            .settings
            .squad_pack_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| {
                "Squad Pack GitHub URL is not configured in Settings (needed to fetch ue4ss.settings_override)."
                    .to_string()
            })?;
        let is_dev_sandbox_pack = !cfg!(windows) && repo_url.trim() == DEV_SANDBOX_PACK_URL;
        let bytes = if is_dev_sandbox_pack {
            let norm_repo = normalize_rel_path(repo_path);
            let local_path = dev_sandbox_pack_dir().join(&norm_repo);
            fs::read(&local_path).map_err(|err| {
                format!("failed to read sandbox UE4SS settings override '{norm_repo}': {err}")
            })?
        } else {
            let fetcher = GitHubFetcher::new(&repo_url, ctx.settings.github_pat.clone())
                .map_err(|err| err.to_string())?;
            fetcher
                .fetch_raw_file(repo_path)
                .await
                .map_err(|err| err.to_string())?
        };
        Some(bytes)
    } else {
        None
    };

    let transport = ReqwestDownloadTransport::new().map_err(|err| err.to_string())?;
    run_sync_ue4ss(
        &manifest,
        &ctx.install,
        &ctx.layout,
        &transport,
        settings_override_bytes.as_deref(),
        Arc::new(app),
    )
    .await
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn get_default_downloads_dir(app: AppHandle) -> Option<String> {
    app.path()
        .download_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn ingest_existing_local_archives(
    app: AppHandle,
    manifest: SquadPackManifest,
    queued_mod_ids: Vec<String>,
) -> Result<LocalArchiveIntakeReport, String> {
    let ctx = load_command_context(&app)?;
    let os_downloads = app.path().download_dir().ok();
    let downloads_dir = resolve_downloads_dir(
        ctx.settings.downloads_dir_override.as_deref(),
        os_downloads,
    );

    tokio::task::spawn_blocking(move || {
        run_ingest_existing_local_archives(
            &manifest,
            &queued_mod_ids,
            downloads_dir.as_deref(),
            &ctx.install,
            &ctx.layout,
            &app,
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("local archive scan task failed: {err}"))?
}

#[tauri::command]
pub fn start_downloads_watcher(
    app: AppHandle,
    watcher_state: State<'_, DownloadsWatcherState>,
    manifest: SquadPackManifest,
    queued_mod_ids: Vec<String>,
) -> Result<DownloadsWatcherStatus, String> {
    watcher_state.stop_current()?;

    let ctx = load_command_context(&app)?;
    let os_downloads = app.path().download_dir().ok();
    let Some(watch_dir) =
        resolve_downloads_dir(ctx.settings.downloads_dir_override.as_deref(), os_downloads)
    else {
        return Ok(DownloadsWatcherStatus {
            active: false,
            watched_dir: None,
            error: Some(
                "Could not determine your Downloads folder. Set a Downloads Folder override in Settings or drag-and-drop archives onto the window."
                    .to_string(),
            ),
        });
    };

    let watched_dir_str = watch_dir.to_string_lossy().into_owned();
    let app_arc = Arc::new(app);
    match run_start_downloads_watcher(DownloadsWatcherParams {
        watch_dir,
        manifest,
        queued_mod_ids,
        install: ctx.install,
        layout: ctx.layout,
        config: WatcherConfig::default(),
        event_sink: app_arc.clone(),
        progress_sink: app_arc,
    }) {
        Ok(handle) => {
            watcher_state.replace(handle)?;
            Ok(DownloadsWatcherStatus {
                active: true,
                watched_dir: Some(watched_dir_str),
                error: None,
            })
        }
        Err(err) => Ok(DownloadsWatcherStatus {
            active: false,
            watched_dir: Some(watched_dir_str),
            error: Some(err.to_string()),
        }),
    }
}

#[tauri::command]
pub fn untrack_downloads_watcher_mod(
    watcher_state: State<'_, DownloadsWatcherState>,
    mod_id: String,
) -> Result<(), String> {
    watcher_state.untrack_mod(&mod_id)
}

#[tauri::command]
pub fn stop_downloads_watcher(
    watcher_state: State<'_, DownloadsWatcherState>,
) -> Result<(), String> {
    watcher_state.stop_current()
}

#[tauri::command]
pub async fn ingest_archive_file(
    app: AppHandle,
    archive_path: String,
    manifest: SquadPackManifest,
) -> Result<IntakeResult, String> {
    let ctx = load_command_context(&app)?;

    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            ingest_dropped_archive_with_progress(
                Path::new(&archive_path),
                &manifest,
                &ctx.install,
                &ctx.layout,
                ledger,
                &app,
            )
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("archive intake task failed: {err}"))?
}

#[tauri::command]
pub async fn ingest_nxm_link(
    app: AppHandle,
    link: NxmLink,
    manifest: SquadPackManifest,
) -> Result<IntakeResult, String> {
    let mod_entry = manifest
        .mods
        .iter()
        .find(|entry| link.matches_source(&entry.source))
        .cloned()
        .ok_or_else(|| {
            format!(
                "Received nxm:// link for {}/mods/{}/files/{}, which does not match any Mod Entry in the active Squad Pack.",
                link.game_domain, link.mod_id, link.file_id
            )
        })?;

    let ctx = load_command_context(&app)?;
    let api_key = ctx
        .settings
        .nexus_api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| {
            "Nexus Personal API Key is not configured in Settings. Add your key before downloading via nxm://."
                .to_string()
        })?;

    let nexus = NexusClient::new(api_key).map_err(|err| err.to_string())?;
    let links_resp = nexus
        .get_download_links_for_nxm(&link)
        .await
        .map_err(|err| err.to_string())?;
    let download_uri = links_resp
        .links
        .first()
        .map(|l| l.uri.clone())
        .ok_or_else(|| "Nexus API returned no CDN download mirrors for this file.".to_string())?;

    let transport = ReqwestDownloadTransport::new().map_err(|err| err.to_string())?;
    download_and_deploy_mod(
        &download_uri,
        mod_entry,
        ctx.install,
        ctx.layout,
        &transport,
        Arc::new(app),
    )
    .await
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn verify_nexus_api_key(api_key: String) -> Result<NexusUserValidation, String> {
    let client = NexusClient::new(api_key).map_err(|err| err.to_string())?;
    client.validate_key().await.map_err(|err| err.to_string())
}

#[tauri::command]
pub fn get_nxm_handler_status(
    dev_state: State<'_, DevNxmRegistryState>,
) -> Result<NxmProtocolStatus, String> {
    let exe_path = current_exe_path_string()?;
    platform_nxm_registrar(&dev_state.0)
        .status(&exe_path)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn register_nxm_handler(
    app: AppHandle,
    dev_state: State<'_, DevNxmRegistryState>,
) -> Result<NxmRegistrationResult, String> {
    let layout = app_data_layout(&app)?;
    let mut settings =
        AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let exe_path = current_exe_path_string()?;
    let registrar = platform_nxm_registrar(&dev_state.0);

    let registration = registrar
        .register(&exe_path, settings.nxm_registration.previous_handler.clone())
        .map_err(|err| err.to_string())?;
    settings.nxm_registration = registration.clone();
    settings
        .save_atomic(&layout.settings_path())
        .map_err(|err| err.to_string())?;

    let status = registrar.status(&exe_path).map_err(|err| err.to_string())?;
    Ok(NxmRegistrationResult {
        registration,
        status,
    })
}

#[tauri::command]
pub fn unregister_nxm_handler(
    app: AppHandle,
    dev_state: State<'_, DevNxmRegistryState>,
) -> Result<NxmRegistrationResult, String> {
    let layout = app_data_layout(&app)?;
    let mut settings =
        AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let exe_path = current_exe_path_string()?;
    let registrar = platform_nxm_registrar(&dev_state.0);

    let registration = registrar
        .unregister(&exe_path, settings.nxm_registration.previous_handler.as_ref())
        .map_err(|err| err.to_string())?;
    settings.nxm_registration = registration.clone();
    settings
        .save_atomic(&layout.settings_path())
        .map_err(|err| err.to_string())?;

    let status = registrar.status(&exe_path).map_err(|err| err.to_string())?;
    Ok(NxmRegistrationResult {
        registration,
        status,
    })
}

#[tauri::command]
pub fn check_dotnet_runtime() -> Result<DotnetRuntimeStatus, String> {
    default_dotnet_detector()
        .detect_dotnet_8()
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn run_merger(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<MergeRunReport, String> {
    let ctx = load_command_context(&app)?;

    let merger_exe: PathBuf = ctx
        .settings
        .irr_mod_merger_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(default_merger_exe_fallback)
        .ok_or_else(|| {
            "IRR Mod Merger executable path is not configured in Settings.".to_string()
        })?;

    tokio::task::spawn_blocking(move || {
        let mut ledger =
            DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
        let detector = default_dotnet_detector();
        let runner = default_merger_runner();
        let report = run_irr_mod_merger(
            &ctx.install,
            &manifest,
            &merger_exe,
            detector.as_ref(),
            runner.as_ref(),
            &mut ledger,
        )
        .map_err(|err| err.to_string())?;

        ledger
            .save_atomic(&ctx.layout.ledger_path())
            .map_err(|err| err.to_string())?;
        Ok(report)
    })
    .await
    .map_err(|err| format!("IRR Mod Merger task failed: {err}"))?
}

#[tauri::command]
pub fn read_mods_txt(app: AppHandle) -> Result<ModsTxtSnapshot, String> {
    let ctx = load_command_context(&app)?;
    let ue4ss_mods_dir = ctx.install.ue4ss_dir.join("Mods");
    let mods_txt_path = ue4ss_mods_dir.join("mods.txt");

    let entries = discover_ue4ss_mods(&ue4ss_mods_dir).map_err(|err| err.to_string())?;

    Ok(ModsTxtSnapshot {
        path: mods_txt_path.to_string_lossy().into_owned(),
        entries,
    })
}

#[tauri::command]
pub fn get_vanilla_mode(app: AppHandle) -> Result<bool, String> {
    let layout = app_data_layout(&app)?;
    let ledger = DeploymentLedger::load(&layout.ledger_path()).map_err(|err| err.to_string())?;
    Ok(ledger.vanilla_mode)
}

#[tauri::command]
pub fn set_vanilla_mode(app: AppHandle, enabled: bool) -> Result<VanillaReport, String> {
    let ctx = load_command_context(&app)?;
    let mut ledger =
        DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;

    let report = if enabled {
        enable_vanilla_mode(&ctx.install, &ctx.layout, &mut ledger).map_err(|err| err.to_string())?
    } else {
        disable_vanilla_mode(&ctx.install, &ctx.layout, &mut ledger)
            .map_err(|err| err.to_string())?
    };

    ledger
        .save_atomic(&ctx.layout.ledger_path())
        .map_err(|err| err.to_string())?;
    Ok(report)
}

#[tauri::command]
pub fn clear_archive_cache(app: AppHandle) -> Result<ClearArchiveCacheReport, String> {
    let layout = app_data_layout(&app)?;
    clear_archive_cache_in_layout(&layout).map_err(|err| err.to_string())
}

#[tauri::command]
pub fn reset_mod_tracking(app: AppHandle) -> Result<ResetModTrackingReport, String> {
    let layout = app_data_layout(&app)?;
    reset_mod_tracking_in_layout(&layout).map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn set_local_mod_enabled(
    app: AppHandle,
    manifest: SquadPackManifest,
    mod_id: String,
    enabled: bool,
) -> Result<LocalModToggleReport, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            run_set_local_mod_enabled(
                &manifest,
                &mod_id,
                enabled,
                &ctx.install,
                &ctx.layout,
                ledger,
            )
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("local mod toggle task failed: {err}"))?
}

#[tauri::command]
pub async fn cleanup_disabled_mods(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<CleanDisabledModsReport, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            run_cleanup_disabled_mods(&manifest, &ctx.install, ledger)
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("disabled mods cleanup task failed: {err}"))?
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    let parsed = validate_external_url(&url)?;
    platform_open_url(parsed.as_str()).map_err(|err| format!("failed to open URL: {err}"))
}

#[tauri::command]
pub async fn check_curator_updates(
    app: AppHandle,
    manifest: SquadPackManifest,
) -> Result<CuratorUpdateReport, String> {
    let layout = app_data_layout(&app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let api_key = settings
        .nexus_api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| {
            "Nexus Personal API Key is not configured in Settings. Add your key before checking Nexus updates."
                .to_string()
        })?;

    let client = NexusClient::new(api_key).map_err(|err| err.to_string())?;
    Ok(check_squad_pack_updates(&manifest, &client).await)
}

#[tauri::command]
pub fn load_curator_draft(app: AppHandle) -> Result<Option<CuratorDraft>, String> {
    let layout = app_data_layout(&app)?;
    CuratorDraft::load(&layout.curator_draft_path()).map_err(|err| err.to_string())
}

#[tauri::command]
pub fn save_curator_draft(app: AppHandle, draft: CuratorDraft) -> Result<CuratorDraft, String> {
    let layout = app_data_layout(&app)?;
    draft
        .save_atomic(&layout.curator_draft_path())
        .map_err(|err| err.to_string())?;
    Ok(draft)
}

#[tauri::command]
pub fn discard_curator_draft(app: AppHandle) -> Result<(), String> {
    let layout = app_data_layout(&app)?;
    CuratorDraft::discard(&layout.curator_draft_path()).map_err(|err| err.to_string())
}

#[tauri::command]
pub fn list_recent_downloads(
    app: AppHandle,
    limit: Option<usize>,
) -> Result<Vec<RecentDownloadFile>, String> {
    let layout = app_data_layout(&app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let os_downloads = app.path().download_dir().ok();
    let Some(downloads_dir) =
        resolve_downloads_dir(settings.downloads_dir_override.as_deref(), os_downloads)
    else {
        return Err(
            "Could not determine your Downloads folder. Set a Downloads Folder override in Settings."
                .to_string(),
        );
    };
    list_recent_downloads_in_dir(&downloads_dir, limit.unwrap_or(20))
        .map_err(|err| format!("failed to read Downloads folder '{}': {err}", downloads_dir.display()))
}

#[tauri::command]
pub async fn apply_curator_mod_update(
    app: AppHandle,
    draft: CuratorDraft,
    mod_id: String,
    target_file_id: u64,
    target_version: String,
    archive_path: String,
) -> Result<ApplyModUpdateOutcome, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            match run_apply_curator_mod_update(
                &draft,
                &mod_id,
                target_file_id,
                &target_version,
                Path::new(&archive_path),
                &ctx.install,
                &ctx.layout,
                ledger,
                &app,
            ) {
                Ok(updated_draft) => Ok::<_, CuratorApplyError>(ApplyModUpdateOutcome::Applied {
                    draft: updated_draft,
                }),
                Err(CuratorApplyError::InstallRuleMismatch(mismatch)) => {
                    Ok(ApplyModUpdateOutcome::LayoutMismatch { mismatch })
                }
                Err(err) => Err(err),
            }
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("Curator mod update task failed: {err}"))?
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusModLookupResult {
    pub info: NexusModInfo,
    pub files: Vec<NexusModFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<NexusRateLimits>,
}

#[tauri::command]
pub async fn fetch_nexus_mod_info(
    app: AppHandle,
    game_domain: String,
    mod_id: u64,
) -> Result<NexusModLookupResult, String> {
    let layout = app_data_layout(&app)?;
    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let api_key = settings
        .nexus_api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| {
            "Nexus Personal API Key is not configured in Settings. Add your key before fetching Nexus mod metadata."
                .to_string()
        })?;

    let client = NexusClient::new(api_key).map_err(|err| err.to_string())?;
    let info = client
        .get_mod_info(&game_domain, mod_id)
        .await
        .map_err(|err| err.to_string())?;
    let files_resp = client
        .get_mod_files(&game_domain, mod_id)
        .await
        .map_err(|err| err.to_string())?;
    let files = select_candidate_files(&files_resp.files, 0);
    let rate_limits = if !files_resp.rate_limits.is_empty() {
        Some(files_resp.rate_limits)
    } else if !info.rate_limits.is_empty() {
        Some(info.rate_limits.clone())
    } else {
        None
    };

    Ok(NexusModLookupResult {
        info,
        files,
        rate_limits,
    })
}

#[tauri::command]
pub async fn inspect_mod_archive(
    app: AppHandle,
    archive_path: String,
) -> Result<ArchiveInspection, String> {
    let layout = app_data_layout(&app)?;
    tokio::task::spawn_blocking(move || {
        run_inspect_mod_archive(Path::new(&archive_path), &layout).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("archive inspection task failed: {err}"))?
}

#[tauri::command]
pub async fn add_mod_to_curator_draft(
    app: AppHandle,
    draft: CuratorDraft,
    entry: ModEntry,
    archive_path: String,
) -> Result<ApplyModUpdateOutcome, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            match run_add_mod_to_curator_draft(
                &draft,
                entry,
                Path::new(&archive_path),
                &ctx.install,
                &ctx.layout,
                ledger,
                &app,
            ) {
                Ok(updated_draft) => Ok::<_, CuratorApplyError>(ApplyModUpdateOutcome::Applied {
                    draft: updated_draft,
                }),
                Err(CuratorApplyError::InstallRuleMismatch(mismatch)) => {
                    Ok(ApplyModUpdateOutcome::LayoutMismatch { mismatch })
                }
                Err(err) => Err(err),
            }
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("Curator add-mod task failed: {err}"))?
}

#[tauri::command]
pub async fn remove_added_mod_from_curator_draft(
    app: AppHandle,
    draft: CuratorDraft,
    mod_id: String,
) -> Result<CuratorDraft, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        with_locked_ledger(&ctx.layout.ledger_path(), |ledger| {
            run_remove_added_mod_from_curator_draft(
                &draft,
                &mod_id,
                &ctx.install,
                &ctx.layout,
                ledger,
            )
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("Curator remove-mod task failed: {err}"))?
}

#[tauri::command]
pub async fn export_squad_pack(
    app: AppHandle,
    manifest: SquadPackManifest,
    request: ExportSquadPackRequest,
) -> Result<ExportSquadPackReport, String> {
    let ctx = load_command_context(&app)?;
    tokio::task::spawn_blocking(move || {
        let ledger =
            DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
        run_export_squad_pack_with_ledger(&manifest, &ctx.install, Some(&ledger), &request)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("Squad Pack export task failed: {err}"))?
}

#[tauri::command]
pub async fn publish_squad_pack_to_github(
    app: AppHandle,
    manifest: SquadPackManifest,
    request: PublishSquadPackRequest,
) -> Result<PublishSquadPackReport, String> {
    let ctx = load_command_context(&app)?;
    let repo_url = ctx
        .settings
        .squad_pack_url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| "Squad Pack GitHub URL is not configured in Settings.".to_string())?;
    let github_pat = ctx.settings.github_pat.clone();

    if github_pat.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err(PublishError::MissingGitHubPat.to_string());
    }
    parse_github_repo_target(&repo_url)
        .map_err(|_| PublishError::InvalidRepoUrl(repo_url.clone()).to_string())?;

    let prepare_req = PrepareSquadPackRequest {
        pack_version: request.pack_version.clone(),
        tested_steam_build_id: request.tested_steam_build_id.clone(),
    };
    let prepared = tokio::task::spawn_blocking(move || {
        let ledger =
            DeploymentLedger::load(&ctx.layout.ledger_path()).map_err(|err| err.to_string())?;
        prepare_squad_pack_export(&manifest, &ctx.install, Some(&ledger), &prepare_req)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("Squad Pack publish preparation task failed: {err}"))??;

    let transport = Arc::new(ReqwestTransport::new().map_err(|err| err.to_string())?);
    publish_prepared_squad_pack_with_transport(
        &repo_url,
        github_pat.as_deref(),
        prepared,
        request.commit_message.as_deref(),
        transport,
    )
    .await
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn check_launch_preflight(
    app: AppHandle,
    manifest: Option<SquadPackManifest>,
) -> Result<LaunchPreflightReport, String> {
    let layout = app_data_layout(&app)?;
    let ledger =
        DeploymentLedger::load(&layout.ledger_path()).map_err(|err| err.to_string())?;

    if ledger.vanilla_mode {
        return Ok(evaluate_launch_preflight(None, true));
    }

    let Some(manifest) = manifest else {
        return Ok(evaluate_launch_preflight(None, false));
    };

    let settings = AppSettings::load(&layout.settings_path()).map_err(|err| err.to_string())?;
    let install = resolve_install_for_settings(&settings)?;
    let ledger = load_and_prepare_ledger(&install, &layout, Some(&manifest))?;
    let expected_fp = compute_merge_fingerprint_excluding(&manifest, &ledger.locally_disabled_mods);
    let report =
        diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
            .map_err(|err| err.to_string())?;

    Ok(evaluate_launch_preflight(Some(&report), ledger.vanilla_mode))
}

#[tauri::command]
pub fn launch_game() -> Result<LaunchGameResult, String> {
    platform_launch_game().map_err(|err| format!("failed to launch Incursion Red River: {err}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AppUpdateCheckResult {
    UpToDate {
        current_version: String,
    },
    UpdateAvailable {
        current_version: String,
        version: String,
        date: Option<String>,
        body: Option<String>,
    },
    Unconfigured {
        current_version: String,
        reason: String,
    },
}

fn updater_config_issue(app: &AppHandle) -> Option<String> {
    let updater_cfg = app.config().plugins.0.get("updater")?;
    let pubkey = updater_cfg
        .get("pubkey")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    if pubkey.is_empty() || pubkey.starts_with("REPLACE_") {
        return Some(
            "Auto-updater signing public key is not configured for this development build."
                .to_string(),
        );
    }

    let has_placeholder_endpoint = updater_cfg
        .get("endpoints")
        .and_then(|v| v.as_array())
        .is_some_and(|endpoints| {
            endpoints.iter().any(|endpoint| {
                endpoint
                    .as_str()
                    .is_some_and(|url| url.contains("OWNER/red-river-sync"))
            })
        });
    if has_placeholder_endpoint {
        return Some(
            "Auto-updater GitHub Releases endpoint is still set to the placeholder repository."
                .to_string(),
        );
    }

    None
}

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<AppUpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();

    if let Some(reason) = updater_config_issue(&app) {
        return Ok(AppUpdateCheckResult::Unconfigured {
            current_version,
            reason,
        });
    }

    #[cfg(desktop)]
    {
        use tauri_plugin_updater::UpdaterExt;

        let updater = match app.updater() {
            Ok(updater) => updater,
            Err(err) => {
                return Ok(AppUpdateCheckResult::Unconfigured {
                    current_version,
                    reason: format!("Updater is unavailable in this build: {err}"),
                });
            }
        };

        match updater.check().await {
            Ok(Some(update)) => Ok(AppUpdateCheckResult::UpdateAvailable {
                current_version,
                version: update.version,
                date: update.date.map(|d| d.to_string()),
                body: update.body,
            }),
            Ok(None) => Ok(AppUpdateCheckResult::UpToDate { current_version }),
            Err(err) => Err(format!("Failed to check for updates: {err}")),
        }
    }

    #[cfg(not(desktop))]
    {
        Ok(AppUpdateCheckResult::Unconfigured {
            current_version,
            reason: "Auto-updater is only supported on desktop platforms.".to_string(),
        })
    }
}

#[tauri::command]
pub async fn download_and_install_update(app: AppHandle) -> Result<(), String> {
    if let Some(reason) = updater_config_issue(&app) {
        return Err(reason);
    }

    #[cfg(desktop)]
    {
        use tauri_plugin_updater::UpdaterExt;

        let updater = app
            .updater()
            .map_err(|err| format!("Updater is unavailable in this build: {err}"))?;
        let update = updater
            .check()
            .await
            .map_err(|err| format!("Failed to check for updates: {err}"))?
            .ok_or_else(|| "No application update is currently available.".to_string())?;

        update
            .download_and_install(|_chunk_len, _content_len| {}, || {})
            .await
            .map_err(|err| format!("Failed to download and install update: {err}"))?;

        app.restart();
    }

    #[cfg(not(desktop))]
    {
        Err("Auto-updater is only supported on desktop platforms.".to_string())
    }
}
