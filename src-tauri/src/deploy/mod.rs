pub mod config;
pub mod pak;
pub mod ue4ss;

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use crate::layout::AppDataLayout;
use crate::ledger::{normalize_rel_path, DeployedFile, DeploymentLedger};
use crate::mods_txt::ModsTxtError;
use crate::staging::{sha256_file, StagingError};

pub use config::{deploy_synced_config, ConfigDeployOutcome, ConfigPolicy};
pub use pak::{
    deploy_pak_mod, is_vanilla_or_merged_pak_stem, migrate_legacy_paks_mods_to_paks_dir,
    LegacyPakMigrationReport, PakTarget,
};
pub use ue4ss::{
    deploy_lua_mod, deploy_ue4ss_runtime, deploy_ue4ss_runtime_with_options, LuaModSpec,
    Ue4ssDeployOptions, UE4SS_MOD_ID,
};

#[derive(Debug, Error)]
pub enum DeployError {
    #[error("cannot deploy while Vanilla Mode is active")]
    VanillaModeActive,
    #[error("unsafe relative path: {0}")]
    UnsafePath(PathBuf),
    #[error("deployment source not found: {0}")]
    SourceNotFound(PathBuf),
    #[error("no matching deployable files found under: {0}")]
    NoMatchingFiles(PathBuf),
    #[error("unsupported file for deployment: {0}")]
    UnsupportedFile(PathBuf),
    #[error("refusing to overwrite protected vanilla or merged PAK file: {0}")]
    ProtectedPakFile(PathBuf),
    #[error("duplicate PAK filename collision within a single install rule: {0}")]
    FilenameCollision(String),
    #[error("deployed target is outside game project directory: {0}")]
    OutsideProjectDir(PathBuf),
    #[error("missing required UE4SS runtime entry: {0}")]
    MissingUe4ssRuntime(PathBuf),
    #[error("mods.txt error: {0}")]
    ModsTxt(#[from] ModsTxtError),
    #[error("hashing error: {0}")]
    Hash(#[from] StagingError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub(crate) fn ensure_not_vanilla_mode(ledger: &DeploymentLedger) -> Result<(), DeployError> {
    if ledger.vanilla_mode {
        return Err(DeployError::VanillaModeActive);
    }
    Ok(())
}

pub(crate) fn prune_empty_ancestors(start_dir: &Path, stop_dirs: &[PathBuf]) {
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

pub(crate) fn rel_dir_prefix(dir: &Path, project_dir: &Path) -> String {
    let Ok(rel) = dir.strip_prefix(project_dir) else {
        return String::new();
    };
    let mut norm = normalize_rel_path(rel);
    if !norm.is_empty() && !norm.ends_with('/') {
        norm.push('/');
    }
    norm
}

pub(crate) fn sanitize_rel_path(path: &Path) -> Result<PathBuf, DeployError> {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut clean = PathBuf::new();
    for component in Path::new(&raw).components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(DeployError::UnsafePath(path.to_path_buf()));
            }
        }
    }
    Ok(clean)
}

pub(crate) fn resolve_staged_source(staged_dir: &Path, from: &Path) -> Result<PathBuf, DeployError> {
    let clean_from = sanitize_rel_path(from)?;
    Ok(if clean_from.as_os_str().is_empty() {
        staged_dir.to_path_buf()
    } else {
        staged_dir.join(clean_from)
    })
}

pub(crate) fn record_deployed_file(
    src: Option<&Path>,
    dst: &Path,
    project_dir: &Path,
    layout: &AppDataLayout,
    mod_id: &str,
    sha256: String,
    ledger: &mut DeploymentLedger,
) -> Result<String, DeployError> {
    let rel = dst
        .strip_prefix(project_dir)
        .map_err(|_| DeployError::OutsideProjectDir(dst.to_path_buf()))?;
    let rel_str = normalize_rel_path(rel);
    let source_path = src.and_then(|s| s.strip_prefix(layout.root()).ok().map(normalize_rel_path));

    ledger.record_file(
        &rel_str,
        DeployedFile {
            mod_id: mod_id.to_string(),
            sha256,
            source_path,
            shared: false,
        },
    );

    Ok(rel_str)
}

pub(crate) fn record_shared_file(
    dst: &Path,
    project_dir: &Path,
    sha256: String,
    ledger: &mut DeploymentLedger,
) -> Result<String, DeployError> {
    let rel = dst
        .strip_prefix(project_dir)
        .map_err(|_| DeployError::OutsideProjectDir(dst.to_path_buf()))?;
    let rel_str = normalize_rel_path(rel);
    ledger.record_file(&rel_str, DeployedFile::new_shared(sha256));
    Ok(rel_str)
}

pub(crate) fn copy_and_record_file(
    src: &Path,
    dst: &Path,
    project_dir: &Path,
    layout: &AppDataLayout,
    mod_id: &str,
    ledger: &mut DeploymentLedger,
) -> Result<String, DeployError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;

    let sha256 = sha256_file(dst)?;
    record_deployed_file(Some(src), dst, project_dir, layout, mod_id, sha256, ledger)
}

pub(crate) fn copy_tree_and_record<F>(
    src_root: &Path,
    dst_root: &Path,
    project_dir: &Path,
    layout: &AppDataLayout,
    mod_id: &str,
    ledger: &mut DeploymentLedger,
    mut include: F,
) -> Result<Vec<String>, DeployError>
where
    F: FnMut(&Path) -> bool,
{
    let mut files = Vec::new();
    collect_files_recursive(src_root, &mut files)?;

    let mut deployed = Vec::new();
    for src_file in files {
        if !include(&src_file) {
            continue;
        }
        let rel_within_source = src_file
            .strip_prefix(src_root)
            .map_err(|_| DeployError::UnsafePath(src_file.clone()))?;
        let dst = dst_root.join(rel_within_source);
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

pub(crate) fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files_recursive(&path, out)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
}
