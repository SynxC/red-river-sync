use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::ue4ss::{is_ue4ss_owned_file, prune_empty_ue4ss_ancestors};
use crate::deploy::{
    deploy_ue4ss_runtime_with_options, DeployError, Ue4ssDeployOptions, UE4SS_MOD_ID,
};
use crate::downloader::{
    download_to_archives_with_transport, DownloadError, DownloadTransport, ModUpdateProgress,
    ModUpdateStage, ProgressSink,
};
use crate::layout::AppDataLayout;
use crate::ledger::{with_locked_ledger, DeploymentLedger, LedgerError};
use crate::manifest::{ModSource, SquadPackManifest};
use crate::platform::GameInstall;
use crate::staging::{stage_archive, StagingError};
use crate::ue4ss_compat::{evaluate_ue4ss_compatibility, Ue4ssCompatibilityStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ue4ssSyncResult {
    pub version: String,
    pub sha256: String,
    pub staged_dir: PathBuf,
    pub deployed_files: Vec<String>,
    pub settings_override_applied: bool,
}

#[derive(Debug, Error)]
pub enum Ue4ssSyncError {
    #[error("cannot install or update UE4SS while Vanilla Mode is active")]
    VanillaModeActive,
    #[error(
        "cannot install or update UE4SS v{pinned_version} because enabled Mod Entries are incompatible: {}",
        conflicting_mods.join(", ")
    )]
    IncompatibleMods {
        pinned_version: String,
        conflicting_mods: Vec<String>,
    },
    #[error("manifest ue4ss.source must be a direct URL")]
    UnsupportedSource,
    #[error("download failed: {0}")]
    Download(#[from] DownloadError),
    #[error("staging failed: {0}")]
    Staging(#[from] StagingError),
    #[error("deployment failed: {0}")]
    Deploy(#[from] DeployError),
    #[error("Deployment Ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("UE4SS sync background task failed: {0}")]
    TaskJoin(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Checks U3 UE4SS compatibility and Vanilla Mode preconditions before any
/// network requests (archive download or `settings_override` fetch) are made.
pub fn ensure_ue4ss_sync_allowed(
    manifest: &SquadPackManifest,
    ledger: &DeploymentLedger,
) -> Result<(), Ue4ssSyncError> {
    let compat = evaluate_ue4ss_compatibility(manifest);
    if compat.has_incompatible {
        let conflicting_mods: Vec<String> = compat
            .incompatible_entries()
            .map(|entry| match &entry.compatibility {
                Ue4ssCompatibilityStatus::Incompatible { requirement, .. } => {
                    format!("{} (requires {})", entry.mod_name, requirement)
                }
                _ => entry.mod_name.clone(),
            })
            .collect();
        return Err(Ue4ssSyncError::IncompatibleMods {
            pinned_version: manifest.ue4ss.version.clone(),
            conflicting_mods,
        });
    }

    if ledger.vanilla_mode {
        return Err(Ue4ssSyncError::VanillaModeActive);
    }

    Ok(())
}

/// Downloads, verifies, stages, and deploys the UE4SS runtime pinned by
/// `manifest.ue4ss`, emitting U1 `mod-update-progress` events with `mod_id = "ue4ss"`.
///
/// Refuses if any enabled **Mod Entry** has an incompatible **UE4SS Requirement**
/// or if **Vanilla Mode** is active. On partial deploy failure during an update,
/// restores the previous version's files from `staged/ue4ss/<old-version>/` and
/// leaves the **Deployment Ledger** unchanged.
pub async fn sync_ue4ss(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    layout: &AppDataLayout,
    transport: &dyn DownloadTransport,
    settings_override_bytes: Option<&[u8]>,
    sink: Arc<dyn ProgressSink>,
) -> Result<Ue4ssSyncResult, Ue4ssSyncError> {
    // 1. Refuse if U3 reports any incompatible enabled Mod Entry or Vanilla Mode is active.
    let initial_ledger = DeploymentLedger::load(&layout.ledger_path())?;
    ensure_ue4ss_sync_allowed(manifest, &initial_ledger)?;

    let ModSource::Direct { ref url } = manifest.ue4ss.source else {
        return Err(Ue4ssSyncError::UnsupportedSource);
    };

    // 3. Stream download via U1 downloader and verify SHA-256.
    let downloaded = download_to_archives_with_transport(
        url,
        Some(&manifest.ue4ss.sha256),
        UE4SS_MOD_ID,
        layout,
        transport,
        sink.as_ref(),
    )
    .await?;

    let bytes_written = downloaded.bytes_written;
    let total_bytes = downloaded.total_bytes;
    let version = manifest.ue4ss.version.clone();
    let expected_sha256 = manifest.ue4ss.sha256.clone();
    let downloaded_path = downloaded.path.clone();
    let downloaded_sha256 = downloaded.sha256.clone();
    let install_cloned = install.clone();
    let layout_cloned = layout.clone();
    let override_bytes_owned = settings_override_bytes.map(|b| b.to_vec());
    let stage_sink = sink.clone();

    // 4. Stage & deploy with rollback on failure inside a locked ledger transaction.
    let sync_result: Result<Ue4ssSyncResult, Ue4ssSyncError> =
        tokio::task::spawn_blocking(move || {
            stage_sink.emit(ModUpdateProgress::new(
                UE4SS_MOD_ID,
                ModUpdateStage::Extracting,
                bytes_written,
                total_bytes,
                None,
            ));

            let staged_dir = stage_archive(
                &layout_cloned,
                &downloaded_path,
                &expected_sha256,
                UE4SS_MOD_ID,
                &version,
            )?;

            let override_staged_path = if let Some(ref bytes) = override_bytes_owned {
                let path = layout_cloned
                    .staged_root()
                    .join("_configs")
                    .join(UE4SS_MOD_ID)
                    .join(&version)
                    .join("UE4SS-settings.ini");
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, bytes)?;
                Some(path)
            } else {
                None
            };

            stage_sink.emit(ModUpdateProgress::new(
                UE4SS_MOD_ID,
                ModUpdateStage::Deploying,
                bytes_written,
                total_bytes,
                None,
            ));

            with_locked_ledger(&layout_cloned.ledger_path(), |ledger| {
                if ledger.vanilla_mode {
                    return Err(Ue4ssSyncError::VanillaModeActive);
                }

                let snapshot = Ue4ssRollbackSnapshot::capture(&install_cloned, ledger);
                let options = Ue4ssDeployOptions {
                    settings_override_path: override_staged_path.as_deref(),
                };

                match deploy_ue4ss_runtime_with_options(
                    &install_cloned,
                    &layout_cloned,
                    &staged_dir,
                    &options,
                    ledger,
                ) {
                    Ok(deployed_files) => {
                        ledger.record_mod(UE4SS_MOD_ID, &version, &downloaded_sha256);
                        Ok(Ue4ssSyncResult {
                            version: version.clone(),
                            sha256: downloaded_sha256.clone(),
                            staged_dir: staged_dir.clone(),
                            deployed_files,
                            settings_override_applied: override_staged_path.is_some(),
                        })
                    }
                    Err(deploy_err) => {
                        snapshot.restore(&install_cloned, &layout_cloned, ledger);
                        Err(Ue4ssSyncError::Deploy(deploy_err))
                    }
                }
            })
        })
        .await
        .unwrap_or_else(|err| Err(Ue4ssSyncError::TaskJoin(err.to_string())));

    match sync_result {
        Ok(result) => {
            sink.emit(ModUpdateProgress::new(
                UE4SS_MOD_ID,
                ModUpdateStage::Done,
                bytes_written,
                total_bytes,
                None,
            ));
            Ok(result)
        }
        Err(err) => {
            sink.emit(ModUpdateProgress::new(
                UE4SS_MOD_ID,
                ModUpdateStage::Failed,
                bytes_written,
                total_bytes,
                Some(err.to_string()),
            ));
            Err(err)
        }
    }
}

struct Ue4ssRollbackSnapshot {
    original_ledger: DeploymentLedger,
    prev_settings_bytes: Option<Vec<u8>>,
    prev_mods_txt_bytes: Option<Vec<u8>>,
}

impl Ue4ssRollbackSnapshot {
    fn capture(install: &GameInstall, ledger: &DeploymentLedger) -> Self {
        Self {
            original_ledger: ledger.clone(),
            prev_settings_bytes: fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).ok(),
            prev_mods_txt_bytes: fs::read(install.ue4ss_dir.join("Mods/mods.txt")).ok(),
        }
    }

    fn restore(self, install: &GameInstall, layout: &AppDataLayout, ledger: &mut DeploymentLedger) {
        let win64_dir = install.ue4ss_dir.parent();

        // 1. Delete any newly written UE4SS files not present in the previous ledger and prune empty dirs.
        for (rel_path, entry) in &ledger.files {
            if !is_ue4ss_owned_file(rel_path, entry) {
                continue;
            }
            if !self.original_ledger.files.contains_key(rel_path) {
                let abs = install.project_dir.join(rel_path);
                let _ = fs::remove_file(&abs);
                if let Some(win64) = win64_dir {
                    let _ = prune_empty_ue4ss_ancestors(&abs, install, win64);
                }
            }
        }

        // 2. Restore previous UE4SS version's files from staged/ue4ss/<old-version>/ (or recorded source_path).
        let prev_staged_dir = self
            .original_ledger
            .mods
            .get(UE4SS_MOD_ID)
            .map(|prev| layout.staged_dir(UE4SS_MOD_ID, &prev.version));

        for (rel_path, entry) in &self.original_ledger.files {
            if !is_ue4ss_owned_file(rel_path, entry) {
                continue;
            }
            let dst = install.project_dir.join(rel_path);
            let src = entry
                .source_path
                .as_deref()
                .map(|rel| layout.root().join(rel))
                .filter(|p| p.is_file())
                .or_else(|| {
                    prev_staged_dir
                        .as_deref()
                        .and_then(|dir| resolve_staged_ue4ss_file(dir, rel_path))
                });

            if let Some(src_path) = src {
                if let Some(parent) = dst.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::copy(&src_path, &dst);
            }
        }

        // 3. Restore pre-existing UE4SS-settings.ini and mods.txt snapshots verbatim.
        if let Some(bytes) = self.prev_settings_bytes {
            let settings_path = install.ue4ss_dir.join("UE4SS-settings.ini");
            if let Some(parent) = settings_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&settings_path, bytes);
        }
        if let Some(bytes) = self.prev_mods_txt_bytes {
            let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
            if let Some(parent) = mods_txt_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&mods_txt_path, bytes);
        }

        *ledger = self.original_ledger;
    }
}

fn resolve_staged_ue4ss_file(staged_dir: &Path, rel_path: &str) -> Option<PathBuf> {
    let normalized = rel_path.replace('\\', "/");
    if normalized.eq_ignore_ascii_case("Binaries/Win64/dwmapi.dll") {
        let candidate = staged_dir.join("dwmapi.dll");
        return candidate.is_file().then_some(candidate);
    }
    let lower = normalized.to_ascii_lowercase();
    if let Some(idx) = lower.find("/ue4ss/") {
        let suffix = &normalized[idx + 1..]; // "ue4ss/..."
        let candidate = staged_dir.join(suffix);
        return candidate.is_file().then_some(candidate);
    }
    None
}
