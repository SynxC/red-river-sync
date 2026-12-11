use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path};

use crate::deploy::{
    copy_and_record_file, copy_tree_and_record, ensure_not_vanilla_mode, record_deployed_file,
    record_shared_file, resolve_staged_source, DeployError,
};
use crate::layout::AppDataLayout;
use crate::ledger::{DeployedFile, DeploymentLedger};
use crate::mods_txt::ModsTxt;
use crate::platform::GameInstall;
use crate::staging::sha256_file;

pub const UE4SS_MOD_ID: &str = "ue4ss";

#[derive(Debug, Clone, Copy, Default)]
pub struct Ue4ssDeployOptions<'a> {
    /// Optional staged override file to deploy as `ue4ss/UE4SS-settings.ini`.
    /// When `None`, an existing `UE4SS-settings.ini` is preserved across updates.
    pub settings_override_path: Option<&'a Path>,
}

#[derive(Debug, Clone, Copy)]
pub struct LuaModSpec<'a> {
    pub staged_dir: &'a Path,
    pub from: &'a Path,
    pub mod_folder_name: &'a str,
    pub mod_id: &'a str,
    pub enable_in_mods_txt: bool,
}

pub fn deploy_ue4ss_runtime(
    install: &GameInstall,
    layout: &AppDataLayout,
    staged_ue4ss_dir: &Path,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    deploy_ue4ss_runtime_with_options(
        install,
        layout,
        staged_ue4ss_dir,
        &Ue4ssDeployOptions::default(),
        ledger,
    )
}

pub fn deploy_ue4ss_runtime_with_options(
    install: &GameInstall,
    layout: &AppDataLayout,
    staged_ue4ss_dir: &Path,
    options: &Ue4ssDeployOptions<'_>,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    ensure_not_vanilla_mode(ledger)?;

    let staged_proxy = staged_ue4ss_dir.join("dwmapi.dll");
    if !staged_proxy.is_file() {
        return Err(DeployError::MissingUe4ssRuntime(staged_proxy));
    }

    let staged_ue4ss_tree = staged_ue4ss_dir.join("ue4ss");
    if !staged_ue4ss_tree.is_dir() {
        return Err(DeployError::MissingUe4ssRuntime(staged_ue4ss_tree));
    }

    if let Some(override_src) = options.settings_override_path {
        if !override_src.is_file() {
            return Err(DeployError::SourceNotFound(override_src.to_path_buf()));
        }
    }

    let win64_dir = install
        .ue4ss_dir
        .parent()
        .ok_or_else(|| DeployError::OutsideProjectDir(install.ue4ss_dir.clone()))?;

    let prior_ue4ss_files: Vec<String> = ledger
        .files
        .iter()
        .filter(|(rel_path, entry)| is_ue4ss_owned_file(rel_path, entry))
        .map(|(rel_path, _)| rel_path.clone())
        .collect();

    let mut deployed = Vec::new();

    let proxy_dst = win64_dir.join("dwmapi.dll");
    deployed.push(copy_and_record_file(
        &staged_proxy,
        &proxy_dst,
        &install.project_dir,
        layout,
        UE4SS_MOD_ID,
        ledger,
    )?);

    let staged_mods_txt = staged_ue4ss_tree.join("Mods/mods.txt");
    let target_mods_txt = install.ue4ss_dir.join("Mods/mods.txt");
    let has_staged_mods_txt = staged_mods_txt.is_file();
    let preserve_existing_mods_txt = has_staged_mods_txt && target_mods_txt.is_file();

    let staged_settings_ini = staged_ue4ss_tree.join("UE4SS-settings.ini");
    let target_settings_ini = install.ue4ss_dir.join("UE4SS-settings.ini");
    let has_settings_override = options.settings_override_path.is_some();
    let preserve_existing_settings_ini = !has_settings_override && target_settings_ini.is_file();

    let tree_deployed = copy_tree_and_record(
        &staged_ue4ss_tree,
        &install.ue4ss_dir,
        &install.project_dir,
        layout,
        UE4SS_MOD_ID,
        ledger,
        |src_file| {
            if has_staged_mods_txt && src_file == staged_mods_txt {
                return false;
            }
            if (has_settings_override || preserve_existing_settings_ini)
                && src_file == staged_settings_ini
            {
                return false;
            }
            true
        },
    )?;
    deployed.extend(tree_deployed);

    if let Some(override_src) = options.settings_override_path {
        deployed.push(copy_and_record_file(
            override_src,
            &target_settings_ini,
            &install.project_dir,
            layout,
            UE4SS_MOD_ID,
            ledger,
        )?);
    } else if preserve_existing_settings_ini {
        let sha256 = sha256_file(&target_settings_ini)?;
        deployed.push(record_deployed_file(
            None,
            &target_settings_ini,
            &install.project_dir,
            layout,
            UE4SS_MOD_ID,
            sha256,
            ledger,
        )?);
    }

    if has_staged_mods_txt {
        if preserve_existing_mods_txt {
            let incoming = ModsTxt::load_or_default(&staged_mods_txt)?;
            let mut existing = ModsTxt::load_or_default(&target_mods_txt)?;
            for (name, enabled) in incoming.entries() {
                if existing.is_enabled(name).is_none() {
                    existing.set_mod(name, enabled);
                }
            }
            existing.save(&target_mods_txt)?;
        } else {
            if let Some(parent) = target_mods_txt.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&staged_mods_txt, &target_mods_txt)?;
        }
        let sha256 = sha256_file(&target_mods_txt)?;
        deployed.push(record_shared_file(
            &target_mods_txt,
            &install.project_dir,
            sha256,
            ledger,
        )?);
    }

    deployed.sort();
    deployed.dedup();

    // Remove stale files owned by the previous UE4SS version that were not redeployed.
    // Never remove `mods.txt` or any file owned by another mod ID.
    let newly_deployed: HashSet<&str> = deployed.iter().map(String::as_str).collect();
    for old_rel in prior_ue4ss_files {
        if newly_deployed.contains(old_rel.as_str()) {
            continue;
        }
        let still_owned_by_ue4ss = ledger
            .files
            .get(&old_rel)
            .is_some_and(|entry| is_ue4ss_owned_file(&old_rel, entry));
        if !still_owned_by_ue4ss {
            continue;
        }
        let old_abs = install.project_dir.join(&old_rel);
        match fs::remove_file(&old_abs) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(DeployError::Io(err)),
        }
        prune_empty_ue4ss_ancestors(&old_abs, install, win64_dir)?;
        ledger.files.remove(&old_rel);
    }

    Ok(deployed)
}

