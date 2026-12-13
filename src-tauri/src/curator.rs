use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::ledger::{normalize_rel_path, DeploymentLedger};
use crate::manifest::{
    validate_safe_rel_path, ExpectedFile, ManifestError, ModEntry, ModSource, SquadPackManifest,
};
use crate::nexus::{
    nexus_file_page_url, NexusClient, NexusError, NexusModFile, NexusRateLimits,
};
use crate::platform::GameInstall;
use crate::staging::{sha256_file, StagingError};
use crate::ue4ss_compat::{evaluate_ue4ss_compatibility, Ue4ssCompatibilityReport};

/// Default minimum remaining Nexus API quota (hourly or daily) required before
/// issuing another update-check request. Prevents exhausting the user's quota.
pub const DEFAULT_MIN_RATE_LIMIT_REMAINING: u32 = 5;

static EXPORT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum CuratorError {
    #[error("invalid export request: {0}")]
    InvalidRequest(String),
    #[error("unsafe config path in {field}: {path}")]
    UnsafePath { field: String, path: String },
    #[error("local Synced Config for mod '{mod_id}' not found at {path}")]
    MissingLocalConfig { mod_id: String, path: String },
    #[error("failed to hash local Synced Config: {0}")]
    Hash(#[from] StagingError),
    #[error("exported manifest failed validation: {0}")]
    ManifestValidation(#[from] ManifestError),
    #[error("failed to serialize manifest JSON: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModUpdateStatus {
    UpToDate,
    UpdateAvailable,
    Skipped,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModUpdateResult {
    pub mod_id: String,
    pub mod_name: String,
    pub pinned_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_file_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_file_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexus_url: Option<String>,
    pub status: ModUpdateStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default)]
    pub candidate_files: Vec<NexusModFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratorUpdateReport {
    pub total_mods: usize,
    pub updates_available: usize,
    pub up_to_date: usize,
    pub skipped: usize,
    pub errors: usize,
    pub halted_by_rate_limit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<NexusRateLimits>,
    pub results: Vec<ModUpdateResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSquadPackRequest {
    pub export_dir: String,
    pub pack_version: String,
    pub tested_steam_build_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareSquadPackRequest {
    pub pack_version: String,
    pub tested_steam_build_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedConfigPayload {
    pub local_path: PathBuf,
    pub repo_path: String,
    pub bytes: Vec<u8>,
    pub meta: ExportedConfigFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSquadPackExport {
    pub manifest_bytes: Vec<u8>,
    pub pack_version: String,
    pub tested_steam_build_id: String,
    pub config_payloads: Vec<PreparedConfigPayload>,
    pub missing_local_configs: Vec<String>,
    pub fingerprinted_mods: usize,
    pub ue4ss_compatibility: Ue4ssCompatibilityReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedConfigFile {
    pub mod_id: String,
    pub repo_path: String,
    pub target_rel_path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSquadPackReport {
    pub export_dir: String,
    pub manifest_path: String,
    pub pack_version: String,
    pub tested_steam_build_id: String,
    pub exported_configs: Vec<ExportedConfigFile>,
    pub missing_local_configs: Vec<String>,
    #[serde(default)]
    pub fingerprinted_mods: usize,
    #[serde(default)]
    pub ue4ss_compatibility: Ue4ssCompatibilityReport,
}

/// Selects the latest `MAIN` category file from a Nexus mod's file list.
/// Ties are broken by highest `(uploaded_timestamp, file_id)`.
pub fn select_latest_main_file(files: &[NexusModFile]) -> Option<&NexusModFile> {
    files
        .iter()
        .filter(|file| {
            file.category_name
                .as_deref()
                .map(|c| c.eq_ignore_ascii_case("MAIN"))
                .unwrap_or(false)
        })
        .max_by_key(|file| (file.uploaded_timestamp, file.file_id))
}

/// Returns candidate Nexus files newer than `pinned_file_id` (`file_id > pinned_file_id`),
/// excluding `OLD_VERSION`, `ARCHIVED`, and `DELETED` categories, sorted newest first.
pub fn select_candidate_files(files: &[NexusModFile], pinned_file_id: u64) -> Vec<NexusModFile> {
    let mut candidates: Vec<NexusModFile> = files
        .iter()
        .filter(|file| {
            if file.file_id <= pinned_file_id {
                return false;
            }
            let excluded = file.category_name.as_deref().is_some_and(|cat| {
                cat.eq_ignore_ascii_case("OLD_VERSION")
                    || cat.eq_ignore_ascii_case("ARCHIVED")
                    || cat.eq_ignore_ascii_case("DELETED")
            });
            !excluded
        })
        .cloned()
        .collect();

    candidates.sort_by(|a, b| {
        (b.uploaded_timestamp, b.file_id).cmp(&(a.uploaded_timestamp, a.file_id))
    });
    candidates
}

/// Returns `true` if remaining Nexus API rate-limit quota is at or below `min_remaining`.
pub fn should_halt_for_rate_limit(limits: &NexusRateLimits, min_remaining: u32) -> bool {
    let hourly_low = limits
        .hourly_remaining
        .is_some_and(|remaining| remaining <= min_remaining);
    let daily_low = limits
        .daily_remaining
        .is_some_and(|remaining| remaining <= min_remaining);
    hourly_low || daily_low
}

fn error_update_result(
    mod_entry: &ModEntry,
    game_domain: &str,
    nexus_mod_id: u64,
    pinned_file_id: u64,
    message: String,
) -> ModUpdateResult {
    ModUpdateResult {
        mod_id: mod_entry.id.clone(),
        mod_name: mod_entry.name.clone(),
        pinned_version: mod_entry.version.clone(),
        pinned_file_id: Some(pinned_file_id),
        latest_version: None,
        latest_file_id: None,
        latest_file_name: None,
        nexus_url: Some(nexus_file_page_url(
            game_domain,
            nexus_mod_id,
            pinned_file_id,
        )),
        status: ModUpdateStatus::Error,
        message: Some(message),
        candidate_files: Vec::new(),
    }
}

/// Pure update-diff logic comparing a single **Mod Entry** against Nexus mod files.
pub fn evaluate_mod_update(mod_entry: &ModEntry, files: &[NexusModFile]) -> ModUpdateResult {
    let (game_domain, nexus_mod_id, pinned_file_id) = match &mod_entry.source {
        ModSource::Nexus {
            game_domain,
            mod_id,
            file_id,
        } => (game_domain.as_str(), *mod_id, *file_id),
        ModSource::Direct { .. } => {
            return ModUpdateResult {
                mod_id: mod_entry.id.clone(),
                mod_name: mod_entry.name.clone(),
                pinned_version: mod_entry.version.clone(),
                pinned_file_id: None,
                latest_version: None,
                latest_file_id: None,
                latest_file_name: None,
                nexus_url: None,
                status: ModUpdateStatus::Skipped,
                message: Some("Direct source (non-Nexus) skipped".to_string()),
                candidate_files: Vec::new(),
            };
        }
    };

    let candidate_files = select_candidate_files(files, pinned_file_id);

    let Some(latest) = select_latest_main_file(files) else {
        let mut res = error_update_result(
            mod_entry,
            game_domain,
            nexus_mod_id,
            pinned_file_id,
            format!("No MAIN files found on Nexus for mod #{nexus_mod_id}"),
        );
        res.candidate_files = candidate_files;
        return res;
    };

    let latest_version = if latest.version.trim().is_empty() {
        mod_entry.version.clone()
    } else {
        latest.version.trim().to_string()
    };

    // Nexus file IDs increase monotonically; only treat strictly newer file IDs as updates.
    let is_update_available = latest.file_id > pinned_file_id;

    let status = if is_update_available {
        ModUpdateStatus::UpdateAvailable
    } else {
        ModUpdateStatus::UpToDate
    };

    let nexus_url = nexus_file_page_url(game_domain, nexus_mod_id, latest.file_id);

    ModUpdateResult {
        mod_id: mod_entry.id.clone(),
        mod_name: mod_entry.name.clone(),
        pinned_version: mod_entry.version.clone(),
        pinned_file_id: Some(pinned_file_id),
        latest_version: Some(latest_version),
        latest_file_id: Some(latest.file_id),
        latest_file_name: if latest.name.trim().is_empty() {
            None
        } else {
            Some(latest.name.trim().to_string())
        },
        nexus_url: Some(nexus_url),
        status,
        message: None,
        candidate_files,
    }
}

/// Checks Nexus Mods for newer `MAIN` files across all **Mod Entries** in the active
/// `SquadPackManifest`, halting gracefully before exhausting Nexus API rate-limit quota.
pub async fn check_squad_pack_updates(
    manifest: &SquadPackManifest,
    client: &NexusClient,
) -> CuratorUpdateReport {
    check_squad_pack_updates_with_threshold(manifest, client, DEFAULT_MIN_RATE_LIMIT_REMAINING)
        .await
}

pub async fn check_squad_pack_updates_with_threshold(
    manifest: &SquadPackManifest,
    client: &NexusClient,
    min_remaining: u32,
) -> CuratorUpdateReport {
    let mut results = Vec::with_capacity(manifest.mods.len());
    let mut latest_rate_limits = client.last_rate_limits();
    let mut halted_by_rate_limit = false;

    for mod_entry in &manifest.mods {
        let (game_domain, nexus_mod_id, pinned_file_id) = match &mod_entry.source {
            ModSource::Nexus {
                game_domain,
                mod_id,
                file_id,
            } => (game_domain.as_str(), *mod_id, *file_id),
            ModSource::Direct { .. } => {
                results.push(evaluate_mod_update(mod_entry, &[]));
                continue;
            }
        };

        if !halted_by_rate_limit {
            if let Some(ref limits) = latest_rate_limits {
                if should_halt_for_rate_limit(limits, min_remaining) {
                    halted_by_rate_limit = true;
                }
            }
        }

        if halted_by_rate_limit {
            results.push(error_update_result(
                mod_entry,
                game_domain,
                nexus_mod_id,
                pinned_file_id,
                "Halted before exhausting Nexus API rate-limit quota".to_string(),
            ));
            continue;
        }

        match client.get_mod_files(game_domain, nexus_mod_id).await {
            Ok(resp) => {
                if !resp.rate_limits.is_empty() {
                    latest_rate_limits = Some(resp.rate_limits.clone());
                }
                results.push(evaluate_mod_update(mod_entry, &resp.files));
            }
            Err(NexusError::RateLimited {
                rate_limits,
                message,
            }) => {
                if !rate_limits.is_empty() {
                    latest_rate_limits = Some(rate_limits);
                }
                halted_by_rate_limit = true;
                results.push(error_update_result(
                    mod_entry,
                    game_domain,
                    nexus_mod_id,
                    pinned_file_id,
                    format!("Nexus API rate limit exceeded (429): {message}"),
                ));
            }
            Err(err) => {
                if let Some(limits) = client.last_rate_limits() {
                    latest_rate_limits = Some(limits);
                }
                results.push(error_update_result(
                    mod_entry,
                    game_domain,
                    nexus_mod_id,
                    pinned_file_id,
                    err.to_string(),
                ));
            }
        }
    }

    build_update_report(results, halted_by_rate_limit, latest_rate_limits)
}

fn build_update_report(
    results: Vec<ModUpdateResult>,
    halted_by_rate_limit: bool,
    rate_limits: Option<NexusRateLimits>,
) -> CuratorUpdateReport {
    let mut updates_available = 0;
    let mut up_to_date = 0;
    let mut skipped = 0;
    let mut errors = 0;

    for r in &results {
        match r.status {
            ModUpdateStatus::UpdateAvailable => updates_available += 1,
            ModUpdateStatus::UpToDate => up_to_date += 1,
            ModUpdateStatus::Skipped => skipped += 1,
            ModUpdateStatus::Error => errors += 1,
        }
    }

    CuratorUpdateReport {
        total_mods: results.len(),
        updates_available,
        up_to_date,
        skipped,
        errors,
        halted_by_rate_limit,
        rate_limits,
        results,
    }
}

fn validate_manifest_rel_path(field: &str, path: &str) -> Result<(), CuratorError> {
    validate_safe_rel_path(field, path, false).map_err(|err| match err {
        ManifestError::UnsafePath { field, path } => CuratorError::UnsafePath { field, path },
        other => CuratorError::ManifestValidation(other),
    })
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Validates and prepares all payloads for a **Squad Pack** export (Local Folder or
/// GitHub Publish): validates `pack_version` and `tested_steam_build_id`, reads and
/// hashes local **Synced Configs**, populates `expected_files` fingerprints from the
/// **Deployment Ledger** when provided, validates the resulting `manifest.json` bytes
/// through `SquadPackManifest::parse_and_validate`, and computes the U3 UE4SS
/// compatibility report.
pub fn prepare_squad_pack_export(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: Option<&DeploymentLedger>,
    request: &PrepareSquadPackRequest,
) -> Result<PreparedSquadPackExport, CuratorError> {
    let pack_version = request.pack_version.trim();
    if pack_version.is_empty() {
        return Err(CuratorError::InvalidRequest(
            "pack_version must not be empty".to_string(),
        ));
    }
    let tested_steam_build_id = request.tested_steam_build_id.trim();
    if tested_steam_build_id.is_empty() {
        return Err(CuratorError::InvalidRequest(
            "tested_steam_build_id must not be empty".to_string(),
        ));
    }

    let mut updated_manifest = manifest.clone();
    updated_manifest.pack_version = pack_version.to_string();
    updated_manifest.tested_steam_build_id = tested_steam_build_id.to_string();

    let mut config_payloads = Vec::new();
    let mut missing_local_configs = Vec::new();
    let mut fingerprinted_mods = 0usize;

    for (mod_idx, mod_entry) in updated_manifest.mods.iter_mut().enumerate() {
        let mut config_target_set = HashSet::with_capacity(mod_entry.configs.len());

        for (cfg_idx, cfg) in mod_entry.configs.iter_mut().enumerate() {
            let repo_field = format!("mods[{mod_idx}].configs[{cfg_idx}].repo_path");
            validate_manifest_rel_path(&repo_field, &cfg.repo_path)?;
            validate_manifest_rel_path(
                &format!("mods[{mod_idx}].configs[{cfg_idx}].target_rel_path"),
                &cfg.target_rel_path,
            )?;

            let norm_repo = normalize_rel_path(&cfg.repo_path);
            if norm_repo.eq_ignore_ascii_case("manifest.json") {
                return Err(CuratorError::UnsafePath {
                    field: repo_field,
                    path: cfg.repo_path.clone(),
                });
            }

            let norm_target = normalize_rel_path(&cfg.target_rel_path);
            config_target_set.insert(norm_target.to_ascii_lowercase());
            let local_path = install.project_dir.join(&norm_target);

            if !local_path.is_file() {
                if mod_entry.enabled {
                    return Err(CuratorError::MissingLocalConfig {
                        mod_id: mod_entry.id.clone(),
                        path: local_path.to_string_lossy().into_owned(),
                    });
                }
                missing_local_configs.push(norm_target);
                continue;
            }

            let bytes = fs::read(&local_path)?;
            let computed_sha = sha256_bytes_hex(&bytes);
            cfg.sha256 = computed_sha.clone();

            let meta = ExportedConfigFile {
                mod_id: mod_entry.id.clone(),
                repo_path: norm_repo.clone(),
                target_rel_path: norm_target,
                sha256: computed_sha,
            };
            config_payloads.push(PreparedConfigPayload {
                local_path,
                repo_path: norm_repo,
                bytes,
                meta,
            });
        }

        if let Some(ledger) = ledger {
            let ledger_matches_version = ledger
                .mods
                .get(&mod_entry.id)
                .is_some_and(|installed| installed.version == mod_entry.version);
            if ledger_matches_version {
                let mut expected = Vec::new();
                for (rel_path, deployed) in &ledger.files {
                    if deployed.mod_id != mod_entry.id {
                        continue;
                    }
                    let norm_rel = normalize_rel_path(rel_path);
                    if config_target_set.contains(&norm_rel.to_ascii_lowercase()) {
                        continue;
                    }
                    validate_manifest_rel_path(
                        &format!("mods[{mod_idx}].expected_files.rel_path"),
                        &norm_rel,
                    )?;
                    let local_path = install.project_dir.join(&norm_rel);
                    let sha256 = if local_path.is_file() {
                        sha256_file(&local_path)?.to_ascii_lowercase()
                    } else {
                        deployed.sha256.to_ascii_lowercase()
                    };
                    expected.push(ExpectedFile {
                        rel_path: norm_rel,
                        sha256,
                    });
                }
                if !expected.is_empty() {
                    expected.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
                    mod_entry.expected_files = expected;
                    fingerprinted_mods += 1;
                }
            }
        }
    }

    let mut serialized = serde_json::to_string_pretty(&updated_manifest)?;
    serialized.push('\n');

    // Validate the generated manifest before emitting payloads to disk or GitHub.
    SquadPackManifest::parse_and_validate(&serialized)?;
    let ue4ss_compatibility = evaluate_ue4ss_compatibility(&updated_manifest);

    Ok(PreparedSquadPackExport {
        manifest_bytes: serialized.into_bytes(),
        pack_version: updated_manifest.pack_version,
        tested_steam_build_id: updated_manifest.tested_steam_build_id,
        config_payloads,
        missing_local_configs,
        fingerprinted_mods,
        ue4ss_compatibility,
    })
}

/// Snapshots local tuned **Synced Configs** from `install.project_dir`, recomputes
/// lowercase SHA-256 hashes, copies them into `<export_dir>/<repo_path>`, updates
/// `manifest.json`, validates it through `SquadPackManifest::parse_and_validate`,
/// and writes `<export_dir>/manifest.json` atomically.
pub fn export_squad_pack(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    request: &ExportSquadPackRequest,
) -> Result<ExportSquadPackReport, CuratorError> {
    export_squad_pack_with_ledger(manifest, install, None, request)
}

/// Same as [`export_squad_pack`], but when a `DeploymentLedger` is provided, also
/// populates each **Mod Entry**'s `expected_files` (relative path + lowercase SHA-256)
/// from the curator's deployed payload files so squad members can cryptographically
/// verify and adopt already-installed mods.
pub fn export_squad_pack_with_ledger(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: Option<&DeploymentLedger>,
    request: &ExportSquadPackRequest,
) -> Result<ExportSquadPackReport, CuratorError> {
    let export_dir_trimmed = request.export_dir.trim();
    if export_dir_trimmed.is_empty() {
        return Err(CuratorError::InvalidRequest(
            "export_dir must not be empty".to_string(),
        ));
    }

    // Phase 1: Validate all paths, check local file presence, and compute SHA-256 hashes
    // before mutating `export_dir` so partial exports never leak on validation/missing errors.
    let prepared = prepare_squad_pack_export(
        manifest,
        install,
        ledger,
        &PrepareSquadPackRequest {
            pack_version: request.pack_version.clone(),
            tested_steam_build_id: request.tested_steam_build_id.clone(),
        },
    )?;

    let export_dir = Path::new(export_dir_trimmed);

    // Phase 2: Perform filesystem writes after all validation has passed.
    fs::create_dir_all(export_dir)?;
    let mut exported_configs = Vec::with_capacity(prepared.config_payloads.len());
    for payload in prepared.config_payloads {
        let dest_path = export_dir.join(&payload.repo_path);
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest_path, &payload.bytes)?;
        exported_configs.push(payload.meta);
    }

    let manifest_path = export_dir.join("manifest.json");
    write_atomic(&manifest_path, &prepared.manifest_bytes)?;

    Ok(ExportSquadPackReport {
        export_dir: export_dir.to_string_lossy().into_owned(),
        manifest_path: manifest_path.to_string_lossy().into_owned(),
        pack_version: prepared.pack_version,
        tested_steam_build_id: prepared.tested_steam_build_id,
        exported_configs,
        missing_local_configs: prepared.missing_local_configs,
        fingerprinted_mods: prepared.fingerprinted_mods,
        ue4ss_compatibility: prepared.ue4ss_compatibility,
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), io::Error> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("manifest.json");
    let counter = EXPORT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(
        ".{file_name}.tmp-{}-{counter}",
        std::process::id()
    ));

    let write_result = (|| -> io::Result<()> {
        let mut file = File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }

    Ok(())
}
