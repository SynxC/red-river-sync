use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::curator_draft::{CuratorDraft, CuratorDraftError};
use crate::downloader::{ModUpdateProgress, ModUpdateStage, ProgressSink};
use crate::downloads_watcher::is_supported_archive_path;
use crate::intake::{stage_and_deploy_mod_with_progress, IntakeError};
use crate::layout::AppDataLayout;
use crate::ledger::{DeploymentLedger, LedgerError};
use crate::manifest::{InstallRule, InstallTarget, ManifestError, ModEntry, ModSource};
use crate::mods_txt::{ModsTxt, ModsTxtError};
use crate::platform::GameInstall;
use crate::staging::{extract_archive_to_dir, sha256_file, StagingError};

static INSPECT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDownloadFile {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRuleMismatch {
    pub missing_from: Vec<String>,
    pub archive_top_level: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ApplyModUpdateOutcome {
    Applied { draft: CuratorDraft },
    LayoutMismatch { mismatch: InstallRuleMismatch },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveInspection {
    pub sha256: String,
    pub top_level_entries: Vec<String>,
    pub suggested_install_rules: Vec<InstallRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_ue4ss_requirement: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Error)]
pub enum CuratorApplyError {
    #[error("cannot apply Curator mod changes while Vanilla Mode is active")]
    VanillaModeActive,
    #[error("mod '{0}' was not found in the active Curator Draft")]
    ModNotFound(String),
    #[error("mod '{0}' was not added in this Curator Draft and cannot be removed here")]
    ModNotAddedInDraft(String),
    #[error("mod '{0}' already exists in the Squad Pack manifest")]
    DuplicateModId(String),
    #[error("mod '{0}' uses a non-Nexus (direct) source and cannot be updated via Nexus archives")]
    NonNexusMod(String),
    #[error("invalid Curator update request: {0}")]
    InvalidRequest(String),
    #[error("archive SHA-256 mismatch: expected {expected}, got {actual}")]
    ArchiveHashMismatch { expected: String, actual: String },
    #[error(
        "flat UE4SS archive is not supported: 'Scripts/' or 'dlls/' is at the archive root without a mod folder. Without a named folder, the mod would deploy to ue4ss/Mods/<mod-id>/ and not match mods.txt or an existing install. Repackage it inside a named mod folder (e.g. ModName/Scripts/)."
    )]
    FlatUe4ssArchive,
    #[error(
        "invalid ue4ss_mods install rule '{0}': every ue4ss_mods rule must end in a real folder name (not '.' or empty)"
    )]
    InvalidUe4ssRuleFolder(String),
    #[error(
        "archive layout does not match install_rules (missing: {}, archive top-level: {})",
        .0.missing_from.join(", "),
        .0.archive_top_level.join(", ")
    )]
    InstallRuleMismatch(InstallRuleMismatch),
    #[error("archive staging/extraction failed: {0}")]
    Staging(#[from] StagingError),
    #[error("deployment failed: {0}")]
    Intake(#[from] IntakeError),
    #[error("manifest validation failed: {0}")]
    ManifestValidation(#[from] ManifestError),
    #[error("Curator Draft error: {0}")]
    Draft(#[from] CuratorDraftError),
    #[error("Deployment Ledger error: {0}")]
    Ledger(#[from] LedgerError),
    #[error("mods.txt error: {0}")]
    ModsTxt(#[from] ModsTxtError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// RAII guard for a temporary archive-inspection directory under the app data root.
pub(crate) struct TempInspectDir {
    path: PathBuf,
}

impl TempInspectDir {
    pub(crate) fn create(layout: &AppDataLayout, prefix: &str) -> Result<Self, io::Error> {
        fs::create_dir_all(layout.root())?;
        let counter = INSPECT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = layout.root().join(format!(
            ".{prefix}-{}-{counter}",
            std::process::id()
        ));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempInspectDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Lists recent `.zip`, `.7z`, and `.rar` archives in `dir`, newest first,
/// skipping in-progress browser temp files (`.crdownload`, `.part`, `.tmp`).
pub fn list_recent_downloads_in_dir(
    dir: &Path,
    limit: usize,
) -> Result<Vec<RecentDownloadFile>, io::Error> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !is_supported_archive_path(&path) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let modified_epoch_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push(RecentDownloadFile {
            name,
            path: path.to_string_lossy().into_owned(),
            size_bytes: meta.len(),
            modified_epoch_ms,
        });
    }

    files.sort_by(|a, b| {
        b.modified_epoch_ms
            .cmp(&a.modified_epoch_ms)
            .then_with(|| a.name.cmp(&b.name))
    });
    files.truncate(limit);
    Ok(files)
}

pub fn list_top_level_entries(dir: &Path) -> Result<Vec<String>, io::Error> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            entries.push(format!("{name}/"));
        } else {
            entries.push(name);
        }
    }
    entries.sort();
    Ok(entries)
}

fn is_pak_asset(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            ext.eq_ignore_ascii_case("pak")
                || ext.eq_ignore_ascii_case("ucas")
                || ext.eq_ignore_ascii_case("utoc")
        })
        .unwrap_or(false)
}

fn dir_contains_pak_asset(path: &Path) -> bool {
    if path.is_file() {
        return is_pak_asset(path);
    }
    if !path.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && is_pak_asset(&p) {
            return true;
        }
        if p.is_dir() && dir_contains_pak_asset(&p) {
            return true;
        }
    }
    false
}

