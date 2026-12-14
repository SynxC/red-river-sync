use std::collections::{HashMap, HashSet};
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
use crate::downloads_watcher::is_supported_archive_path;
use crate::layout::AppDataLayout;
use crate::ledger::{ledger_io_lock, with_locked_ledger, DeploymentLedger, LedgerError};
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalArchiveFailure {
    pub mod_id: String,
    pub archive_path: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalArchiveIntakeReport {
    pub ingested: Vec<IntakeResult>,
    pub failed: Vec<LocalArchiveFailure>,
    pub remaining_mod_ids: Vec<String>,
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
        .filter(|(_, entry)| entry.is_owned_by(&mod_entry.id))
        .map(|(rel_path, _)| rel_path.clone())
        .collect();

    let deployed_files = deploy_staged_mod_rules(mod_entry, &staged_dir, install, layout, ledger)?;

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

    ledger.locally_disabled_mods.remove(&mod_entry.id);
    ledger.disabled_mod_files.remove(&mod_entry.id);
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
        crate::ledger::with_locked_ledger(&layout.ledger_path(), |ledger| {
            let emit_stage_id = mod_entry.id.clone();
            stage_and_deploy_mod_with_progress(
                &downloaded.path,
                &downloaded.sha256,
                &mod_entry,
                &install,
                &layout,
                ledger,
                |stage| {
                    stage_sink.emit(ModUpdateProgress::new(
                        &emit_stage_id,
                        stage,
                        bytes_written,
                        total_bytes,
                        None,
                    ));
                },
            )
        })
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

/// Scans local archive locations before an **Update Queue** opens any Nexus browser
/// tabs or starts the `Downloads` watcher:
///
/// 1. `layout.archives_dir().join(<expected_sha256>)` (verifying its SHA-256), and
/// 2. Existing completed `.zip`/`.7z`/`.rar` files in `downloads_dir` (ignoring
///    `.crdownload`/`.part`/`.tmp` and unreadable/empty files), matched by exact
///    SHA-256 against all queued **Mod Entries**.
///
/// Every local match is immediately staged & deployed (emitting `mod-update-progress`
/// stages), and `remaining_mod_ids` contains only queued mods that still require
/// downloading (preserving the original queue order). Refuses while **Vanilla Mode**
/// is active.
pub fn ingest_existing_local_archives(
    manifest: &SquadPackManifest,
    queued_mod_ids: &[String],
    downloads_dir: Option<&Path>,
    install: &GameInstall,
    layout: &AppDataLayout,
    sink: &dyn ProgressSink,
) -> Result<LocalArchiveIntakeReport, IntakeError> {
    {
        let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
        let ledger = DeploymentLedger::load(&layout.ledger_path())?;
        if ledger.vanilla_mode {
            return Err(IntakeError::VanillaModeActive);
        }
    }

    let mut ordered_queued_ids: Vec<String> = Vec::with_capacity(queued_mod_ids.len());
    let mut seen_ids: HashSet<String> = HashSet::with_capacity(queued_mod_ids.len());
    for id in queued_mod_ids {
        if seen_ids.insert(id.clone()) {
            ordered_queued_ids.push(id.clone());
        }
    }

    let mod_by_id: HashMap<&str, &ModEntry> = manifest
        .mods
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect();

    let queued_entries: Vec<&ModEntry> = ordered_queued_ids
        .iter()
        .filter_map(|id| mod_by_id.get(id.as_str()).copied())
        .collect();

    let mut session = LocalArchiveIntakeSession::new(install, layout, sink);

    // 1. Check local archives/ cache (`archives/<expected_sha256>`).
    let archives_dir = layout.archives_dir();
    for mod_entry in &queued_entries {
        let expected_sha = mod_entry.sha256.trim().to_ascii_lowercase();
        let cached_path = archives_dir.join(&expected_sha);
        if !cached_path.is_file() {
            continue;
        }
        let hash_matches = sha256_file(&cached_path)
            .map(|actual| actual == expected_sha)
            .unwrap_or(false);
        if !hash_matches {
            continue;
        }

        session.ingest_match(&cached_path, &expected_sha, mod_entry)?;
    }

    // 2. Scan existing completed archives in the resolved Downloads directory.
    let mut pending_by_sha: HashMap<String, Vec<&ModEntry>> = HashMap::new();
    for mod_entry in &queued_entries {
        if session.is_settled(&mod_entry.id) {
            continue;
        }
        let expected_sha = mod_entry.sha256.trim().to_ascii_lowercase();
        pending_by_sha.entry(expected_sha).or_default().push(*mod_entry);
    }

    if !pending_by_sha.is_empty() {
        if let Some(dir) = downloads_dir.filter(|d| d.is_dir()) {
            if let Ok(entries) = fs::read_dir(dir) {
                let mut candidate_paths: Vec<PathBuf> = entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        if !is_supported_archive_path(&path) {
                            return None;
                        }
                        let meta = entry.metadata().ok()?;
                        if meta.is_file() && meta.len() > 0 {
                            Some(path)
                        } else {
                            None
                        }
                    })
                    .collect();
                candidate_paths.sort();

                for path in candidate_paths {
                    if pending_by_sha.is_empty() {
                        break;
                    }
                    let actual_sha = match sha256_file(&path) {
                        Ok(hash) => hash,
                        Err(_) => continue,
                    };
                    let Some(matched_entries) = pending_by_sha.remove(&actual_sha) else {
                        continue;
                    };

                    for mod_entry in matched_entries {
                        session.ingest_match(&path, &actual_sha, mod_entry)?;
                    }
                }
            }
        }
    }

    Ok(session.into_report(ordered_queued_ids))
}

