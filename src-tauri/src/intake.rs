use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{deploy_lua_mod, deploy_pak_mod, DeployError, LuaModSpec, PakTarget};
use crate::downloader::{
    download_to_archives_with_transport, DownloadError, DownloadTransport, ModUpdateProgress,
    ModUpdateStage, ProgressSink,
};
use crate::layout::AppDataLayout;
use crate::ledger::{DeploymentLedger, LedgerError};
use crate::manifest::{InstallTarget, ModEntry, SquadPackManifest};
use crate::platform::GameInstall;
use crate::staging::{sha256_file, stage_archive, StagingError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntakeResult {
    pub mod_id: String,
    pub mod_name: String,
    pub version: String,
    pub sha256: String,
    pub archive_path: PathBuf,
    pub staged_dir: PathBuf,
    pub deployed_files: Vec<String>,
}

#[derive(Debug, Error)]
pub enum IntakeError {
    #[error("cannot ingest mod archive while Vanilla Mode is active")]
    VanillaModeActive,
    #[error("archive '{archive_path}' (SHA-256: {sha256}) does not match any Mod Entry in the Squad Pack manifest")]
    UnmatchedArchive {
        sha256: String,
        archive_path: PathBuf,
    },
    #[error("staging failed: {0}")]
    Staging(#[from] StagingError),
    #[error("deployment failed: {0}")]
    Deploy(#[from] DeployError),
    #[error("download failed: {0}")]
    Download(#[from] DownloadError),
    #[error("Deployment Ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("intake background task failed: {0}")]
    TaskJoin(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub fn find_mod_by_sha256<'a>(
    manifest: &'a SquadPackManifest,
    sha256: &str,
) -> Option<&'a ModEntry> {
    let normalized = sha256.trim().to_ascii_lowercase();
    manifest
        .mods
        .iter()
        .find(|entry| entry.sha256.trim().eq_ignore_ascii_case(&normalized))
}

/// Hashes a dropped `.zip`/`.7z`/`.rar` archive, matches it against `SquadPackManifest.mods[]`
/// by SHA-256, stores and extracts it into the **Staging Area**, deploys its `install_rules`
/// into `GameInstall`, removes any orphaned files from prior versions of the same mod, and
/// records both deployed files and `record_mod(...)` in the **Deployment Ledger**.
pub fn ingest_dropped_archive(
    archive_path: &Path,
    manifest: &SquadPackManifest,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<IntakeResult, IntakeError> {
    ingest_dropped_archive_with_progress(
        archive_path,
        manifest,
        install,
        layout,
        ledger,
        &|_| {},
    )
}

/// Same as [`ingest_dropped_archive`], while emitting `mod-update-progress` events
/// (`verifying` -> `extracting` -> `deploying` -> `done`, or `failed` on error)
/// once the archive matches a **Mod Entry** in the **Squad Pack** manifest.
pub fn ingest_dropped_archive_with_progress(
    archive_path: &Path,
    manifest: &SquadPackManifest,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
    sink: &dyn ProgressSink,
) -> Result<IntakeResult, IntakeError> {
    if ledger.vanilla_mode {
        return Err(IntakeError::VanillaModeActive);
    }

    let file_size = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
    let actual_sha256 = sha256_file(archive_path)?;
    let mod_entry = find_mod_by_sha256(manifest, &actual_sha256).ok_or_else(|| {
        IntakeError::UnmatchedArchive {
            sha256: actual_sha256.clone(),
            archive_path: archive_path.to_path_buf(),
        }
    })?;

    sink.emit(ModUpdateProgress::new(
        &mod_entry.id,
        ModUpdateStage::Verifying,
        file_size,
        Some(file_size),
        None,
    ));

    let result = stage_and_deploy_mod_with_progress(
        archive_path,
        &actual_sha256,
        mod_entry,
        install,
        layout,
        ledger,
        |stage| {
            sink.emit(ModUpdateProgress::new(
                &mod_entry.id,
                stage,
                file_size,
                Some(file_size),
                None,
            ));
        },
    );

    match result {
        Ok(intake_result) => {
            sink.emit(ModUpdateProgress::new(
                &mod_entry.id,
                ModUpdateStage::Done,
                file_size,
                Some(file_size),
                None,
            ));
            Ok(intake_result)
        }
        Err(err) => {
            sink.emit(ModUpdateProgress::new(
                &mod_entry.id,
                ModUpdateStage::Failed,
                file_size,
                Some(file_size),
                Some(err.to_string()),
            ));
            Err(err)
        }
    }
}

pub fn stage_and_deploy_mod(
    source_archive_path: &Path,
    actual_sha256: &str,
    mod_entry: &ModEntry,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<IntakeResult, IntakeError> {
    stage_and_deploy_mod_with_progress(
        source_archive_path,
        actual_sha256,
        mod_entry,
        install,
        layout,
        ledger,
        |_| {},
    )
}

pub fn stage_and_deploy_mod_with_progress<F>(
    source_archive_path: &Path,
    actual_sha256: &str,
    mod_entry: &ModEntry,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
    mut on_stage: F,
) -> Result<IntakeResult, IntakeError>
where
    F: FnMut(ModUpdateStage),
{
    if ledger.vanilla_mode {
        return Err(IntakeError::VanillaModeActive);
    }

    let normalized_sha = actual_sha256.trim().to_ascii_lowercase();
    let archives_dir = layout.archives_dir();
    fs::create_dir_all(&archives_dir)?;
    let stored_archive_path = archives_dir.join(&normalized_sha);

    if source_archive_path != stored_archive_path {
        let already_valid = stored_archive_path.is_file()
            && sha256_file(&stored_archive_path)
                .map(|existing| existing == normalized_sha)
                .unwrap_or(false);
        if !already_valid {
            fs::copy(source_archive_path, &stored_archive_path)?;
        }
    }

    on_stage(ModUpdateStage::Extracting);
    let staged_dir = stage_archive(
        layout,
        &stored_archive_path,
        &mod_entry.sha256,
        &mod_entry.id,
        &mod_entry.version,
    )?;

    on_stage(ModUpdateStage::Deploying);
    let prior_mod_files: Vec<String> = ledger
        .files
        .iter()
        .filter(|(_, entry)| entry.mod_id == mod_entry.id)
        .map(|(rel_path, _)| rel_path.clone())
        .collect();

    let mut deployed_files = Vec::new();
    for rule in &mod_entry.install_rules {
        let rule_files = match rule.to {
            InstallTarget::PaksMods => deploy_pak_mod(
                install,
                layout,
                &staged_dir,
                Path::new(&rule.from),
                PakTarget::PaksMods,
                &mod_entry.id,
                ledger,
            )?,
            InstallTarget::LogicMods => deploy_pak_mod(
                install,
                layout,
                &staged_dir,
                Path::new(&rule.from),
                PakTarget::LogicMods,
                &mod_entry.id,
                ledger,
            )?,
            InstallTarget::Ue4ssMods => {
                let folder_name = derive_lua_mod_folder_name(&rule.from, &mod_entry.id);
                let enable = rule.enable_in_mods_txt.unwrap_or(mod_entry.enabled);
                deploy_lua_mod(
                    install,
                    layout,
                    &LuaModSpec {
                        staged_dir: &staged_dir,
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

    let newly_deployed: HashSet<&str> = deployed_files.iter().map(String::as_str).collect();
    for old_rel in prior_mod_files {
        if !newly_deployed.contains(old_rel.as_str()) {
            let old_abs = install.project_dir.join(&old_rel);
            match fs::remove_file(&old_abs) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(IntakeError::Io(err)),
            }
            ledger.files.remove(&old_rel);
        }
    }

    ledger.record_mod(&mod_entry.id, &mod_entry.version, &normalized_sha);

    Ok(IntakeResult {
        mod_id: mod_entry.id.clone(),
        mod_name: mod_entry.name.clone(),
        version: mod_entry.version.clone(),
        sha256: normalized_sha,
        archive_path: stored_archive_path,
        staged_dir,
        deployed_files,
    })
}

/// Streams a **Mod Entry** archive from `url`, verifies its SHA-256 against the
/// pinned Squad Pack hash, extracts it into the **Staging Area**, deploys its
/// files, persists the **Deployment Ledger**, and emits `mod-update-progress`
/// events for every stage (`downloading` -> `verifying` -> `extracting` ->
/// `deploying` -> `done`, or `failed` on any error).
pub async fn download_and_deploy_mod(
    url: &str,
    mod_entry: ModEntry,
    install: GameInstall,
    layout: AppDataLayout,
    transport: &dyn DownloadTransport,
    sink: Arc<dyn ProgressSink>,
) -> Result<IntakeResult, IntakeError> {
    let downloaded = download_to_archives_with_transport(
        url,
        Some(&mod_entry.sha256),
        &mod_entry.id,
        &layout,
        transport,
        sink.as_ref(),
    )
    .await?;

    let mod_id = mod_entry.id.clone();
    let bytes_written = downloaded.bytes_written;
    let total_bytes = downloaded.total_bytes;
    let stage_sink = sink.clone();

    let deploy_result: Result<IntakeResult, IntakeError> = tokio::task::spawn_blocking(move || {
        let mut ledger = DeploymentLedger::load(&layout.ledger_path())?;
        let emit_stage_id = mod_entry.id.clone();
        let result = stage_and_deploy_mod_with_progress(
            &downloaded.path,
            &downloaded.sha256,
            &mod_entry,
            &install,
            &layout,
            &mut ledger,
            |stage| {
                stage_sink.emit(ModUpdateProgress::new(
                    &emit_stage_id,
                    stage,
                    bytes_written,
                    total_bytes,
                    None,
                ));
            },
        )?;
        ledger.save_atomic(&layout.ledger_path())?;
        Ok(result)
    })
    .await
    .unwrap_or_else(|err| Err(IntakeError::TaskJoin(err.to_string())));

    match deploy_result {
        Ok(result) => {
            sink.emit(ModUpdateProgress::new(
                &mod_id,
                ModUpdateStage::Done,
                bytes_written,
                total_bytes,
                None,
            ));
            Ok(result)
        }
        Err(err) => {
            sink.emit(ModUpdateProgress::new(
                &mod_id,
                ModUpdateStage::Failed,
                bytes_written,
                total_bytes,
                Some(err.to_string()),
            ));
            Err(err)
        }
    }
}

fn derive_lua_mod_folder_name(from: &str, fallback_mod_id: &str) -> String {
    let normalized = from.replace('\\', "/");
    let last_normal = Path::new(&normalized)
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .next_back();

    last_normal.unwrap_or(fallback_mod_id).to_string()
}
