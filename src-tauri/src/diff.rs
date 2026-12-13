use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{ConfigPolicy, UE4SS_MOD_ID};
use crate::ledger::{normalize_rel_path, DeploymentLedger};
use crate::manifest::{validate_safe_rel_path, SquadPackManifest};
use crate::platform::GameInstall;
use crate::staging::{sha256_file, StagingError};
use crate::ue4ss_compat::{evaluate_ue4ss_compatibility, Ue4ssCompatibilityReport};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSyncState {
    pub steam_build_id: Option<String>,
    /// Map of normalized forward-slash `target_rel_path` (relative to `GameInstall.project_dir`)
    /// to `Some(lowercase_sha256)` when the file exists on disk, or `None` when absent.
    pub config_hashes: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingMod {
    pub mod_id: String,
    pub name: String,
    pub expected_version: String,
    pub expected_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutdatedMod {
    pub mod_id: String,
    pub name: String,
    pub installed_version: Option<String>,
    pub expected_version: String,
    pub installed_sha256: Option<String>,
    pub expected_sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigDriftReason {
    Missing,
    HashMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigDrift {
    pub mod_id: String,
    pub repo_path: String,
    pub target_rel_path: String,
    pub policy: ConfigPolicy,
    pub reason: ConfigDriftReason,
    pub expected_sha256: String,
    pub actual_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildMismatch {
    pub installed_build_id: Option<String>,
    pub tested_build_id: String,
}

/// Sync status of the UE4SS runtime compared against `manifest.ue4ss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Ue4ssStatus {
    Missing {
        expected_version: String,
        expected_sha256: String,
    },
    Outdated {
        installed_version: String,
        expected_version: String,
        installed_sha256: String,
        expected_sha256: String,
    },
    Synced {
        version: String,
        sha256: String,
    },
}

impl Ue4ssStatus {
    pub fn is_synced(&self) -> bool {
        matches!(self, Ue4ssStatus::Synced { .. })
    }
}

impl Default for Ue4ssStatus {
    fn default() -> Self {
        Self::Synced {
            version: String::new(),
            sha256: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub pack_name: String,
    pub pack_version: String,
    pub vanilla_mode: bool,
    pub missing_mods: Vec<MissingMod>,
    pub outdated_mods: Vec<OutdatedMod>,
    pub synced_mod_ids: Vec<String>,
    /// Enabled required (`optional == false`) **Mod Entries** toggled off locally by the player.
    #[serde(default)]
    pub locally_disabled_required_mods: Vec<String>,
    /// Enabled optional (`optional == true`) **Mod Entries** toggled off locally by the player.
    #[serde(default)]
    pub locally_disabled_optional_mods: Vec<String>,
    /// Curator-disabled (`enabled == false`) **Mod Entries** that still have ledger-owned files on disk.
    #[serde(default)]
    pub disabled_mods_to_clean: Vec<String>,
    pub config_drifts: Vec<ConfigDrift>,
    pub merge_required: bool,
    pub build_mismatch: Option<BuildMismatch>,
    #[serde(default)]
    pub ue4ss_status: Ue4ssStatus,
    #[serde(default)]
    pub ue4ss_compatibility: Ue4ssCompatibilityReport,
    pub is_clean: bool,
}

#[derive(Debug, Error)]
pub enum DiffError {
    #[error("unsafe config target path in manifest: {0}")]
    UnsafeConfigPath(String),
    #[error("failed to hash on-disk config file: {0}")]
    Hash(#[from] StagingError),
}

/// Pure Diff Engine comparing a validated `SquadPackManifest` against the local
/// `DeploymentLedger`, observed on-disk `LocalSyncState`, and expected **Merge Fingerprint**.
pub fn compute_sync_report(
    manifest: &SquadPackManifest,
    ledger: &DeploymentLedger,
    local_state: &LocalSyncState,
    expected_merge_fingerprint: Option<&str>,
) -> SyncReport {
    let mut missing_mods = Vec::new();
    let mut outdated_mods = Vec::new();
    let mut synced_mod_ids = Vec::new();
    let mut locally_disabled_required_mods = Vec::new();
    let mut locally_disabled_optional_mods = Vec::new();
    let mut disabled_mods_to_clean = Vec::new();
    let mut config_drifts = Vec::new();

    for mod_entry in &manifest.mods {
        if !mod_entry.enabled {
            if ledger
                .files
                .values()
                .any(|file| file.is_owned_by(&mod_entry.id))
            {
                disabled_mods_to_clean.push(mod_entry.id.clone());
            }
            continue;
        }

        if ledger.locally_disabled_mods.contains(&mod_entry.id) {
            if mod_entry.optional {
                locally_disabled_optional_mods.push(mod_entry.id.clone());
            } else {
                locally_disabled_required_mods.push(mod_entry.id.clone());
            }
            continue;
        }

        if let Some(installed) = ledger.mods.get(&mod_entry.id) {
            if installed.version == mod_entry.version
                && installed.sha256.eq_ignore_ascii_case(&mod_entry.sha256)
            {
                synced_mod_ids.push(mod_entry.id.clone());
            } else {
                outdated_mods.push(OutdatedMod {
                    mod_id: mod_entry.id.clone(),
                    name: mod_entry.name.clone(),
                    installed_version: Some(installed.version.clone()),
                    expected_version: mod_entry.version.clone(),
                    installed_sha256: Some(installed.sha256.clone()),
                    expected_sha256: mod_entry.sha256.clone(),
                });
            }
        } else if ledger.files.values().any(|file| file.mod_id == mod_entry.id) {
            outdated_mods.push(OutdatedMod {
                mod_id: mod_entry.id.clone(),
                name: mod_entry.name.clone(),
                installed_version: None,
                expected_version: mod_entry.version.clone(),
                installed_sha256: None,
                expected_sha256: mod_entry.sha256.clone(),
            });
        } else {
            missing_mods.push(MissingMod {
                mod_id: mod_entry.id.clone(),
                name: mod_entry.name.clone(),
                expected_version: mod_entry.version.clone(),
                expected_sha256: mod_entry.sha256.clone(),
            });
        }

        for cfg in &mod_entry.configs {
            let norm_target = normalize_rel_path(&cfg.target_rel_path);
            let on_disk_hash = local_state
                .config_hashes
                .get(&norm_target)
                .and_then(|opt| opt.as_deref());

            match (cfg.policy, on_disk_hash) {
                (_, None) => {
                    config_drifts.push(ConfigDrift {
                        mod_id: mod_entry.id.clone(),
                        repo_path: cfg.repo_path.clone(),
                        target_rel_path: norm_target,
                        policy: cfg.policy,
                        reason: ConfigDriftReason::Missing,
                        expected_sha256: cfg.sha256.clone(),
                        actual_sha256: None,
                    });
                }
                (ConfigPolicy::AlwaysSync, Some(actual)) => {
                    if !actual.eq_ignore_ascii_case(&cfg.sha256) {
                        config_drifts.push(ConfigDrift {
                            mod_id: mod_entry.id.clone(),
                            repo_path: cfg.repo_path.clone(),
                            target_rel_path: norm_target,
                            policy: cfg.policy,
                            reason: ConfigDriftReason::HashMismatch,
                            expected_sha256: cfg.sha256.clone(),
                            actual_sha256: Some(actual.to_string()),
                        });
                    }
                }
                (ConfigPolicy::SeedOnce, Some(_)) => {
                    // seed_once intentionally preserves existing local files.
                }
            }
        }
    }

    let manifest_needs_merge = manifest.irr_mod_merger.required
        || manifest.mods.iter().any(|m| {
            m.enabled && m.requires_merge && !ledger.locally_disabled_mods.contains(&m.id)
        });
    let merge_required = manifest_needs_merge
        && expected_merge_fingerprint
            .map_or(true, |expected| ledger.merge_fingerprint.as_deref() != Some(expected));

    let build_mismatch = if local_state.steam_build_id.as_deref()
        != Some(manifest.tested_steam_build_id.as_str())
    {
        Some(BuildMismatch {
            installed_build_id: local_state.steam_build_id.clone(),
            tested_build_id: manifest.tested_steam_build_id.clone(),
        })
    } else {
        None
    };

    let ue4ss_status = match ledger.mods.get(UE4SS_MOD_ID) {
        Some(installed)
            if installed.version == manifest.ue4ss.version
                && installed
                    .sha256
                    .eq_ignore_ascii_case(&manifest.ue4ss.sha256) =>
        {
            Ue4ssStatus::Synced {
                version: installed.version.clone(),
                sha256: installed.sha256.clone(),
            }
        }
        Some(installed) => Ue4ssStatus::Outdated {
            installed_version: installed.version.clone(),
            expected_version: manifest.ue4ss.version.clone(),
            installed_sha256: installed.sha256.clone(),
            expected_sha256: manifest.ue4ss.sha256.clone(),
        },
        None => Ue4ssStatus::Missing {
            expected_version: manifest.ue4ss.version.clone(),
            expected_sha256: manifest.ue4ss.sha256.clone(),
        },
    };

    let ue4ss_compatibility = evaluate_ue4ss_compatibility(manifest);

    let vanilla_mode = ledger.vanilla_mode;
    let is_clean = !vanilla_mode
        && missing_mods.is_empty()
        && outdated_mods.is_empty()
        && locally_disabled_required_mods.is_empty()
        && disabled_mods_to_clean.is_empty()
        && config_drifts.is_empty()
        && !merge_required
        && build_mismatch.is_none()
        && ue4ss_status.is_synced()
        && !ue4ss_compatibility.has_incompatible;

    SyncReport {
        pack_name: manifest.pack_name.clone(),
        pack_version: manifest.pack_version.clone(),
        vanilla_mode,
        missing_mods,
        outdated_mods,
        synced_mod_ids,
        locally_disabled_required_mods,
        locally_disabled_optional_mods,
        disabled_mods_to_clean,
        config_drifts,
        merge_required,
        build_mismatch,
        ue4ss_status,
        ue4ss_compatibility,
        is_clean,
    }
}

/// Inspects on-disk **Synced Config** hashes and `steam_build_id` from `GameInstall`
/// and runs [`compute_sync_report`].
pub fn diff_against_game_install(
    manifest: &SquadPackManifest,
    ledger: &DeploymentLedger,
    install: &GameInstall,
    expected_merge_fingerprint: Option<&str>,
) -> Result<SyncReport, DiffError> {
    let mut config_hashes = BTreeMap::new();

    for mod_entry in manifest
        .mods
        .iter()
        .filter(|m| m.enabled && !ledger.locally_disabled_mods.contains(&m.id))
    {
        for cfg in &mod_entry.configs {
            validate_safe_rel_path("target_rel_path", &cfg.target_rel_path, false)
                .map_err(|_| DiffError::UnsafeConfigPath(cfg.target_rel_path.clone()))?;
            let norm_target = normalize_rel_path(&cfg.target_rel_path);
            let full_path = install.project_dir.join(Path::new(&norm_target));
            let hash = if full_path.is_file() {
                Some(sha256_file(&full_path)?)
            } else {
                None
            };
            config_hashes.insert(norm_target, hash);
        }
    }

    let local_state = LocalSyncState {
        steam_build_id: install.steam_build_id.clone(),
        config_hashes,
    };

    Ok(compute_sync_report(
        manifest,
        ledger,
        &local_state,
        expected_merge_fingerprint,
    ))
}
