use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::UE4SS_MOD_ID;
use crate::layout::AppDataLayout;
use crate::manifest::SquadPackManifest;
use crate::merger::{IRR_MOD_MERGER_MOD_ID, MERGED_PAK_BASENAME};
use crate::platform::GameInstall;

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileReport {
    /// Tracked file paths removed from `ledger.files` because they no longer exist on disk.
    pub removed_files: Vec<String>,
    /// Mod IDs removed from `ledger.mods` because one or more owned files (or UE4SS binaries) were missing.
    pub dropped_mods: Vec<String>,
    /// True if `ledger.merge_fingerprint` was cleared because a **Merge Input** mod or merged `.pak` was missing.
    pub cleared_merge_fingerprint: bool,
}

impl ReconcileReport {
    pub fn changed(&self) -> bool {
        !self.removed_files.is_empty()
            || !self.dropped_mods.is_empty()
            || self.cleared_merge_fingerprint
    }
}

/// Reconciles the **Deployment Ledger** against the game directory using fast `stat`
/// (`Path::is_file`) checks without hashing.
///
/// No-ops while **Vanilla Mode** is active. Removes missing paths from `ledger.files`,
/// drops `ledger.mods[mod_id]` for any non-shared mod missing one or more owned files
/// (clearing `ledger.merge_fingerprint` when that mod has `requires_merge: true`),
/// drops `ledger.mods["ue4ss"]` if `Binaries/Win64/dwmapi.dll` or `Binaries/Win64/ue4ss/UE4SS.dll`
/// is missing, and clears `ledger.merge_fingerprint` if `pakchunk999-irrmm_P.pak` is missing.
pub fn reconcile_ledger_with_disk(
    install: &GameInstall,
    manifest: Option<&SquadPackManifest>,
    ledger: &mut DeploymentLedger,
) -> ReconcileReport {
    let mut report = ReconcileReport::default();
    if ledger.vanilla_mode {
        return report;
    }

    let mut missing_files = Vec::new();
    let mut affected_mod_ids: BTreeSet<String> = BTreeSet::new();

    for (rel_path, entry) in &ledger.files {
        if !install.project_dir.join(rel_path).is_file() {
            missing_files.push(rel_path.clone());
            if !entry.shared && entry.mod_id != SHARED_MOD_ID {
                affected_mod_ids.insert(entry.mod_id.clone());
            }
        }
    }

    for rel_path in &missing_files {
        ledger.files.remove(rel_path);
    }
    report.removed_files = missing_files;

    for mod_id in &affected_mod_ids {
        if ledger.mods.remove(mod_id).is_some() {
            report.dropped_mods.push(mod_id.clone());
        }

        let requires_merge = manifest.is_some_and(|m| {
            m.mods
                .iter()
                .any(|entry| entry.id == *mod_id && entry.requires_merge)
        });
        if (requires_merge || mod_id == IRR_MOD_MERGER_MOD_ID) && ledger.merge_fingerprint.is_some()
        {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }
    }

    if ledger.mods.contains_key(UE4SS_MOD_ID) {
        let dwmapi_present = install
            .ue4ss_dir
            .parent()
            .is_some_and(|win64| win64.join("dwmapi.dll").is_file());
        let ue4ss_dll_present = install.ue4ss_dir.join("UE4SS.dll").is_file();
        if !dwmapi_present || !ue4ss_dll_present {
            ledger.mods.remove(UE4SS_MOD_ID);
            report.dropped_mods.push(UE4SS_MOD_ID.to_string());
        }
    }

    if ledger.merge_fingerprint.is_some() {
        let merged_pak = install
            .paks_dir
            .join(format!("{MERGED_PAK_BASENAME}.pak"));
        if !merged_pak.is_file() {
            ledger.merge_fingerprint = None;
            report.cleared_merge_fingerprint = true;
        }
    }

    report.dropped_mods.sort();
    report
}

#[derive(Debug, Error)]
pub enum MaintenanceError {
    #[error("Cannot run maintenance operations while Vanilla Mode is active.")]
    VanillaModeActive,
    #[error("Deployment Ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClearArchiveCacheReport {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetModTrackingReport {
    pub removed_ledger: bool,
    pub removed_staged_files: usize,
    pub freed_bytes: u64,
}

fn measure_directory_files(dir: &Path) -> io::Result<(usize, u64)> {
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];

    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                file_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            }
        }
    }

    Ok((file_count, total_bytes))
}

/// Deletes cached downloaded archives under `layout.archives_dir()` while keeping
/// the **Deployment Ledger**, **Staging Area**, `settings.json`, and `backups/` intact.
/// Refuses while **Vanilla Mode** is active.
pub fn clear_archive_cache_in_layout(
    layout: &AppDataLayout,
) -> Result<ClearArchiveCacheReport, MaintenanceError> {
    let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let ledger = DeploymentLedger::load(&layout.ledger_path())?;
    if ledger.vanilla_mode {
        return Err(MaintenanceError::VanillaModeActive);
    }

    let archives_dir = layout.archives_dir();
    if !archives_dir.exists() {
        return Ok(ClearArchiveCacheReport::default());
    }

    let (removed_files, freed_bytes) = if archives_dir.is_dir() {
        measure_directory_files(&archives_dir)?
    } else {
        let len = fs::metadata(&archives_dir)?.len();
        (1, len)
    };

    if archives_dir.is_dir() {
        fs::remove_dir_all(&archives_dir)?;
    } else {
        fs::remove_file(&archives_dir)?;
    }

    Ok(ClearArchiveCacheReport {
        removed_files,
        freed_bytes,
    })
}

/// Deletes `ledger.json` and the **Staging Area** (`staged/`) while preserving
/// `settings.json`, `backups/`, and cached archives under `archives/`.
/// Refuses while **Vanilla Mode** is active.
pub fn reset_mod_tracking_in_layout(
    layout: &AppDataLayout,
) -> Result<ResetModTrackingReport, MaintenanceError> {
    let _guard = ledger_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let ledger = DeploymentLedger::load(&layout.ledger_path())?;
    if ledger.vanilla_mode {
        return Err(MaintenanceError::VanillaModeActive);
    }

    let mut report = ResetModTrackingReport::default();

    let ledger_path = layout.ledger_path();
    if ledger_path.exists() {
        fs::remove_file(&ledger_path)?;
        report.removed_ledger = true;
    }

    let staged_root = layout.staged_root();
    if staged_root.exists() {
        let (removed_staged_files, freed_bytes) = if staged_root.is_dir() {
            measure_directory_files(&staged_root)?
        } else {
            let len = fs::metadata(&staged_root)?.len();
            (1, len)
        };
        if staged_root.is_dir() {
            fs::remove_dir_all(&staged_root)?;
        } else {
            fs::remove_file(&staged_root)?;
        }
        report.removed_staged_files = removed_staged_files;
        report.freed_bytes = freed_bytes;
    }

    Ok(report)
}
