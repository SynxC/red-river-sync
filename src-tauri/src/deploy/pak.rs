use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::deploy::{
    copy_and_record_file, copy_tree_and_record, ensure_not_vanilla_mode, resolve_staged_source,
    DeployError,
};
use crate::layout::AppDataLayout;
use crate::ledger::DeploymentLedger;
use crate::platform::GameInstall;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PakTarget {
    PaksMods,
    LogicMods,
}

impl PakTarget {
    fn target_dir<'a>(&self, install: &'a GameInstall) -> &'a Path {
        match self {
            PakTarget::PaksMods => &install.mods_dir,
            PakTarget::LogicMods => &install.logic_mods_dir,
        }
    }
}

fn is_pak_asset(path: &Path) -> bool {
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
        let file_name = source
            .file_name()
            .ok_or_else(|| DeployError::UnsafePath(source.clone()))?;
        let dst = target_dir.join(file_name);
        let rel = copy_and_record_file(&source, &dst, &install.project_dir, layout, mod_id, ledger)?;
        return Ok(vec![rel]);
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
