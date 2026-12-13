use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{
    deploy_lua_mod, deploy_pak_mod, DeployError, LuaModSpec, PakTarget,
};
use crate::intake::{derive_lua_mod_folder_name, stage_and_deploy_mod, IntakeError};
use crate::layout::AppDataLayout;
use crate::ledger::{normalize_rel_path, DeployedFile, DeploymentLedger, LedgerError};
use crate::manifest::{InstallTarget, ModEntry, SquadPackManifest};
use crate::mods_txt::{ModsTxt, ModsTxtError};
use crate::platform::GameInstall;
use crate::staging::{sha256_file, StagingError};

#[derive(Debug, Error)]
pub enum ModToggleError {
    #[error("Cannot modify mod states while Vanilla Mode is active.")]
    VanillaModeActive,
    #[error("Mod Entry '{0}' was not found in the active Squad Pack.")]
    ModNotFound(String),
    #[error("Mod Entry '{0}' is disabled by the Curator in this Squad Pack and cannot be enabled locally.")]
    ModDisabledInPack(String),
    #[error("unsafe relative path: {0}")]
    UnsafePath(String),
    #[error("deployment error: {0}")]
    Deploy(#[from] DeployError),
    #[error("intake error: {0}")]
    Intake(#[from] IntakeError),
    #[error("mods.txt error: {0}")]
    ModsTxt(#[from] ModsTxtError),
    #[error("ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("hashing error: {0}")]
    Hash(#[from] StagingError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalModToggleStatus {
    Disabled,
    RestoredFromStaging,
    RestoredFromArchive,
    NeedsInstall,
    AlreadyInState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalModToggleReport {
    pub mod_id: String,
    pub enabled: bool,
    pub status: LocalModToggleStatus,
    pub files_affected: Vec<String>,
    pub cleared_merge_fingerprint: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanDisabledModsReport {
    pub cleaned_mod_ids: Vec<String>,
    pub removed_files: Vec<String>,
    pub cleared_merge_fingerprint: bool,
}

fn stop_dirs_for_install(install: &GameInstall) -> Vec<PathBuf> {
    vec![
        install.project_dir.clone(),
        install.paks_dir.clone(),
        install.mods_dir.clone(),
        install.logic_mods_dir.clone(),
        install.ue4ss_dir.clone(),
        install.ue4ss_dir.join("Mods"),
    ]
}

fn prune_empty_ancestors(start_dir: &Path, stop_dirs: &[PathBuf]) {
    let mut current = Some(start_dir);
    while let Some(dir) = current {
        if stop_dirs.iter().any(|stop| stop == dir) {
            break;
        }
        let is_empty = fs::read_dir(dir)
            .map(|mut it| it.next().is_none())
            .unwrap_or(false);
        if !is_empty {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

fn sanitize_safe_rel_path(raw: &str) -> Result<PathBuf, ModToggleError> {
    if raw.is_empty() {
        return Err(ModToggleError::UnsafePath(raw.to_string()));
    }
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    let mut has_normal = false;
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                clean.push(part);
                has_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ModToggleError::UnsafePath(raw.to_string()));
            }
        }
    }
    if !has_normal {
        return Err(ModToggleError::UnsafePath(raw.to_string()));
    }
    Ok(clean)
}

fn ue4ss_mods_rel_prefix(install: &GameInstall) -> Option<String> {
    let ue4ss_mods_dir = install.ue4ss_dir.join("Mods");
    ue4ss_mods_dir
        .strip_prefix(&install.project_dir)
        .ok()
        .map(|rel| {
            let mut prefix = normalize_rel_path(rel);
            if !prefix.is_empty() && !prefix.ends_with('/') {
                prefix.push('/');
            }
            prefix
        })
}

fn collect_ue4ss_folders(
    mod_entry: &ModEntry,
    owned_rel_paths: &[String],
    install: &GameInstall,
) -> BTreeMap<String, bool> {
    // Map folder name -> whether it should be enabled in mods.txt when active.
    let mut folders: BTreeMap<String, bool> = BTreeMap::new();

    for rule in &mod_entry.install_rules {
        if rule.to == InstallTarget::Ue4ssMods {
            let folder = derive_lua_mod_folder_name(&rule.from, &mod_entry.id);
            let enable = rule.enable_in_mods_txt.unwrap_or(true);
            folders.insert(folder, enable);
        }
    }

    if let Some(prefix) = ue4ss_mods_rel_prefix(install) {
        let prefix_lower = prefix.to_ascii_lowercase();
        for rel in owned_rel_paths {
            let norm = normalize_rel_path(rel);
            if norm.to_ascii_lowercase().starts_with(&prefix_lower) {
                let rest = &norm[prefix.len()..];
                if let Some((folder, _)) = rest.split_once('/') {
                    if !folder.is_empty() && !folder.eq_ignore_ascii_case("shared") {
                        folders.entry(folder.to_string()).or_insert(true);
                    }
                }
            }
        }
    }

    folders
}

fn record_mods_txt_shared(
    install: &GameInstall,
    mods_txt_path: &Path,
    ledger: &mut DeploymentLedger,
) -> Result<(), ModToggleError> {
    if !mods_txt_path.is_file() {
        return Ok(());
    }
    if let Ok(rel) = mods_txt_path.strip_prefix(&install.project_dir) {
        let sha256 = sha256_file(mods_txt_path)?;
        ledger.record_file(normalize_rel_path(rel), DeployedFile::new_shared(sha256));
    }
    Ok(())
}

/// Toggles a **Mod Entry** locally on or off for this player while keeping the
/// **Staging Area** intact for instant re-enable.
///
/// Refuses while **Vanilla Mode** is active.
pub fn set_local_mod_enabled(
    manifest: &SquadPackManifest,
    mod_id: &str,
    enabled: bool,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<LocalModToggleReport, ModToggleError> {
    if ledger.vanilla_mode {
        return Err(ModToggleError::VanillaModeActive);
    }

    let mod_entry = manifest
        .mods
        .iter()
        .find(|m| m.id == mod_id)
        .ok_or_else(|| ModToggleError::ModNotFound(mod_id.to_string()))?;

    if enabled {
        enable_local_mod(mod_entry, install, layout, ledger)
    } else {
        disable_local_mod(mod_entry, install, ledger)
    }
}

fn disable_local_mod(
    mod_entry: &ModEntry,
    install: &GameInstall,
    ledger: &mut DeploymentLedger,
) -> Result<LocalModToggleReport, ModToggleError> {
    let mod_id = mod_entry.id.as_str();
    let owned: Vec<(String, DeployedFile)> = ledger
        .files
        .iter()
        .filter(|(_, entry)| entry.is_owned_by(mod_id))
        .map(|(rel, entry)| (rel.clone(), entry.clone()))
        .collect();

    let already_disabled = ledger.locally_disabled_mods.contains(mod_id);
    if already_disabled && owned.is_empty() {
        return Ok(LocalModToggleReport {
            mod_id: mod_id.to_string(),
            enabled: false,
            status: LocalModToggleStatus::AlreadyInState,
            files_affected: Vec::new(),
            cleared_merge_fingerprint: false,
        });
    }

    let stop_dirs = stop_dirs_for_install(install);
    let mut snapshot: BTreeMap<String, DeployedFile> = BTreeMap::new();
    let mut removed_paths: Vec<String> = Vec::with_capacity(owned.len());

    for (rel_path, entry) in owned {
        let safe_rel = sanitize_safe_rel_path(&rel_path)?;
        let abs_path = install.project_dir.join(&safe_rel);
        match fs::remove_file(&abs_path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(ModToggleError::Io(err)),
        }
        if let Some(parent) = abs_path.parent() {
            prune_empty_ancestors(parent, &stop_dirs);
        }
        ledger.files.remove(&rel_path);
        removed_paths.push(rel_path.clone());
        snapshot.insert(rel_path, entry);
    }

    if !snapshot.is_empty() {
        ledger
            .disabled_mod_files
            .insert(mod_id.to_string(), snapshot);
    }

    let ue4ss_folders = collect_ue4ss_folders(mod_entry, &removed_paths, install);
    if !ue4ss_folders.is_empty() {
        let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
        if mods_txt_path.is_file() {
            let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
            let mut changed = false;
            for folder in ue4ss_folders.keys() {
                if mods_txt.is_enabled(folder) != Some(false) {
                    mods_txt.set_mod(folder, false);
                    changed = true;
                }
            }
            if changed {
                mods_txt.save(&mods_txt_path)?;
                record_mods_txt_shared(install, &mods_txt_path, ledger)?;
            }
        }
    }

    ledger.locally_disabled_mods.insert(mod_id.to_string());

    let mut cleared_merge_fingerprint = false;
    if mod_entry.requires_merge && ledger.merge_fingerprint.is_some() {
        ledger.merge_fingerprint = None;
        cleared_merge_fingerprint = true;
    }

    removed_paths.sort();
    Ok(LocalModToggleReport {
        mod_id: mod_id.to_string(),
        enabled: false,
        status: LocalModToggleStatus::Disabled,
        files_affected: removed_paths,
        cleared_merge_fingerprint,
    })
}

fn enable_local_mod(
    mod_entry: &ModEntry,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<LocalModToggleReport, ModToggleError> {
    if !mod_entry.enabled {
        return Err(ModToggleError::ModDisabledInPack(mod_entry.id.clone()));
    }

    let mod_id = mod_entry.id.as_str();
    let was_disabled = ledger.locally_disabled_mods.remove(mod_id);
    let saved_files = ledger.disabled_mod_files.remove(mod_id);

    if !was_disabled && saved_files.is_none() {
        return Ok(LocalModToggleReport {
            mod_id: mod_id.to_string(),
            enabled: true,
            status: LocalModToggleStatus::AlreadyInState,
            files_affected: Vec::new(),
            cleared_merge_fingerprint: false,
        });
    }

    let mut cleared_merge_fingerprint = false;
    let mut clear_merge_if_needed = |ledger: &mut DeploymentLedger| {
        if mod_entry.requires_merge && ledger.merge_fingerprint.is_some() {
            ledger.merge_fingerprint = None;
            cleared_merge_fingerprint = true;
        }
    };

    // Priority 1: Restore directly from the saved per-file snapshot (covers both
    // archive-installed and adopted mods instantaneously without re-extraction).
    if let Some(ref snapshot) = saved_files {
        if !snapshot.is_empty() && all_snapshot_sources_present(snapshot, layout) {
            let mut restored_paths = Vec::with_capacity(snapshot.len());
            for (rel_path, entry) in snapshot {
                let safe_dst_rel = sanitize_safe_rel_path(rel_path)?;
                let src_rel = entry
                    .source_path
                    .as_deref()
                    .ok_or_else(|| ModToggleError::UnsafePath(rel_path.clone()))?;
                let safe_src_rel = sanitize_safe_rel_path(src_rel)?;
                let src_abs = layout.root().join(&safe_src_rel);
                let dst_abs = install.project_dir.join(&safe_dst_rel);

                if let Some(parent) = dst_abs.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src_abs, &dst_abs)?;

                let sha256 = sha256_file(&dst_abs)?;
                ledger.record_file(
                    rel_path,
                    DeployedFile {
                        mod_id: mod_entry.id.clone(),
                        sha256,
                        source_path: entry.source_path.clone(),
                        shared: false,
                    },
                );
                restored_paths.push(rel_path.clone());
            }

            restore_ue4ss_mods_txt(mod_entry, &restored_paths, install, ledger)?;
            clear_merge_if_needed(ledger);
            restored_paths.sort();

            return Ok(LocalModToggleReport {
                mod_id: mod_id.to_string(),
                enabled: true,
                status: LocalModToggleStatus::RestoredFromStaging,
                files_affected: restored_paths,
                cleared_merge_fingerprint,
            });
        }
    }

    // Priority 2: Re-deploy from existing staged directory for the pinned version via install_rules.
    let staged_dir = layout.staged_dir(&mod_entry.id, &mod_entry.version);
    if staged_dir.is_dir() && !mod_entry.install_rules.is_empty() {
        if let Ok(restored_paths) =
            redeploy_from_staged_dir(mod_entry, &staged_dir, install, layout, ledger)
        {
            ledger.record_mod(
                &mod_entry.id,
                &mod_entry.version,
                mod_entry.sha256.trim().to_ascii_lowercase(),
            );
            clear_merge_if_needed(ledger);
            return Ok(LocalModToggleReport {
                mod_id: mod_id.to_string(),
                enabled: true,
                status: LocalModToggleStatus::RestoredFromStaging,
                files_affected: restored_paths,
                cleared_merge_fingerprint,
            });
        }
    }

    // Priority 3: Re-deploy from cached archive under archives/<sha256> if present and valid.
    let expected_sha = mod_entry.sha256.trim().to_ascii_lowercase();
    let cached_archive = layout.archives_dir().join(&expected_sha);
    if cached_archive.is_file() {
        if let Ok(actual_sha) = sha256_file(&cached_archive) {
            if actual_sha == expected_sha {
                let intake = stage_and_deploy_mod(
                    &cached_archive,
                    &actual_sha,
                    mod_entry,
                    install,
                    layout,
                    ledger,
                )?;
                clear_merge_if_needed(ledger);
                return Ok(LocalModToggleReport {
                    mod_id: mod_id.to_string(),
                    enabled: true,
                    status: LocalModToggleStatus::RestoredFromArchive,
                    files_affected: intake.deployed_files,
                    cleared_merge_fingerprint,
                });
            }
        }
    }

    // Priority 4: Never staged and no cached archive -> drop ledger.mods entry so diff marks Missing.
    ledger.mods.remove(mod_id);
    clear_merge_if_needed(ledger);

    Ok(LocalModToggleReport {
        mod_id: mod_id.to_string(),
        enabled: true,
        status: LocalModToggleStatus::NeedsInstall,
        files_affected: Vec::new(),
        cleared_merge_fingerprint,
    })
}

fn all_snapshot_sources_present(
    snapshot: &BTreeMap<String, DeployedFile>,
    layout: &AppDataLayout,
) -> bool {
    snapshot.values().all(|entry| {
        let Some(ref src_rel) = entry.source_path else {
            return false;
        };
        sanitize_safe_rel_path(src_rel)
            .map(|clean| layout.root().join(clean).is_file())
            .unwrap_or(false)
    })
}

fn redeploy_from_staged_dir(
    mod_entry: &ModEntry,
    staged_dir: &Path,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    let mut deployed_files = Vec::new();
    for rule in &mod_entry.install_rules {
        let rule_files = match rule.to {
            InstallTarget::PaksMods => deploy_pak_mod(
                install,
                layout,
                staged_dir,
                Path::new(&rule.from),
                PakTarget::PaksMods,
                &mod_entry.id,
                ledger,
            )?,
            InstallTarget::LogicMods => deploy_pak_mod(
                install,
                layout,
                staged_dir,
                Path::new(&rule.from),
                PakTarget::LogicMods,
                &mod_entry.id,
                ledger,
            )?,
            InstallTarget::Ue4ssMods => {
                let folder_name = derive_lua_mod_folder_name(&rule.from, &mod_entry.id);
                let enable = rule.enable_in_mods_txt.unwrap_or(true);
                deploy_lua_mod(
                    install,
                    layout,
                    &LuaModSpec {
                        staged_dir,
                        from: Path::new(&rule.from),
                        mod_folder_name: &folder_name,
                        mod_id: &mod_entry.id,
                        enable_in_mods_txt: enable,
                    },
                    ledger,
                )?
            }
        };
        deployed_files.extend(rule_files);
    }
    deployed_files.sort();
    deployed_files.dedup();
    Ok(deployed_files)
}

fn restore_ue4ss_mods_txt(
    mod_entry: &ModEntry,
    restored_paths: &[String],
    install: &GameInstall,
    ledger: &mut DeploymentLedger,
) -> Result<(), ModToggleError> {
    let ue4ss_folders = collect_ue4ss_folders(mod_entry, restored_paths, install);
    if ue4ss_folders.is_empty() {
        return Ok(());
    }

    let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
    let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
    let mut changed = false;
    for (folder, should_enable) in ue4ss_folders {
        if should_enable && mods_txt.is_enabled(&folder) != Some(true) {
            mods_txt.set_mod(&folder, true);
            changed = true;
        }
    }
    if changed {
        mods_txt.save(&mods_txt_path)?;
        record_mods_txt_shared(install, &mods_txt_path, ledger)?;
    }
    Ok(())
}

/// Removes ledger-owned files on disk and ledger tracking for every Curator-disabled
/// (`enabled == false`) **Mod Entry** in `manifest`.
///
/// Refuses while **Vanilla Mode** is active.
pub fn cleanup_disabled_mods(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: &mut DeploymentLedger,
) -> Result<CleanDisabledModsReport, ModToggleError> {
    if ledger.vanilla_mode {
        return Err(ModToggleError::VanillaModeActive);
    }

    let stop_dirs = stop_dirs_for_install(install);
    let mut report = CleanDisabledModsReport::default();
    let mut folders_to_remove: BTreeSet<String> = BTreeSet::new();

    for mod_entry in manifest.mods.iter().filter(|m| !m.enabled) {
        let mod_id = mod_entry.id.as_str();
        let owned_paths: Vec<String> = ledger
            .files
            .iter()
            .filter(|(_, entry)| entry.is_owned_by(mod_id))
            .map(|(rel, _)| rel.clone())
            .collect();

        let had_mod_record = ledger.mods.contains_key(mod_id);
        let had_local_disable = ledger.locally_disabled_mods.contains(mod_id);
        let had_disabled_snapshot = ledger.disabled_mod_files.contains_key(mod_id);

        if owned_paths.is_empty() && !had_mod_record && !had_local_disable && !had_disabled_snapshot
        {
            continue;
        }

        let mut all_known_paths = owned_paths.clone();
        if let Some(saved) = ledger.disabled_mod_files.get(mod_id) {
            all_known_paths.extend(saved.keys().cloned());
        }

        for folder in collect_ue4ss_folders(mod_entry, &all_known_paths, install).into_keys() {
            folders_to_remove.insert(folder);
        }

        for rel_path in &owned_paths {
            let safe_rel = sanitize_safe_rel_path(rel_path)?;
            let abs_path = install.project_dir.join(&safe_rel);
            match fs::remove_file(&abs_path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(ModToggleError::Io(err)),
            }
            if let Some(parent) = abs_path.parent() {
                prune_empty_ancestors(parent, &stop_dirs);
            }
            ledger.files.remove(rel_path);
            report.removed_files.push(rel_path.clone());
        }

        ledger.mods.remove(mod_id);
        ledger.locally_disabled_mods.remove(mod_id);
        ledger.disabled_mod_files.remove(mod_id);

        if mod_entry.requires_merge
            && ledger.merge_fingerprint.is_some()
            && (!owned_paths.is_empty() || had_mod_record)
        {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }

        report.cleaned_mod_ids.push(mod_entry.id.clone());
    }

    if !folders_to_remove.is_empty() {
        let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
        if mods_txt_path.is_file() {
            let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
            let mut changed = false;
            for folder in &folders_to_remove {
                if mods_txt.remove_mod(folder) {
                    changed = true;
                }
            }
            if changed {
                mods_txt.save(&mods_txt_path)?;
                record_mods_txt_shared(install, &mods_txt_path, ledger)?;
            }
        }
    }

    report.removed_files.sort();
    Ok(report)
}