fn resolve_rule_source(staged_dir: &Path, from: &str) -> Option<PathBuf> {
    let trimmed = from.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Some(staged_dir.to_path_buf());
    }
    let normalized = trimmed.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        Some(staged_dir.to_path_buf())
    } else {
        Some(staged_dir.join(clean))
    }
}

/// Validates that every `install_rules[].from` exists in `staged_dir` and that
/// `paks_mods`/`logic_mods` rules contain at least one `.pak`/`.ucas`/`.utoc` file.
pub fn validate_install_rules(
    staged_dir: &Path,
    rules: &[InstallRule],
) -> Result<(), InstallRuleMismatch> {
    let archive_top_level = list_top_level_entries(staged_dir).unwrap_or_default();
    let mut missing_from = Vec::new();

    for rule in rules {
        let Some(source_path) = resolve_rule_source(staged_dir, &rule.from) else {
            missing_from.push(rule.from.clone());
            continue;
        };

        if !source_path.exists() {
            missing_from.push(rule.from.clone());
            continue;
        }

        if matches!(rule.to, InstallTarget::PaksMods | InstallTarget::LogicMods)
            && !dir_contains_pak_asset(&source_path)
        {
            missing_from.push(format!(
                "{} (no .pak/.ucas/.utoc files found)",
                rule.from
            ));
        }
    }

    if missing_from.is_empty() {
        Ok(())
    } else {
        Err(InstallRuleMismatch {
            missing_from,
            archive_top_level,
        })
    }
}

