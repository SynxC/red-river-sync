use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::deploy::{
    collect_files_recursive, copy_and_record_file, copy_tree_and_record, ensure_not_vanilla_mode,
    resolve_staged_source, DeployError,
};
use crate::layout::AppDataLayout;
use crate::ledger::{normalize_rel_path, DeploymentLedger};
use crate::platform::GameInstall;
use crate::quarantine::prune_empty_subdirs;
use crate::staging::sha256_file;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PakTarget {
    PaksMods,
    LogicMods,
}

impl PakTarget {
    fn target_dir<'a>(&self, install: &'a GameInstall) -> &'a Path {
        match self {
            PakTarget::PaksMods => &install.paks_dir,
            PakTarget::LogicMods => &install.logic_mods_dir,
        }
    }
}

/// Returns `true` if `stem` (filename without extension) matches a vanilla *Incursion Red River*
/// PAK asset (`global.*`, `pakchunk0*`, `*-Windows.*`, `*-WindowsNoEditor.*`) or an
/// **IRR Mod Merger** output (`pakchunk999-irrmm*`). Comparison is ASCII case-insensitive.
pub fn is_vanilla_or_merged_pak_stem(stem: &str) -> bool {
    let stem_lower = stem.to_ascii_lowercase();
    stem_lower == "global"
        || stem_lower.starts_with("pakchunk0")
        || stem_lower.starts_with("pakchunk999-irrmm")
        || stem_lower.ends_with("-windows")
        || stem_lower.ends_with("-windowsnoeditor")
}

fn is_protected_pak_path(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(is_vanilla_or_merged_pak_stem)
        .unwrap_or(false)
}

pub(crate) fn is_pak_asset(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pak" | "ucas" | "utoc"))
        .unwrap_or(false)
}

pub fn deploy_pak_mod(
    install: &GameInstall,
    layout: &AppDataLayout,
    staged_dir: &Path,
    from: &Path,
    target: PakTarget,
    mod_id: &str,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    ensure_not_vanilla_mode(ledger)?;

    let source = resolve_staged_source(staged_dir, from)?;
    if !source.exists() {
        return Err(DeployError::SourceNotFound(source));
    }

    let target_dir = target.target_dir(install);

    if source.is_file() {
        if !is_pak_asset(&source) {
            return Err(DeployError::UnsupportedFile(source));
        }
        if target == PakTarget::PaksMods && is_protected_pak_path(&source) {
            return Err(DeployError::ProtectedPakFile(source));
        }
        let file_name = source
            .file_name()
            .ok_or_else(|| DeployError::UnsafePath(source.clone()))?;
        let dst = target_dir.join(file_name);
        let rel = copy_and_record_file(&source, &dst, &install.project_dir, layout, mod_id, ledger)?;
        return Ok(vec![rel]);
    }

    if target == PakTarget::PaksMods {
        return deploy_flat_paks_dir(&source, target_dir, &install.project_dir, layout, mod_id, ledger);
    }

    let deployed = copy_tree_and_record(
        &source,
        target_dir,
        &install.project_dir,
        layout,
        mod_id,
        ledger,
        is_pak_asset,
    )?;

    if deployed.is_empty() {
        return Err(DeployError::NoMatchingFiles(source));
    }

    Ok(deployed)
}

