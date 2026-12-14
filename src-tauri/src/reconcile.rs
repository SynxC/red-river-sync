use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::UE4SS_MOD_ID;
use crate::layout::AppDataLayout;
use crate::ledger::{ledger_io_lock, DeploymentLedger, LedgerError, SHARED_MOD_ID};
use crate::manifest::SquadPackManifest;
use crate::merger::{IRR_MOD_MERGER_MOD_ID, MERGED_PAK_BASENAME};
use crate::platform::GameInstall;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileReport {
    /// Tracked file paths removed from `ledger.files` because they no longer exist on disk.
    pub removed_files: Vec<String>,
    /// Mod IDs removed from `ledger.mods` because one or more owned files (or UE4SS binaries) were missing.
    pub dropped_mods: Vec<String>,
    /// True if `ledger.merge_fingerprint` was cleared because a **Merge Input** mod or merged `.pak` was missing.
    pub cleared_merge_fingerprint: bool,
}

impl ReconcileReport {
    pub fn changed(&self) -> bool {
        !self.removed_files.is_empty()
            || !self.dropped_mods.is_empty()
            || self.cleared_merge_fingerprint
    }
}

/// Reconciles the **Deployment Ledger** against the game directory using fast `stat`
/// (`Path::is_file`) checks without hashing.
///
/// No-ops while **Vanilla Mode** is active. Removes missing paths from `ledger.files`,
/// drops `ledger.mods[mod_id]` for any non-shared mod missing one or more owned files
/// (clearing `ledger.merge_fingerprint` when that mod has `requires_merge: true`),
/// drops `ledger.mods["ue4ss"]` if `Binaries/Win64/dwmapi.dll` or `Binaries/Win64/ue4ss/UE4SS.dll`
/// is missing, and clears `ledger.merge_fingerprint` if `pakchunk999-irrmm_P.pak` is missing.
pub fn reconcile_ledger_with_disk(
    install: &GameInstall,
    manifest: Option<&SquadPackManifest>,
    ledger: &mut DeploymentLedger,
) -> ReconcileReport {
    let mut report = ReconcileReport::default();
    if ledger.vanilla_mode {
        return report;
    }

    let mut missing_files = Vec::new();
    let mut affected_mod_ids: BTreeSet<String> = BTreeSet::new();

    for (rel_path, entry) in &ledger.files {
        if !install.project_dir.join(rel_path).is_file() {
            missing_files.push(rel_path.clone());
            if !entry.shared && entry.mod_id != SHARED_MOD_ID {
                affected_mod_ids.insert(entry.mod_id.clone());
            }
        }
    }

    for rel_path in &missing_files {
        ledger.files.remove(rel_path);
    }
    report.removed_files = missing_files;

    for mod_id in &affected_mod_ids {
        if ledger.mods.remove(mod_id).is_some() {
            report.dropped_mods.push(mod_id.clone());
        }

        let requires_merge = manifest.is_some_and(|m| {
            m.mods
                .iter()
                .any(|entry| entry.id == *mod_id && entry.requires_merge)
        });
        if (requires_merge || mod_id == IRR_MOD_MERGER_MOD_ID) && ledger.merge_fingerprint.is_some()
        {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }
    }

    if ledger.mods.contains_key(UE4SS_MOD_ID) {
        let dwmapi_present = install
            .ue4ss_dir
            .parent()
            .is_some_and(|win64| win64.join("dwmapi.dll").is_file());
        let ue4ss_dll_present = install.ue4ss_dir.join("UE4SS.dll").is_file();
        if !dwmapi_present || !ue4ss_dll_present {
            ledger.mods.remove(UE4SS_MOD_ID);
            report.dropped_mods.push(UE4SS_MOD_ID.to_string());
        }
    }

    if ledger.merge_fingerprint.is_some() {
        let merged_pak = install
            .paks_dir
            .join(format!("{MERGED_PAK_BASENAME}.pak"));
        if !merged_pak.is_file() {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }
    }

    report.dropped_mods.sort();
    report
}

#[derive(Debug, Error)]
pub enum MaintenanceError {
    #[error("Cannot run maintenance operations while Vanilla Mode is active.")]
    VanillaModeActive,
    #[error("Deployment Ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClearArchiveCacheReport {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetModTrackingReport {
    pub removed_ledger: bool,
    pub removed_staged_files: usize,
    pub freed_bytes: u64,
}

fn measure_directory_files(dir: &Path) -> io::Result<(usize, u64)> {
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];

    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            }
        }
    }

    Ok((file_count, total_bytes))
}

fn clear_directory_contents(dir: &Path) -> Result<(usize, u64), MaintenanceError> {
    if !dir.exists() {
        return Ok((0, 0));
    }

    let (removed_files, freed_bytes) = if dir.is_dir() {
        measure_directory_files(dir)?
    } else {
        let len = fs::metadata(dir)?.len();
        (1, len)
    };

    if dir.is_dir() {
        fs::remove_dir_all(dir)?;
    } else {
        fs::remove_file(dir)?;
    }

    Ok((removed_files, freed_bytes))
}

/// Deletes cached downloaded archives under `layout.archives_dir()` while keeping
/// the **Deployment Ledger**, **Staging Area**, `settings.json`, and `backups/` intact.
/// Refuses while **Vanilla Mode** is active.
pub fn clear_archive_cache_in_layout(
    layout: &AppDataLayout,
) -> Result<ClearArchiveCacheReport, MaintenanceError> {
    let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let ledger = DeploymentLedger::load(&layout.ledger_path())?;
    if ledger.vanilla_mode {
        return Err(MaintenanceError::VanillaModeActive);
    }

    let (removed_files, freed_bytes) = clear_directory_contents(&layout.archives_dir())?;

    Ok(ClearArchiveCacheReport {
        removed_files,
        freed_bytes,
    })
}

/// Deletes `ledger.json` and the **Staging Area** (`staged/`) while preserving
/// `settings.json`, `backups/`, and cached archives under `archives/`.
/// Refuses while **Vanilla Mode** is active.
pub fn reset_mod_tracking_in_layout(
    layout: &AppDataLayout,
) -> Result<ResetModTrackingReport, MaintenanceError> {
    let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let ledger = DeploymentLedger::load(&layout.ledger_path())?;
    if ledger.vanilla_mode {
        return Err(MaintenanceError::VanillaModeActive);
    }

    let mut report = ResetModTrackingReport::default();

    let ledger_path = layout.ledger_path();
    if ledger_path.exists() {
        fs::remove_file(&ledger_path)?;
        report.removed_ledger = true;
    }

    let (removed_staged_files, freed_bytes) = clear_directory_contents(&layout.staged_root())?;
    report.removed_staged_files = removed_staged_files;
    report.freed_bytes = freed_bytes;

    Ok(report)
}