/// Applies a Curator-selected downloaded archive to an existing Nexus **Mod Entry**
/// in the **Curator Draft**: hashes & inspects the archive against `install_rules`,
/// stages and deploys it (updating the **Deployment Ledger** and cleaning old-version
/// files), updates the draft, and persists `curator-draft.json`.
#[allow(clippy::too_many_arguments)]
pub fn apply_curator_mod_update(
    draft: &CuratorDraft,
    mod_id: &str,
    target_file_id: u64,
    target_version: &str,
    archive_path: &Path,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
    sink: &dyn ProgressSink,
) -> Result<CuratorDraft, CuratorApplyError> {
    if ledger.vanilla_mode {
        return Err(CuratorApplyError::VanillaModeActive);
    }

    let trimmed_version = target_version.trim();
    if trimmed_version.is_empty() {
        return Err(CuratorApplyError::InvalidRequest(
            "target_version must not be empty".to_string(),
        ));
    }
    if target_file_id == 0 {
        return Err(CuratorApplyError::InvalidRequest(
            "target_file_id must be greater than 0".to_string(),
        ));
    }
    if !archive_path.is_file() {
        return Err(CuratorApplyError::InvalidRequest(format!(
            "archive file does not exist: {}",
            archive_path.display()
        )));
    }

    let mod_idx = draft
        .manifest
        .mods
        .iter()
        .position(|m| m.id == mod_id)
        .ok_or_else(|| CuratorApplyError::ModNotFound(mod_id.to_string()))?;

    let existing = &draft.manifest.mods[mod_idx];
    let (game_domain, nexus_mod_id) = match &existing.source {
        ModSource::Nexus {
            game_domain,
            mod_id: nexus_mod_id,
            ..
        } => (game_domain.clone(), *nexus_mod_id),
        ModSource::Direct { .. } => {
            return Err(CuratorApplyError::NonNexusMod(mod_id.to_string()));
        }
    };

    let file_size = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
    sink.emit(ModUpdateProgress::new(
        mod_id,
        ModUpdateStage::Verifying,
        file_size,
        Some(file_size),
        None,
    ));

    let actual_sha256 = match sha256_file(archive_path) {
        Ok(sha) => sha,
        Err(err) => {
            sink.emit(ModUpdateProgress::new(
                mod_id,
                ModUpdateStage::Failed,
                file_size,
                Some(file_size),
                Some(err.to_string()),
            ));
            return Err(CuratorApplyError::Staging(err));
        }
    };

    // Extract to a temp inspection dir and validate install_rules before touching
    // the game directory, Deployment Ledger, or Curator Draft.
    {
        let temp_inspect = TempInspectDir::create(layout, "curator-inspect")?;
        if let Err(err) = extract_archive_to_dir(archive_path, temp_inspect.path()) {
            sink.emit(ModUpdateProgress::new(
                mod_id,
                ModUpdateStage::Failed,
                file_size,
                Some(file_size),
                Some(err.to_string()),
            ));
            return Err(CuratorApplyError::Staging(err));
        }

        if let Err(mismatch) = validate_install_rules(temp_inspect.path(), &existing.install_rules)
        {
            let err = CuratorApplyError::InstallRuleMismatch(mismatch);
            sink.emit(ModUpdateProgress::new(
                mod_id,
                ModUpdateStage::Failed,
                file_size,
                Some(file_size),
                Some(err.to_string()),
            ));
            return Err(err);
        }
    }

    let mut updated_entry = existing.clone();
    updated_entry.version = trimmed_version.to_string();
    updated_entry.source = ModSource::Nexus {
        game_domain,
        mod_id: nexus_mod_id,
        file_id: target_file_id,
    };
    updated_entry.sha256 = actual_sha256.clone();
    // Do NOT compute expected_files here; C4 export fingerprints mods from the ledger.
    updated_entry.expected_files.clear();

    let mut next_draft = draft.clone();
    next_draft.manifest.mods[mod_idx] = updated_entry.clone();
    if let Err(err) = next_draft.manifest.validate() {
        sink.emit(ModUpdateProgress::new(
            mod_id,
            ModUpdateStage::Failed,
            file_size,
            Some(file_size),
            Some(err.to_string()),
        ));
        return Err(CuratorApplyError::ManifestValidation(err));
    }

    let deploy_result = stage_and_deploy_mod_with_progress(
        archive_path,
        &actual_sha256,
        &updated_entry,
        install,
        layout,
        ledger,
        |stage| {
            sink.emit(ModUpdateProgress::new(
                mod_id,
                stage,
                file_size,
                Some(file_size),
                None,
            ));
        },
    );

    if let Err(err) = deploy_result {
        sink.emit(ModUpdateProgress::new(
            mod_id,
            ModUpdateStage::Failed,
            file_size,
            Some(file_size),
            Some(err.to_string()),
        ));
        return Err(CuratorApplyError::Intake(err));
    }

    if !next_draft.updated_mod_ids.iter().any(|id| id == mod_id)
        && !next_draft.added_mod_ids.iter().any(|id| id == mod_id)
    {
        next_draft.updated_mod_ids.push(mod_id.to_string());
    }
    next_draft.exported_pack_version = None;

    next_draft.save_atomic(&layout.curator_draft_path())?;

    sink.emit(ModUpdateProgress::new(
        mod_id,
        ModUpdateStage::Done,
        file_size,
        Some(file_size),
        None,
    ));

    Ok(next_draft)
}

fn last_normal_segment(from: &str) -> Option<String> {
    let normalized = from.trim().replace('\\', "/");
    Path::new(&normalized)
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => part.to_str().map(str::to_string),
            _ => None,
        })
        .next_back()
}

