use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::sanitize_rel_path;
use crate::layout::AppDataLayout;
use crate::ledger::{DeployedFile, DeploymentLedger};
use crate::platform::GameInstall;
use crate::quarantine::prune_empty_subdirs;
use crate::staging::{sha256_file, StagingError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VanillaReport {
    pub vanilla_mode: bool,
    pub files_affected: Vec<String>,
}

#[derive(Debug, Error)]
pub enum VanillaError {
    #[error("unsafe ledger path: {0}")]
    UnsafePath(String),
    #[error("missing staged or snapshotted restore source for: {0}")]
    MissingRestoreSource(String),
    #[error("hashing error: {0}")]
    Hash(#[from] StagingError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub fn enable_vanilla_mode(
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<VanillaReport, VanillaError> {
    if ledger.vanilla_mode {
        return Ok(VanillaReport {
            vanilla_mode: true,
            files_affected: Vec::new(),
        });
    }

    // Pre-validate all ledger paths and determine snapshot requirements before mutating disk.
    let mut plan: Vec<(String, PathBuf, PathBuf, bool)> = Vec::with_capacity(ledger.files.len());
    let mut stale_missing_without_source: Vec<String> = Vec::new();

    for (rel_path, entry) in &ledger.files {
        let clean_rel = sanitize_ledger_rel_path(rel_path)?;
        let target = install.project_dir.join(&clean_rel);
        if !target.is_file() {
            if entry.source_path.is_none() {
                stale_missing_without_source.push(rel_path.clone());
            }
            continue;
        }

        let needs_snapshot = !staged_source_matches_disk(layout, entry, &target)?;
        plan.push((rel_path.clone(), clean_rel, target, needs_snapshot));
    }

    let snapshot_dir = layout.vanilla_snapshot_dir();
    let mut removed = Vec::with_capacity(plan.len());

    for (rel_path, clean_rel, target, needs_snapshot) in plan {
        if needs_snapshot {
            let snapshot_dst = snapshot_dir.join(&clean_rel);
            if let Some(parent) = snapshot_dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&target, &snapshot_dst)?;
        }

        fs::remove_file(&target)?;
        prune_empty_ancestors(&target, install)?;
        removed.push(rel_path);
    }

    for stale in stale_missing_without_source {
        ledger.files.remove(&stale);
    }

    for root in [&install.mods_dir, &install.logic_mods_dir, &install.ue4ss_dir] {
        if root.exists() {
            prune_empty_subdirs(root)?;
        }
    }

    ledger.vanilla_mode = true;
    Ok(VanillaReport {
        vanilla_mode: true,
        files_affected: removed,
    })
}

pub fn disable_vanilla_mode(
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<VanillaReport, VanillaError> {
    if !ledger.vanilla_mode {
        return Ok(VanillaReport {
            vanilla_mode: false,
            files_affected: Vec::new(),
        });
    }

    let snapshot_dir = layout.vanilla_snapshot_dir();
    let mut plan: Vec<(String, PathBuf, PathBuf)> = Vec::with_capacity(ledger.files.len());

    for (rel_path, entry) in &ledger.files {
        let clean_rel = sanitize_ledger_rel_path(rel_path)?;
        let snapshot_src = snapshot_dir.join(&clean_rel);

        let restore_src = if snapshot_src.is_file() {
            snapshot_src
        } else if let Some(ref staged_rel) = entry.source_path {
            let clean_staged = sanitize_ledger_rel_path(staged_rel)?;
            let staged_abs = layout.root().join(clean_staged);
            if staged_abs.is_file() {
                staged_abs
            } else {
                return Err(VanillaError::MissingRestoreSource(rel_path.clone()));
            }
        } else {
            return Err(VanillaError::MissingRestoreSource(rel_path.clone()));
        };

        let dst = install.project_dir.join(&clean_rel);
        plan.push((rel_path.clone(), restore_src, dst));
    }

    let mut restored = Vec::with_capacity(plan.len());
    for (rel_path, src, dst) in plan {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&src, &dst)?;
        restored.push(rel_path);
    }

    if snapshot_dir.exists() {
        fs::remove_dir_all(&snapshot_dir)?;
    }

    ledger.vanilla_mode = false;
    Ok(VanillaReport {
        vanilla_mode: false,
        files_affected: restored,
    })
}

fn staged_source_matches_disk(
    layout: &AppDataLayout,
    entry: &DeployedFile,
    deployed_file: &Path,
) -> Result<bool, VanillaError> {
    let Some(ref staged_rel) = entry.source_path else {
        return Ok(false);
    };
    let clean_staged = sanitize_ledger_rel_path(staged_rel)?;
    let staged_abs = layout.root().join(clean_staged);
    if !staged_abs.is_file() {
        return Ok(false);
    }
    Ok(sha256_file(&staged_abs)? == sha256_file(deployed_file)?)
}

fn sanitize_ledger_rel_path(raw: &str) -> Result<PathBuf, VanillaError> {
    let clean = sanitize_rel_path(Path::new(raw))
        .map_err(|_| VanillaError::UnsafePath(raw.to_string()))?;
    if clean.as_os_str().is_empty() {
        return Err(VanillaError::UnsafePath(raw.to_string()));
    }
    Ok(clean)
}

fn prune_empty_ancestors(removed_file: &Path, install: &GameInstall) -> io::Result<()> {
    let stop_dirs = [
        install.project_dir.as_path(),
        install.paks_dir.as_path(),
        install.mods_dir.as_path(),
        install.logic_mods_dir.as_path(),
        install.ue4ss_dir.as_path(),
    ];

    let mut current = removed_file.parent();
    while let Some(dir) = current {
        if stop_dirs.contains(&dir) || !dir.starts_with(&install.project_dir) {
            break;
        }
        if dir.is_dir() && fs::read_dir(dir)?.next().is_none() {
            fs::remove_dir(dir)?;
            current = dir.parent();
        } else {
            break;
        }
    }
    Ok(())
}