struct LocalArchiveIntakeSession<'a> {
    install: &'a GameInstall,
    layout: &'a AppDataLayout,
    sink: &'a dyn ProgressSink,
    settled_ids: HashSet<String>,
    ingested: Vec<IntakeResult>,
    failed: Vec<LocalArchiveFailure>,
}

impl<'a> LocalArchiveIntakeSession<'a> {
    fn new(install: &'a GameInstall, layout: &'a AppDataLayout, sink: &'a dyn ProgressSink) -> Self {
        Self {
            install,
            layout,
            sink,
            settled_ids: HashSet::new(),
            ingested: Vec::new(),
            failed: Vec::new(),
        }
    }

    fn is_settled(&self, mod_id: &str) -> bool {
        self.settled_ids.contains(mod_id)
    }

    fn ingest_match(
        &mut self,
        archive_path: &Path,
        actual_sha256: &str,
        mod_entry: &ModEntry,
    ) -> Result<(), IntakeError> {
        match ingest_matched_local_archive(
            archive_path,
            actual_sha256,
            mod_entry,
            self.install,
            self.layout,
            self.sink,
        ) {
            Ok(result) => {
                self.settled_ids.insert(mod_entry.id.clone());
                self.ingested.push(result);
                Ok(())
            }
            Err(IntakeError::VanillaModeActive) => Err(IntakeError::VanillaModeActive),
            Err(err) => {
                self.settled_ids.insert(mod_entry.id.clone());
                self.failed.push(LocalArchiveFailure {
                    mod_id: mod_entry.id.clone(),
                    archive_path: archive_path.to_string_lossy().into_owned(),
                    error: err.to_string(),
                });
                Ok(())
            }
        }
    }

    fn into_report(self, ordered_queued_ids: Vec<String>) -> LocalArchiveIntakeReport {
        let remaining_mod_ids = ordered_queued_ids
            .into_iter()
            .filter(|id| !self.settled_ids.contains(id))
            .collect();
        LocalArchiveIntakeReport {
            ingested: self.ingested,
            failed: self.failed,
            remaining_mod_ids,
        }
    }
}

fn ingest_matched_local_archive(
    archive_path: &Path,
    actual_sha256: &str,
    mod_entry: &ModEntry,
    install: &GameInstall,
    layout: &AppDataLayout,
    sink: &dyn ProgressSink,
) -> Result<IntakeResult, IntakeError> {
    let file_size = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
    sink.emit(ModUpdateProgress::new(
        &mod_entry.id,
        ModUpdateStage::Verifying,
        file_size,
        Some(file_size),
        None,
    ));

    let result = with_locked_ledger(&layout.ledger_path(), |ledger| {
        stage_and_deploy_mod_with_progress(
            archive_path,
            actual_sha256,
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
        )
    });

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
            if !matches!(err, IntakeError::VanillaModeActive) {
                sink.emit(ModUpdateProgress::new(
                    &mod_entry.id,
                    ModUpdateStage::Failed,
                    file_size,
                    Some(file_size),
                    Some(err.to_string()),
                ));
            }
            Err(err)
        }
    }
}

pub(crate) fn deploy_staged_mod_rules(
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
                let enable = rule.enable_in_mods_txt.unwrap_or(mod_entry.enabled);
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

pub(crate) fn derive_lua_mod_folder_name(from: &str, fallback_mod_id: &str) -> String {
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