/// Enforces the C3 UE4SS folder-name guardrail: every `ue4ss_mods` rule must
/// end in a real folder name (never `.` or empty).
pub fn validate_ue4ss_rule_folder_names(rules: &[InstallRule]) -> Result<(), CuratorApplyError> {
    for rule in rules {
        if rule.to == InstallTarget::Ue4ssMods && last_normal_segment(&rule.from).is_none() {
            return Err(CuratorApplyError::InvalidUe4ssRuleFolder(rule.from.clone()));
        }
    }
    Ok(())
}

fn dir_has_child_dir_ci(dir: &Path, target_name: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.path().is_dir()
            && entry
                .file_name()
                .to_str()
                .map(|n| n.eq_ignore_ascii_case(target_name))
                .unwrap_or(false)
    })
}

fn dir_has_direct_pak_asset(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.path().is_file() && is_pak_asset(&entry.path()))
}

fn rel_posix_string(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn walk_infer_rules(root: &Path, current: &Path, rules: &mut Vec<InstallRule>) -> io::Result<()> {
    let is_root = current == root;
    let dir_name = current
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();

    // Rule 1: `ue4ss/Mods/<Folder>/`
    if !is_root && dir_name.eq_ignore_ascii_case("ue4ss") {
        let mut child_entries: Vec<PathBuf> = fs::read_dir(current)?
            .flatten()
            .map(|e| e.path())
            .collect();
        child_entries.sort();

        for child in child_entries {
            if child.is_dir()
                && child
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.eq_ignore_ascii_case("Mods"))
                    .unwrap_or(false)
            {
                let mut mod_folders: Vec<PathBuf> = fs::read_dir(&child)?
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();
                mod_folders.sort();
                for folder in mod_folders {
                    rules.push(InstallRule {
                        from: rel_posix_string(root, &folder),
                        to: InstallTarget::Ue4ssMods,
                        enable_in_mods_txt: Some(true),
                    });
                }
            }
        }
        return Ok(());
    }

    // Rule 3: `LogicMods/` directory
    if !is_root && dir_name.eq_ignore_ascii_case("LogicMods") {
        if dir_contains_pak_asset(current) {
            rules.push(InstallRule {
                from: rel_posix_string(root, current),
                to: InstallTarget::LogicMods,
                enable_in_mods_txt: None,
            });
        }
        return Ok(());
    }

    // Rule 2: `<Folder>/Scripts/` or `<Folder>/dlls/` at any non-root depth.
    // Still inspect sibling `.pak`/`.ucas`/`.utoc` files and non-Scripts/dlls
    // subdirectories (e.g. `LogicMods/`) so wrapped hybrid archives infer all rules.
    if !is_root && (dir_has_child_dir_ci(current, "Scripts") || dir_has_child_dir_ci(current, "dlls"))
    {
        rules.push(InstallRule {
            from: rel_posix_string(root, current),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        });
        if dir_has_direct_pak_asset(current) {
            rules.push(InstallRule {
                from: rel_posix_string(root, current),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            });
        }
        let mut subdirs: Vec<PathBuf> = fs::read_dir(current)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| {
                            n.eq_ignore_ascii_case("Scripts") || n.eq_ignore_ascii_case("dlls")
                        })
                        .unwrap_or(false)
            })
            .collect();
        subdirs.sort();
        for subdir in subdirs {
            walk_infer_rules(root, &subdir, rules)?;
        }
        return Ok(());
    }

    // Rule 4: Directory containing `.pak`/`.ucas`/`.utoc` directly outside `LogicMods/`
    if dir_has_direct_pak_asset(current) {
        rules.push(InstallRule {
            from: rel_posix_string(root, current),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        });
    }

    let mut subdirs: Vec<PathBuf> = fs::read_dir(current)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subdirs.sort();

    for subdir in subdirs {
        walk_infer_rules(root, &subdir, rules)?;
    }

    Ok(())
}

