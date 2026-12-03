use std::path::{Component, Path};

use crate::deploy::{
    copy_and_record_file, copy_tree_and_record, ensure_not_vanilla_mode, record_deployed_file,
    resolve_staged_source, DeployError,
};
use crate::layout::AppDataLayout;
use crate::ledger::DeploymentLedger;
use crate::mods_txt::ModsTxt;
use crate::platform::GameInstall;
use crate::staging::sha256_file;

pub const UE4SS_MOD_ID: &str = "ue4ss";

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
    ensure_not_vanilla_mode(ledger)?;

    let staged_proxy = staged_ue4ss_dir.join("dwmapi.dll");
    if !staged_proxy.is_file() {
        return Err(DeployError::MissingUe4ssRuntime(staged_proxy));
    }

    let staged_ue4ss_tree = staged_ue4ss_dir.join("ue4ss");
    if !staged_ue4ss_tree.is_dir() {
        return Err(DeployError::MissingUe4ssRuntime(staged_ue4ss_tree));
    }

    let win64_dir = install
        .ue4ss_dir
        .parent()
        .ok_or_else(|| DeployError::OutsideProjectDir(install.ue4ss_dir.clone()))?;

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
    let preserve_existing_mods_txt = staged_mods_txt.is_file() && target_mods_txt.is_file();

    let tree_deployed = copy_tree_and_record(
        &staged_ue4ss_tree,
        &install.ue4ss_dir,
        &install.project_dir,
        layout,
        UE4SS_MOD_ID,
        ledger,
        |src_file| !(preserve_existing_mods_txt && src_file == staged_mods_txt),
    )?;
    deployed.extend(tree_deployed);

    if preserve_existing_mods_txt {
        let incoming = ModsTxt::load_or_default(&staged_mods_txt)?;
        let mut existing = ModsTxt::load_or_default(&target_mods_txt)?;
        for (name, enabled) in incoming.entries() {
            if existing.is_enabled(name).is_none() {
                existing.set_mod(name, enabled);
            }
        }
        existing.save(&target_mods_txt)?;
        let sha256 = sha256_file(&target_mods_txt)?;
        deployed.push(record_deployed_file(
            None,
            &target_mods_txt,
            &install.project_dir,
            layout,
            UE4SS_MOD_ID,
            sha256,
            ledger,
        )?);
    }

    deployed.sort();
    Ok(deployed)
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
        record_deployed_file(
            None,
            &mods_txt_path,
            &install.project_dir,
            layout,
            UE4SS_MOD_ID,
            sha256,
            ledger,
        )?;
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