pub(crate) fn is_ue4ss_owned_file(rel_path: &str, entry: &DeployedFile) -> bool {
    entry.is_owned_by(UE4SS_MOD_ID) && !is_mods_txt_rel_path(rel_path)
}

pub(crate) fn is_mods_txt_rel_path(rel_path: &str) -> bool {
    rel_path
        .replace('\\', "/")
        .to_ascii_lowercase()
        .ends_with("/ue4ss/mods/mods.txt")
}

pub(crate) fn prune_empty_ue4ss_ancestors(
    removed_file: &Path,
    install: &GameInstall,
    win64_dir: &Path,
) -> io::Result<()> {
    let ue4ss_mods_dir = install.ue4ss_dir.join("Mods");
    let stop_dirs = [
        install.project_dir.as_path(),
        win64_dir,
        install.ue4ss_dir.as_path(),
        ue4ss_mods_dir.as_path(),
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

pub fn deploy_lua_mod(
    install: &GameInstall,
    layout: &AppDataLayout,
    spec: &LuaModSpec<'_>,
    ledger: &mut DeploymentLedger,
) -> Result<Vec<String>, DeployError> {
    ensure_not_vanilla_mode(ledger)?;
    validate_single_folder_name(spec.mod_folder_name)?;

    let source = resolve_staged_source(spec.staged_dir, spec.from)?;
    if !source.is_dir() {
        return Err(DeployError::SourceNotFound(source));
    }

    let target_mod_dir = install.ue4ss_dir.join("Mods").join(spec.mod_folder_name);
    let deployed = copy_tree_and_record(
        &source,
        &target_mod_dir,
        &install.project_dir,
        layout,
        spec.mod_id,
        ledger,
        |_| true,
    )?;

    if deployed.is_empty() {
        return Err(DeployError::NoMatchingFiles(source));
    }

    if spec.enable_in_mods_txt {
        let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
        let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
        mods_txt.set_mod(spec.mod_folder_name, true);
        mods_txt.save(&mods_txt_path)?;

        let sha256 = sha256_file(&mods_txt_path)?;
        record_shared_file(&mods_txt_path, &install.project_dir, sha256, ledger)?;
    }

    Ok(deployed)
}

fn validate_single_folder_name(name: &str) -> Result<(), DeployError> {
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return Err(DeployError::UnsafePath(name.into()));
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(DeployError::UnsafePath(name.into())),
    }
}