/// Inspects a downloaded mod archive by extracting it to a temp dir, hashing it,
/// inferring `install_rules` and `ue4ss_requirement`, and cleaning up the temp dir.
/// Enforces the C3 flat-archive UE4SS blocking error (`Scripts/` or `dlls/` at root).
pub fn inspect_mod_archive(
    archive_path: &Path,
    layout: &AppDataLayout,
) -> Result<ArchiveInspection, CuratorApplyError> {
    if !archive_path.is_file() {
        return Err(CuratorApplyError::InvalidRequest(format!(
            "archive file does not exist: {}",
            archive_path.display()
        )));
    }

    let sha256 = sha256_file(archive_path)?;
    let temp_inspect = TempInspectDir::create(layout, "curator-add-inspect")?;
    extract_archive_to_dir(archive_path, temp_inspect.path())?;

    // Flat-archive UE4SS blocking guardrail: `Scripts/` or `dlls/` directly at archive root.
    if dir_has_child_dir_ci(temp_inspect.path(), "Scripts")
        || dir_has_child_dir_ci(temp_inspect.path(), "dlls")
    {
        return Err(CuratorApplyError::FlatUe4ssArchive);
    }

    let top_level_entries = list_top_level_entries(temp_inspect.path())?;
    let mut suggested_install_rules = Vec::new();
    walk_infer_rules(
        temp_inspect.path(),
        temp_inspect.path(),
        &mut suggested_install_rules,
    )?;

    // Deduplicate rules while preserving order
    let mut deduped = Vec::new();
    for rule in suggested_install_rules {
        if !deduped.contains(&rule) {
            deduped.push(rule);
        }
    }

    let depends_on_ue4ss = deduped
        .iter()
        .any(|r| matches!(r.to, InstallTarget::Ue4ssMods | InstallTarget::LogicMods));
    let suggested_ue4ss_requirement = if depends_on_ue4ss {
        Some(">=3.0.0".to_string())
    } else {
        None
    };

    let mut warnings = Vec::new();
    if deduped.is_empty() {
        warnings.push(
            "Could not infer install rules automatically. Add rules manually or check the archive layout."
                .to_string(),
        );
    }

    Ok(ArchiveInspection {
        sha256,
        top_level_entries,
        suggested_install_rules: deduped,
        suggested_ue4ss_requirement,
        warnings,
    })
}

/// Validates and installs a brand-new **Mod Entry** into the game directory and
/// appends it to the **Curator Draft** (`added_mod_ids`).
pub fn add_mod_to_curator_draft(
    draft: &CuratorDraft,
    mut entry: ModEntry,
    archive_path: &Path,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
    sink: &dyn ProgressSink,
) -> Result<CuratorDraft, CuratorApplyError> {
    if ledger.vanilla_mode {
        return Err(CuratorApplyError::VanillaModeActive);
    }
    if !archive_path.is_file() {
        return Err(CuratorApplyError::InvalidRequest(format!(
            "archive file does not exist: {}",
            archive_path.display()
        )));
    }
    if entry.install_rules.is_empty() {
        return Err(CuratorApplyError::InvalidRequest(
            "at least one install rule is required".to_string(),
        ));
    }

    // Enforce UE4SS folder-name guardrail before touching anything
    validate_ue4ss_rule_folder_names(&entry.install_rules)?;

    // Reject duplicate mod IDs upfront
    if draft.manifest.mods.iter().any(|m| m.id == entry.id) {
        return Err(CuratorApplyError::DuplicateModId(entry.id));
    }

    // Confirm archive SHA-256 matches entry.sha256
    let actual_sha256 = sha256_file(archive_path)?;
    let expected_sha = entry.sha256.trim().to_ascii_lowercase();
    if actual_sha256 != expected_sha {
        return Err(CuratorApplyError::ArchiveHashMismatch {
            expected: expected_sha,
            actual: actual_sha256,
        });
    }
    entry.sha256 = actual_sha256.clone();
    // Do NOT compute expected_files here; C4 export fingerprints mods from the ledger.
    entry.expected_files.clear();

    // Extract to temp inspection dir and validate install_rules
    {
        let temp_inspect = TempInspectDir::create(layout, "curator-add-validate")?;
        extract_archive_to_dir(archive_path, temp_inspect.path())?;
        validate_install_rules(temp_inspect.path(), &entry.install_rules)
            .map_err(CuratorApplyError::InstallRuleMismatch)?;
    }

    // Check that the resulting draft manifest passes validate() before deploying
    let mut next_draft = draft.clone();
    next_draft.manifest.mods.push(entry.clone());
    next_draft.manifest.validate()?;

    let file_size = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
    let mod_id = entry.id.clone();
    sink.emit(ModUpdateProgress::new(
        &mod_id,
        ModUpdateStage::Verifying,
        file_size,
        Some(file_size),
        None,
    ));

    let deploy_result = stage_and_deploy_mod_with_progress(
        archive_path,
        &actual_sha256,
        &entry,
        install,
        layout,
        ledger,
        |stage| {
            sink.emit(ModUpdateProgress::new(
                &mod_id,
                stage,
                file_size,
                Some(file_size),
                None,
            ));
        },
    );

    if let Err(err) = deploy_result {
        sink.emit(ModUpdateProgress::new(
            &mod_id,
            ModUpdateStage::Failed,
            file_size,
            Some(file_size),
            Some(err.to_string()),
        ));
        return Err(CuratorApplyError::Intake(err));
    }

    if !next_draft.added_mod_ids.iter().any(|id| id == &mod_id) {
        next_draft.added_mod_ids.push(mod_id.clone());
    }
    next_draft.exported_pack_version = None;
    next_draft.save_atomic(&layout.curator_draft_path())?;

    sink.emit(ModUpdateProgress::new(
        &mod_id,
        ModUpdateStage::Done,
        file_size,
        Some(file_size),
        None,
    ));

    Ok(next_draft)
}

