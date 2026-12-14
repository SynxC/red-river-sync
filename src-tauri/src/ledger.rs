use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use crate::reconcile::{
    clear_archive_cache_in_layout, reconcile_ledger_with_disk, reset_mod_tracking_in_layout,
    ClearArchiveCacheReport, MaintenanceError, ReconcileReport, ResetModTrackingReport,
};

pub const LEDGER_SCHEMA_VERSION: u32 = 1;
/// Owner ID used for shared files (such as `ue4ss/Mods/mods.txt`) that belong to
/// multiple mods and must never be deleted by single-mod cleanup or uninstall.
pub const SHARED_MOD_ID: &str = "shared";

fn is_false(value: &bool) -> bool {
    !*value
}

static LEDGER_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static LEDGER_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Process-wide lock serializing read-modify-write operations on `ledger.json`
/// across concurrent background tasks (such as the Downloads watcher) and commands.
pub fn ledger_io_lock() -> &'static Mutex<()> {
    LEDGER_IO_LOCK.get_or_init(|| Mutex::new(()))
}

/// Runs `f` with an exclusive lock over `ledger.json`, loading the **Deployment Ledger**,
/// applying mutations, and saving atomically on `Ok`.
pub fn with_locked_ledger<T, E, F>(ledger_path: &Path, f: F) -> Result<T, E>
where
    E: From<LedgerError>,
    F: FnOnce(&mut DeploymentLedger) -> Result<T, E>,
{
    with_locked_ledger_if_changed(ledger_path, |ledger| Ok((f(ledger)?, true)))
}

/// Runs `f` with an exclusive lock over `ledger.json`, loading the **Deployment Ledger**,
/// applying optional mutations, and saving atomically only when `f` returns `changed == true`.
pub fn with_locked_ledger_if_changed<T, E, F>(ledger_path: &Path, f: F) -> Result<T, E>
where
    E: From<LedgerError>,
    F: FnOnce(&mut DeploymentLedger) -> Result<(T, bool), E>,
{
    let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut ledger = DeploymentLedger::load(ledger_path)?;
    let (output, changed) = f(&mut ledger)?;
    if changed {
        ledger.save_atomic(ledger_path)?;
    }
    Ok(output)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployedFile {
    pub mod_id: String,
    pub sha256: String,
    /// Optional forward-slash path relative to `AppDataLayout.root()` pointing to
    /// the staged source file for Vanilla Mode restoration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// True for shared files (such as `ue4ss/Mods/mods.txt`) that single-mod
    /// cleanup or uninstall must never delete, while Vanilla Mode still removes
    /// and restores them cleanly.
    #[serde(default, skip_serializing_if = "is_false")]
    pub shared: bool,
}

impl DeployedFile {
    pub fn new(mod_id: impl Into<String>, sha256: impl Into<String>) -> Self {
        Self {
            mod_id: mod_id.into(),
            sha256: sha256.into(),
            source_path: None,
            shared: false,
        }
    }

    pub fn new_shared(sha256: impl Into<String>) -> Self {
        Self {
            mod_id: SHARED_MOD_ID.to_string(),
            sha256: sha256.into(),
            source_path: None,
            shared: true,
        }
    }

    /// Returns `true` when this file is exclusively owned by `mod_id` (not shared).
    pub fn is_owned_by(&self, mod_id: &str) -> bool {
        !self.shared && self.mod_id == mod_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployedMod {
    pub version: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentLedger {
    pub schema_version: u32,
    pub vanilla_mode: bool,
    pub merge_fingerprint: Option<String>,
    /// Map of `mod_id` to the pinned version and archive SHA-256 currently deployed.
    #[serde(default)]
    pub mods: BTreeMap<String, DeployedMod>,
    /// Map of forward-slash normalized paths relative to `GameInstall.project_dir`
    /// to their deployment metadata.
    pub files: BTreeMap<String, DeployedFile>,
    /// Mod IDs that the player has toggled off locally. Active files are removed
    /// from disk and `files` while `staged/` remains intact.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locally_disabled_mods: BTreeSet<String>,
    /// Per-mod snapshot of previously deployed files for locally disabled mods so
    /// toggling back on restores both archive-installed and adopted mods cleanly.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub disabled_mod_files: BTreeMap<String, BTreeMap<String, DeployedFile>>,
}

impl Default for DeploymentLedger {
    fn default() -> Self {
        Self {
            schema_version: LEDGER_SCHEMA_VERSION,
            vanilla_mode: false,
            merge_fingerprint: None,
            mods: BTreeMap::new(),
            files: BTreeMap::new(),
            locally_disabled_mods: BTreeSet::new(),
            disabled_mod_files: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("failed to parse deployment ledger: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub fn normalize_rel_path(path: impl AsRef<Path>) -> String {
    let normalized = path.as_ref().to_string_lossy().replace('\\', "/");
    normalized
        .strip_prefix("./")
        .unwrap_or(&normalized)
        .to_string()
}

impl DeploymentLedger {
    pub fn load(path: &Path) -> Result<Self, LedgerError> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(serde_json::from_str(&contents)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(LedgerError::Io(err)),
        }
    }

    pub fn record_file(&mut self, rel_path: impl AsRef<Path>, entry: DeployedFile) {
        self.files.insert(normalize_rel_path(rel_path), entry);
    }

    pub fn record_mod(
        &mut self,
        mod_id: impl Into<String>,
        version: impl Into<String>,
        sha256: impl Into<String>,
    ) {
        self.mods.insert(
            mod_id.into(),
            DeployedMod {
                version: version.into(),
                sha256: sha256.into(),
            },
        );
    }

    pub fn contains_rel_path(&self, rel_path: impl AsRef<Path>) -> bool {
        self.files.contains_key(&normalize_rel_path(rel_path))
    }

    pub fn remove_files_for_mod(&mut self, mod_id: &str) {
        self.files.retain(|_, entry| !entry.is_owned_by(mod_id));
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), LedgerError> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let serialized = serde_json::to_vec_pretty(self)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ledger.json");
        let counter = LEDGER_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".{file_name}.tmp-{}-{counter}",
            std::process::id()
        ));

        let write_result = (|| -> io::Result<()> {
            let mut file = File::create(&temp_path)?;
            file.write_all(&serialized)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(LedgerError::Io(err));
        }

        if let Err(err) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(LedgerError::Io(err));
        }

        Ok(())
    }
}
