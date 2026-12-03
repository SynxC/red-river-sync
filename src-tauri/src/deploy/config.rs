use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::deploy::{
    copy_and_record_file, ensure_not_vanilla_mode, record_deployed_file, sanitize_rel_path,
    DeployError,
};
use crate::layout::AppDataLayout;
use crate::ledger::DeploymentLedger;
use crate::platform::GameInstall;
use crate::staging::sha256_file;

static BACKUP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigPolicy {
    #[default]
    AlwaysSync,
    SeedOnce,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigDeployOutcome {
    Written,
    Overwritten { backup_path: PathBuf },
    Unchanged,
    SkippedExisting,
}

pub fn deploy_synced_config(
    install: &GameInstall,
    layout: &AppDataLayout,
    source_file: &Path,
    target_rel_path: &Path,
    policy: ConfigPolicy,
    mod_id: &str,
    ledger: &mut DeploymentLedger,
) -> Result<ConfigDeployOutcome, DeployError> {
    ensure_not_vanilla_mode(ledger)?;

    let clean_target = sanitize_rel_path(target_rel_path)?;
    if clean_target.as_os_str().is_empty() {
        return Err(DeployError::UnsafePath(target_rel_path.to_path_buf()));
    }
    if !source_file.is_file() {
        return Err(DeployError::SourceNotFound(source_file.to_path_buf()));
    }

    let dst = install.project_dir.join(&clean_target);

    match policy {
        ConfigPolicy::SeedOnce => {
            if dst.exists() {
                return Ok(ConfigDeployOutcome::SkippedExisting);
            }
            copy_and_record_file(source_file, &dst, &install.project_dir, layout, mod_id, ledger)?;
            Ok(ConfigDeployOutcome::Written)
        }
        ConfigPolicy::AlwaysSync => {
            if dst.is_file() {
                let current_hash = sha256_file(&dst)?;
                let incoming_hash = sha256_file(source_file)?;
                if current_hash == incoming_hash {
                    record_deployed_file(
                        Some(source_file),
                        &dst,
                        &install.project_dir,
                        layout,
                        mod_id,
                        incoming_hash,
                        ledger,
                    )?;
                    return Ok(ConfigDeployOutcome::Unchanged);
                }

                let backup_path = layout
                    .config_backups_dir()
                    .join(next_timestamp_tag())
                    .join(&clean_target);
                if let Some(parent) = backup_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&dst, &backup_path)?;

                copy_and_record_file(
                    source_file,
                    &dst,
                    &install.project_dir,
                    layout,
                    mod_id,
                    ledger,
                )?;
                Ok(ConfigDeployOutcome::Overwritten { backup_path })
            } else {
                copy_and_record_file(
                    source_file,
                    &dst,
                    &install.project_dir,
                    layout,
                    mod_id,
                    ledger,
                )?;
                Ok(ConfigDeployOutcome::Written)
            }
        }
    }
}

fn next_timestamp_tag() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = BACKUP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{millis}-{seq}")
}