fn prune_empty_ancestors(start_dir: &Path, stop_dirs: &[PathBuf]) {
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

/// Removes a mod that was added in the current **Curator Draft** (`added_mod_ids`):
/// deletes its ledger-owned files, prunes empty directories, removes its `mods.txt`
/// entry, drops `ledger.mods[mod_id]`, and removes it from the draft.
pub fn remove_added_mod_from_curator_draft(
    draft: &CuratorDraft,
    mod_id: &str,
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<CuratorDraft, CuratorApplyError> {
    if ledger.vanilla_mode {
        return Err(CuratorApplyError::VanillaModeActive);
    }
    if !draft.added_mod_ids.iter().any(|id| id == mod_id) {
        return Err(CuratorApplyError::ModNotAddedInDraft(mod_id.to_string()));
    }

    let mod_entry = draft
        .manifest
        .mods
        .iter()
        .find(|m| m.id == mod_id)
        .cloned()
        .ok_or_else(|| CuratorApplyError::ModNotFound(mod_id.to_string()))?;

    let stop_dirs = vec![
        install.project_dir.clone(),
        install.paks_dir.clone(),
        install.mods_dir.clone(),
        install.logic_mods_dir.clone(),
        install.ue4ss_dir.clone(),
        install.ue4ss_dir.join("Mods"),
    ];

    let owned_paths: Vec<String> = ledger
        .files
        .iter()
        .filter(|(_, file)| file.is_owned_by(mod_id))
        .map(|(rel_path, _)| rel_path.clone())
        .collect();

    for rel_path in owned_paths {
        let abs_path = install.project_dir.join(&rel_path);
        match fs::remove_file(&abs_path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(CuratorApplyError::Io(err)),
        }
        if let Some(parent) = abs_path.parent() {
            prune_empty_ancestors(parent, &stop_dirs);
        }
        ledger.files.remove(&rel_path);
    }

    // Remove mods.txt entries for any ue4ss_mods install rules on this mod
    let ue4ss_folders: Vec<String> = mod_entry
        .install_rules
        .iter()
        .filter(|r| r.to == InstallTarget::Ue4ssMods)
        .filter_map(|r| last_normal_segment(&r.from))
        .collect();

    if !ue4ss_folders.is_empty() {
        let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
        if mods_txt_path.is_file() {
            let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
            let mut changed = false;
            for folder in &ue4ss_folders {
                if mods_txt.remove_mod(folder) {
                    changed = true;
                }
            }
            if changed {
                mods_txt.save(&mods_txt_path)?;
            }
        }
    }

    ledger.mods.remove(mod_id);

    let mut next_draft = draft.clone();
    next_draft.manifest.mods.retain(|m| m.id != mod_id);
    next_draft.added_mod_ids.retain(|id| id != mod_id);
    next_draft.updated_mod_ids.retain(|id| id != mod_id);
    next_draft.exported_pack_version = None;
    next_draft.save_atomic(&layout.curator_draft_path())?;

    Ok(next_draft)
}