fn deploy_flat_paks_dir(
    src_root: &Path,
    dst_dir: &Path,
    project_dir: &Path,
    layout: &AppDataLayout,
    mod_id: &str,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    let mut files = Vec::new();
    collect_files_recursive(src_root, &mut files)?;

    let pak_files: Vec<PathBuf> = files.into_iter().filter(|p| is_pak_asset(p)).collect();
    if pak_files.is_empty() {
        return Err(DeployError::NoMatchingFiles(src_root.to_path_buf()));
    }

    // Pre-validate every file before touching disk or ledger so collisions/protected stems fail atomically.
    let mut seen_names_lower: HashSet<String> = HashSet::with_capacity(pak_files.len());
    let mut plan: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(pak_files.len());

    for src_file in pak_files {
        let file_name = src_file
            .file_name()
            .ok_or_else(|| DeployError::UnsafePath(src_file.clone()))?;
        let file_name_str = file_name.to_string_lossy();
        if is_protected_pak_path(&src_file) {
            return Err(DeployError::ProtectedPakFile(src_file));
        }
        let lower = file_name_str.to_ascii_lowercase();
        if !seen_names_lower.insert(lower) {
            return Err(DeployError::FilenameCollision(file_name_str.into_owned()));
        }
        plan.push((src_file.clone(), dst_dir.join(file_name)));
    }

    let mut deployed = Vec::with_capacity(plan.len());
    for (src_file, dst) in plan {
        deployed.push(copy_and_record_file(
            &src_file,
            &dst,
            project_dir,
            layout,
            mod_id,
            ledger,
        )?);
    }

    deployed.sort();
    Ok(deployed)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyPakMigrationReport {
    /// Pairs of `(old_rel_path, new_rel_path)` migrated from `Content/Paks/~mods/` into `Content/Paks/`.
    pub migrated_files: Vec<(String, String)>,
    /// Legacy tracked paths skipped safely due to a protected vanilla/merged stem or destination conflict.
    pub skipped_files: Vec<String>,
    /// True if `Content/Paks/~mods/` was empty after migration and removed.
    pub removed_mods_dir: bool,
    /// True if `ledger.merge_fingerprint` was cleared so the user is prompted to re-run **IRR Mod Merger**.
    pub cleared_merge_fingerprint: bool,
}

impl LegacyPakMigrationReport {
    pub fn changed(&self) -> bool {
        !self.migrated_files.is_empty() || self.cleared_merge_fingerprint
    }
}

/// Migrates ledger-tracked `.pak`/`.ucas`/`.utoc` files from legacy `Content/Paks/~mods/`
/// up to flat `Content/Paks/<filename>` so **IRR Mod Merger** sees every PAK mod.
///
/// No-ops while **Vanilla Mode** is active. Skips safely if a filename matches a vanilla/merged
/// PAK stem or would overwrite a different existing file at the destination. Prunes empty
/// subdirectories under `~mods/` and removes `~mods/` itself when empty, and clears
/// `ledger.merge_fingerprint` when at least one file migrated.
pub fn migrate_legacy_paks_mods_to_paks_dir(
    install: &GameInstall,
    ledger: &mut DeploymentLedger,
) -> Result<LegacyPakMigrationReport, DeployError> {
    let mut report = LegacyPakMigrationReport::default();
    if ledger.vanilla_mode {
        return Ok(report);
    }

    let mods_prefix = rel_dir_prefix(&install.mods_dir, &install.project_dir);
    let paks_prefix = rel_dir_prefix(&install.paks_dir, &install.project_dir);
    if mods_prefix.is_empty() || paks_prefix.is_empty() {
        return Ok(report);
    }

    let candidate_keys: Vec<String> = ledger
        .files
        .keys()
        .filter(|rel| {
            starts_with_ignore_ascii_case(rel, &mods_prefix) && is_pak_asset(Path::new(rel))
        })
        .cloned()
        .collect();

    if candidate_keys.is_empty() {
        return Ok(report);
    }

    let mut tracked_lower: HashSet<String> = ledger
        .files
        .keys()
        .map(|k| k.to_ascii_lowercase())
        .collect();

    for old_rel in candidate_keys {
        let Some(entry) = ledger.files.get(&old_rel).cloned() else {
            continue;
        };

        let old_path = Path::new(&old_rel);
        let Some(file_name) = old_path.file_name().and_then(|n| n.to_str()) else {
            report.skipped_files.push(old_rel);
            continue;
        };

        if is_protected_pak_path(old_path) {
            report.skipped_files.push(old_rel);
            continue;
        }

        let new_rel = format!("{paks_prefix}{file_name}");
        let new_rel_lower = new_rel.to_ascii_lowercase();
        if tracked_lower.contains(&new_rel_lower) {
            report.skipped_files.push(old_rel);
            continue;
        }

        let src_disk = install.project_dir.join(&old_rel);
        let dst_disk = install.project_dir.join(&new_rel);

        if src_disk.is_file() {
            if dst_disk.exists() {
                if dst_disk.is_file() && sha256_file(&dst_disk)? == sha256_file(&src_disk)? {
                    fs::remove_file(&src_disk)?;
                } else {
                    report.skipped_files.push(old_rel);
                    continue;
                }
            } else {
                fs::create_dir_all(&install.paks_dir)?;
                move_file_with_fallback(&src_disk, &dst_disk)?;
            }
        } else if dst_disk.is_file()
            && sha256_file(&dst_disk)?.eq_ignore_ascii_case(&entry.sha256)
        {
            // File was already moved to Content/Paks/<filename> with identical content; update ledger key.
        } else {
            // Missing on disk — leave intact for reconciliation to report cleanly.
            continue;
        }

        ledger.files.remove(&old_rel);
        ledger.files.insert(new_rel.clone(), entry);
        tracked_lower.remove(&old_rel.to_ascii_lowercase());
        tracked_lower.insert(new_rel_lower);
        report.migrated_files.push((old_rel, new_rel));
    }

    if !report.migrated_files.is_empty() {
        if ledger.merge_fingerprint.is_some() {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }

        if install.mods_dir.is_dir() {
            prune_empty_subdirs(&install.mods_dir)?;
            if fs::read_dir(&install.mods_dir)?.next().is_none() {
                fs::remove_dir(&install.mods_dir)?;
                report.removed_mods_dir = true;
            }
        }
    }

    Ok(report)
}

fn rel_dir_prefix(dir: &Path, project_dir: &Path) -> String {
    let Ok(rel) = dir.strip_prefix(project_dir) else {
        return String::new();
    };
    let mut norm = normalize_rel_path(rel);
    if !norm.is_empty() && !norm.ends_with('/') {
        norm.push('/');
    }
    norm
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack.len() >= prefix.len()
        && haystack.is_char_boundary(prefix.len())
        && haystack[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn move_file_with_fallback(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst)?;
            fs::remove_file(src)?;
            Ok(())
        }
    }
}
