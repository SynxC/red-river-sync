use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ledger::DeploymentLedger;
use crate::platform::GameInstall;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineReport {
    pub backup_dir: PathBuf,
    pub quarantined_files: Vec<PathBuf>,
}

#[derive(Debug, Error)]
pub enum QuarantineError {
    #[error("file path is outside game project directory: {0}")]
    OutsideProjectDir(PathBuf),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub fn detect_unmanaged_files(
    install: &GameInstall,
    ledger: &DeploymentLedger,
) -> Result<Vec<PathBuf>, QuarantineError> {
    let scan_roots = [&install.mods_dir, &install.logic_mods_dir, &install.ue4ss_dir];
    let mut unmanaged = Vec::new();

    for root in scan_roots {
        if !root.exists() {
            continue;
        }
        collect_unmanaged_recursive(root, &install.project_dir, ledger, &mut unmanaged)?;
    }

    // Also check for a pre-existing UE4SS proxy DLL (Binaries/Win64/dwmapi.dll)
    if let Some(win64_dir) = install.ue4ss_dir.parent() {
        let proxy_dll = win64_dir.join("dwmapi.dll");
        if proxy_dll.is_file() {
            let rel = proxy_dll
                .strip_prefix(&install.project_dir)
                .map_err(|_| QuarantineError::OutsideProjectDir(proxy_dll.clone()))?;
            if !ledger.contains_rel_path(rel) {
                unmanaged.push(rel.to_path_buf());
            }
        }
    }

    unmanaged.sort();
    Ok(unmanaged)
}

pub fn quarantine_unmanaged_files(
    install: &GameInstall,
    ledger: &DeploymentLedger,
    backup_root: &Path,
) -> Result<QuarantineReport, QuarantineError> {
    let unmanaged = detect_unmanaged_files(install, ledger)?;
    quarantine_rel_paths(install, &unmanaged, backup_root)
}

/// Quarantines only the intersection of `requested_rel_paths` and currently unmanaged
/// files in `install`, ensuring tracked ledger files or unrequested paths are never moved.
pub fn quarantine_selected_unmanaged_files(
    install: &GameInstall,
    ledger: &DeploymentLedger,
    requested_rel_paths: &[String],
    backup_root: &Path,
) -> Result<QuarantineReport, QuarantineError> {
    let unmanaged = detect_unmanaged_files(install, ledger)?;
    let requested_set: std::collections::HashSet<String> = requested_rel_paths
        .iter()
        .map(|p| crate::ledger::normalize_rel_path(p).to_ascii_lowercase())
        .collect();

    let selected: Vec<PathBuf> = unmanaged
        .into_iter()
        .filter(|rel| {
            requested_set.contains(&crate::ledger::normalize_rel_path(rel).to_ascii_lowercase())
        })
        .collect();

    quarantine_rel_paths(install, &selected, backup_root)
}

fn quarantine_rel_paths(
    install: &GameInstall,
    rel_paths: &[PathBuf],
    backup_root: &Path,
) -> Result<QuarantineReport, QuarantineError> {
    if rel_paths.is_empty() {
        return Ok(QuarantineReport {
            backup_dir: backup_root.to_path_buf(),
            quarantined_files: Vec::new(),
        });
    }

    let mut quarantined = Vec::with_capacity(rel_paths.len());
    for rel_path in rel_paths {
        let src = install.project_dir.join(rel_path);
        let dst = backup_root.join(rel_path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        move_file(&src, &dst)?;
        quarantined.push(rel_path.clone());
    }

    for root in [&install.mods_dir, &install.logic_mods_dir, &install.ue4ss_dir] {
        if root.exists() {
            prune_empty_subdirs(root)?;
        }
    }

    Ok(QuarantineReport {
        backup_dir: backup_root.to_path_buf(),
        quarantined_files: quarantined,
    })
}

pub fn list_quarantined_files(backup_root: &Path) -> Result<Vec<PathBuf>, QuarantineError> {
    if !backup_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    collect_files_recursive(backup_root, backup_root, &mut files)?;
    files.sort();
    Ok(files)
}

pub fn restore_quarantined_files(
    install: &GameInstall,
    backup_root: &Path,
) -> Result<QuarantineReport, QuarantineError> {
    let files = list_quarantined_files(backup_root)?;
    if files.is_empty() {
        return Ok(QuarantineReport {
            backup_dir: backup_root.to_path_buf(),
            quarantined_files: Vec::new(),
        });
    }

    let mut restored = Vec::with_capacity(files.len());
    for rel_path in files {
        let src = backup_root.join(&rel_path);
        let dst = install.project_dir.join(&rel_path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        move_file(&src, &dst)?;
        restored.push(rel_path);
    }

    prune_empty_subdirs(backup_root)?;

    Ok(QuarantineReport {
        backup_dir: backup_root.to_path_buf(),
        quarantined_files: restored,
    })
}

fn collect_files_recursive(
    dir: &Path,
    base: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), QuarantineError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files_recursive(&path, base, out)?;
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|_| QuarantineError::OutsideProjectDir(path.clone()))?;
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

fn move_file(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
            fs::copy(src, dst)?;
            fs::remove_file(src)?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn prune_empty_subdirs(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            prune_empty_subdirs(&path)?;
            if fs::read_dir(&path)?.next().is_none() {
                fs::remove_dir(&path)?;
            }
        }
    }
    Ok(())
}

fn collect_unmanaged_recursive(
    dir: &Path,
    project_dir: &Path,
    ledger: &DeploymentLedger,
    out: &mut Vec<PathBuf>,
) -> Result<(), QuarantineError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_unmanaged_recursive(&path, project_dir, ledger, out)?;
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(project_dir)
                .map_err(|_| QuarantineError::OutsideProjectDir(path.clone()))?;
            if !ledger.contains_rel_path(rel) {
                out.push(rel.to_path_buf());
            }
        }
    }

    Ok(())
}
