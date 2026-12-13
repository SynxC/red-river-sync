use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{is_vanilla_or_merged_pak_stem, record_shared_file, DeployError};
use crate::layout::AppDataLayout;
use crate::ledger::{normalize_rel_path, DeployedFile, DeploymentLedger};
use crate::manifest::{InstallTarget, ManifestError, ModEntry, SquadPackManifest};
use crate::mods_txt::{ModsTxt, ModsTxtError};
use crate::platform::GameInstall;
use crate::quarantine::{detect_unmanaged_files, QuarantineError};
use crate::staging::{sha256_file, StagingError};

const UE4SS_CORE_MOD_FOLDERS: &[&str] = &[
    "bpmodloadermod",
    "keybinds",
    "cheatmanagerenablermod",
    "actordumpermod",
    "consolecommandsmod",
    "consoleenablermod",
    "splitscreenmod",
    "linetracemod",
    "bpml_genericfunctions",
    "shared",
];

const STOP_WORDS: &[&str] = &["and", "the", "of", "for", "mod", "irr", "a", "an", "in", "to"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionConfidence {
    /// Every file in `ModEntry.expected_files` exists on disk and matches its SHA-256 hash.
    Verified,
    /// `ModEntry.expected_files` matched on-disk paths, but one or more files had a different
    /// SHA-256 hash or were missing (user has a different version installed).
    VersionMismatch,
    /// Matched on-disk files via `install_rules` / UE4SS folder / PAK filename heuristics
    /// because the manifest does not yet include `expected_files` for this mod.
    Heuristic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedExistingMod {
    pub mod_id: String,
    pub mod_name: String,
    pub expected_version: String,
    pub confidence: DetectionConfidence,
    /// Normalized forward-slash paths relative to `GameInstall.project_dir`.
    pub matched_files: Vec<String>,
    /// Subset of `expected_files` whose on-disk SHA-256 differed (for `VersionMismatch`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mismatched_files: Vec<String>,
    /// Human-readable summary of how the existing mod was matched.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingModsScanReport {
    pub detected_mods: Vec<DetectedExistingMod>,
    /// Remaining unmanaged files not claimed by any detected mod.
    pub remaining_unmanaged_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptedModSummary {
    pub mod_id: String,
    pub mod_name: String,
    pub version: String,
    pub confidence: DetectionConfidence,
    pub files_adopted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptModsReport {
    pub adopted_mods: Vec<AdoptedModSummary>,
    pub total_files_adopted: usize,
}

#[derive(Debug, Error)]
pub enum AdoptError {
    #[error("cannot adopt existing mods while Vanilla Mode is active")]
    VanillaModeActive,
    #[error("invalid Squad Pack manifest: {0}")]
    Manifest(#[from] ManifestError),
    #[error("mod '{0}' was not found in the active Squad Pack manifest")]
    UnknownMod(String),
    #[error("mod '{0}' was not detected on disk")]
    NotDetected(String),
    #[error("mod '{0}' has a version/hash mismatch on disk; download the pinned version instead")]
    VersionMismatch(String),
    #[error("failed to scan unmanaged files: {0}")]
    Quarantine(#[from] QuarantineError),
    #[error("failed to hash file: {0}")]
    Hash(#[from] StagingError),
    #[error("mods.txt error: {0}")]
    ModsTxt(#[from] ModsTxtError),
    #[error("deployment ledger error: {0}")]
    Deploy(#[from] DeployError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Scans `install` for already-installed mods matching enabled, un-synced **Mod Entries**
/// in `manifest`. Uses exact SHA-256 verification when `expected_files` is present, and
/// falls back to path/filename heuristics when `expected_files` is empty.
pub fn scan_existing_mods(
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: &DeploymentLedger,
) -> Result<ExistingModsScanReport, AdoptError> {
    manifest.validate()?;

    let unmanaged_raw = detect_unmanaged_files(install, ledger)?;
    let unmanaged: Vec<String> = unmanaged_raw.into_iter().map(normalize_rel_path).collect();

    let candidate_mods: Vec<&ModEntry> = manifest
        .mods
        .iter()
        .filter(|m| m.enabled && !is_mod_already_synced(m, ledger))
        .collect();

    let mut detected_by_id: BTreeMap<String, DetectedExistingMod> = BTreeMap::new();
    let mut claimed_lower: HashSet<String> = HashSet::new();
    let paks_mods_prefix = rel_dir_prefix(&install.mods_dir, &install.project_dir);
    let paks_dir_prefix = rel_dir_prefix(&install.paks_dir, &install.project_dir);

    // Tier 1: Exact SHA-256 verification via `expected_files`
    let mut heuristic_mods: Vec<&ModEntry> = Vec::new();
    for mod_entry in &candidate_mods {
        if mod_entry.expected_files.is_empty() {
            heuristic_mods.push(mod_entry);
            continue;
        }

        let mut present_files = Vec::new();
        let mut mismatched_files = Vec::new();
        let mut missing_count = 0usize;

        for ef in &mod_entry.expected_files {
            let norm_rel = normalize_rel_path(&ef.rel_path);
            let resolved = resolve_expected_file_path(
                install,
                &norm_rel,
                &paks_mods_prefix,
                &paks_dir_prefix,
            );
            if let Some((actual_rel, full_path)) = resolved {
                let actual_sha = sha256_file(&full_path)?;
                present_files.push(actual_rel.clone());
                if !actual_sha.eq_ignore_ascii_case(&ef.sha256) {
                    mismatched_files.push(actual_rel);
                }
            } else {
                missing_count += 1;
            }
        }

        if present_files.is_empty() {
            continue;
        }

        present_files.sort();
        mismatched_files.sort();
        for f in &present_files {
            claimed_lower.insert(f.to_ascii_lowercase());
        }

        let (confidence, reason) = if missing_count == 0 && mismatched_files.is_empty() {
            (
                DetectionConfidence::Verified,
                format!(
                    "All {} file{} verified by SHA-256",
                    present_files.len(),
                    if present_files.len() == 1 { "" } else { "s" }
                ),
            )
        } else {
            let mut parts = Vec::new();
            if !mismatched_files.is_empty() {
                parts.push(format!(
                    "{} file{} with different hash",
                    mismatched_files.len(),
                    if mismatched_files.len() == 1 { "" } else { "s" }
                ));
            }
            if missing_count > 0 {
                parts.push(format!(
                    "{missing_count} expected file{} missing",
                    if missing_count == 1 { "" } else { "s" }
                ));
            }
            (
                DetectionConfidence::VersionMismatch,
                format!("Files found on disk, but {}", parts.join(" and ")),
            )
        };

        detected_by_id.insert(
            mod_entry.id.clone(),
            DetectedExistingMod {
                mod_id: mod_entry.id.clone(),
                mod_name: mod_entry.name.clone(),
                expected_version: mod_entry.version.clone(),
                confidence,
                matched_files: present_files,
                mismatched_files,
                reason,
            },
        );
    }

    // Tier 2: Heuristic detection for mods without `expected_files`
    let loose_paks = collect_loose_paks_dir_files(install, ledger)?;
    if !heuristic_mods.is_empty() && (!unmanaged.is_empty() || !loose_paks.is_empty()) {
        let logic_mods_prefix = rel_dir_prefix(&install.logic_mods_dir, &install.project_dir);
        let ue4ss_mods_prefix = rel_dir_prefix(&install.ue4ss_dir.join("Mods"), &install.project_dir);

        let available_unmanaged: Vec<&String> = unmanaged
            .iter()
            .filter(|f| !claimed_lower.contains(&f.to_ascii_lowercase()))
            .collect();
        let available_loose_paks: Vec<&String> = loose_paks
            .iter()
            .filter(|f| !claimed_lower.contains(&f.to_ascii_lowercase()))
            .collect();

        // Index UE4SS mod folders present on disk: lowercase folder -> (actual folder name, files)
        let mut ue4ss_folders: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
        for file in &available_unmanaged {
            if let Some(folder) = ue4ss_mod_folder_from_rel(file, &ue4ss_mods_prefix) {
                let folder_lower = folder.to_ascii_lowercase();
                if !UE4SS_CORE_MOD_FOLDERS.contains(&folder_lower.as_str()) {
                    let entry = ue4ss_folders
                        .entry(folder_lower)
                        .or_insert_with(|| (folder.to_string(), Vec::new()));
                    entry.1.push((*file).clone());
                }
            }
        }

        // Group unmanaged PAK/UCAS/UTOC files by target directory + stem
        let mut pak_groups: BTreeMap<PakGroupKey, Vec<String>> = BTreeMap::new();
        for file in available_unmanaged.iter().chain(available_loose_paks.iter()) {
            let target = if strip_prefix_ignore_ascii_case(file, &paks_mods_prefix).is_some() {
                Some(InstallTargetKey::PaksMods)
            } else if strip_prefix_ignore_ascii_case(file, &logic_mods_prefix).is_some() {
                Some(InstallTargetKey::LogicMods)
            } else if available_loose_paks.contains(file) {
                Some(InstallTargetKey::PaksMods)
            } else {
                None
            };

            let Some(target) = target else {
                continue;
            };
            if !is_pak_asset_rel(file) {
                continue;
            }
            let path = Path::new(file);
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem_lower = stem.to_ascii_lowercase();
            // Never claim IRR Mod Merger's merged output pak as a source mod.
            if stem_lower.starts_with("pakchunk999-irrmm") {
                continue;
            }
            let parent_lower = path
                .parent()
                .map(|p| normalize_rel_path(p).to_ascii_lowercase())
                .unwrap_or_default();
            pak_groups
                .entry(PakGroupKey {
                    target,
                    parent_lower,
                    stem_lower,
                })
                .or_default()
                .push((*file).clone());
        }

        // Per-mod matched files & reasons
        let mut mod_ue4ss_matches: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
        let mut claimed_ue4ss_folders: HashSet<String> = HashSet::new();

        // 2a. Match UE4SS folders (exact rule folder name or config folder name first, then fuzzy)
        for mod_entry in &heuristic_mods {
            let config_target_set: HashSet<String> = mod_entry
                .configs
                .iter()
                .map(|c| normalize_rel_path(&c.target_rel_path).to_ascii_lowercase())
                .collect();

            let mut explicit_folders: Vec<String> = Vec::new();
            for rule in &mod_entry.install_rules {
                if rule.to == InstallTarget::Ue4ssMods {
                    if let Some(name) = derive_explicit_folder_name(&rule.from) {
                        explicit_folders.push(name);
                    }
                }
            }
            for cfg in &mod_entry.configs {
                let norm_cfg = normalize_rel_path(&cfg.target_rel_path);
                if let Some(folder) = ue4ss_mod_folder_from_rel(&norm_cfg, &ue4ss_mods_prefix) {
                    explicit_folders.push(folder.to_string());
                }
            }

            let mut matched_files = Vec::new();
            let mut matched_folder_names = Vec::new();

            for folder in &explicit_folders {
                let key = folder.to_ascii_lowercase();
                if claimed_ue4ss_folders.contains(&key) {
                    continue;
                }
                if let Some((actual_name, files)) = ue4ss_folders.get(&key) {
                    let payload_files: Vec<String> = files
                        .iter()
                        .filter(|f| !config_target_set.contains(&f.to_ascii_lowercase()))
                        .cloned()
                        .collect();
                    if !payload_files.is_empty() {
                        claimed_ue4ss_folders.insert(key);
                        matched_folder_names.push(actual_name.clone());
                        matched_files.extend(payload_files);
                    }
                }
            }

            // Fuzzy fallback if mod has a Ue4ssMods rule with root `.` and no explicit folder matched
            let has_ue4ss_rule = mod_entry
                .install_rules
                .iter()
                .any(|r| r.to == InstallTarget::Ue4ssMods);
            if matched_files.is_empty() && has_ue4ss_rule {
                let tokens = mod_search_tokens(mod_entry, &explicit_folders);
                let best_folder = pick_unique_best(
                    ue4ss_folders
                        .iter()
                        .filter(|(folder_lower, _)| !claimed_ue4ss_folders.contains(*folder_lower))
                        .map(|(folder_lower, (actual_name, _))| {
                            (score_name_match(actual_name, &tokens), folder_lower.clone())
                        }),
                );

                if let Some(folder_lower) = best_folder {
                    if let Some((actual_name, files)) = ue4ss_folders.get(&folder_lower) {
                        let payload_files: Vec<String> = files
                            .iter()
                            .filter(|f| !config_target_set.contains(&f.to_ascii_lowercase()))
                            .cloned()
                            .collect();
                        if !payload_files.is_empty() {
                            claimed_ue4ss_folders.insert(folder_lower);
                            matched_folder_names.push(actual_name.clone());
                            matched_files.extend(payload_files);
                        }
                    }
                }
            }

            if !matched_files.is_empty() {
                mod_ue4ss_matches.insert(
                    mod_entry.id.clone(),
                    (matched_files, matched_folder_names),
                );
            }
        }

        // 2b. Match PAK / LogicMods groups
        let mut mod_pak_matches: HashMap<String, Vec<String>> = HashMap::new();
        let mut claimed_pak_groups: HashSet<PakGroupKey> = HashSet::new();

        // First pass: exact filename in install_rules
        for mod_entry in &heuristic_mods {
            for rule in &mod_entry.install_rules {
                let Some(target_key) = InstallTargetKey::from_install_target(rule.to) else {
                    continue;
                };
                if !is_pak_asset_rel(&rule.from) {
                    continue;
                }
                let Some(stem) = Path::new(&rule.from).file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let stem_lower = stem.to_ascii_lowercase();
                for (group_key, files) in &pak_groups {
                    if group_key.target == target_key
                        && group_key.stem_lower == stem_lower
                        && !claimed_pak_groups.contains(group_key)
                    {
                        claimed_pak_groups.insert(group_key.clone());
                        mod_pak_matches
                            .entry(mod_entry.id.clone())
                            .or_default()
                            .extend(files.iter().cloned());
                    }
                }
            }
        }

        // Second pass: fuzzy stem matching across unclaimed pak groups (unique best mod wins)
        for (group_key, files) in &pak_groups {
            if claimed_pak_groups.contains(group_key) {
                continue;
            }
            let best_mod_id = pick_unique_best(heuristic_mods.iter().filter_map(|mod_entry| {
                let wants_target = mod_entry
                    .install_rules
                    .iter()
                    .any(|r| InstallTargetKey::from_install_target(r.to) == Some(group_key.target));
                if !wants_target {
                    return None;
                }
                let extra_names = mod_ue4ss_matches
                    .get(&mod_entry.id)
                    .map(|(_, folders)| folders.as_slice())
                    .unwrap_or(&[]);
                let tokens = mod_search_tokens(mod_entry, extra_names);
                Some((
                    score_name_match(&group_key.stem_lower, &tokens),
                    mod_entry.id.clone(),
                ))
            }));

            if let Some(mod_id) = best_mod_id {
                claimed_pak_groups.insert(group_key.clone());
                mod_pak_matches
                    .entry(mod_id)
                    .or_default()
                    .extend(files.iter().cloned());
            }
        }

        // Combine PAK + UE4SS heuristic matches per mod
        for mod_entry in &heuristic_mods {
            let pak_files = mod_pak_matches.remove(&mod_entry.id).unwrap_or_default();
            let (ue4ss_files, ue4ss_folders_matched) = mod_ue4ss_matches
                .remove(&mod_entry.id)
                .unwrap_or_default();

            if pak_files.is_empty() && ue4ss_files.is_empty() {
                continue;
            }

            let mut matched_files = Vec::with_capacity(pak_files.len() + ue4ss_files.len());
            matched_files.extend(pak_files.iter().cloned());
            matched_files.extend(ue4ss_files.iter().cloned());
            matched_files.sort();
            matched_files.dedup();

            for f in &matched_files {
                claimed_lower.insert(f.to_ascii_lowercase());
            }

            let mut reason_parts = Vec::new();
            if !pak_files.is_empty() {
                reason_parts.push(format!(
                    "{} PAK file{}",
                    pak_files.len(),
                    if pak_files.len() == 1 { "" } else { "s" }
                ));
            }
            if !ue4ss_folders_matched.is_empty() {
                let folders_joined = ue4ss_folders_matched
                    .iter()
                    .map(|f| format!("'{f}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                reason_parts.push(format!("UE4SS folder {folders_joined}"));
            }

            detected_by_id.insert(
                mod_entry.id.clone(),
                DetectedExistingMod {
                    mod_id: mod_entry.id.clone(),
                    mod_name: mod_entry.name.clone(),
                    expected_version: mod_entry.version.clone(),
                    confidence: DetectionConfidence::Heuristic,
                    matched_files,
                    mismatched_files: Vec::new(),
                    reason: format!("Matched {} (unverified version)", reason_parts.join(" + ")),
                },
            );
        }
    }

    // Preserve manifest order for detected_mods
    let mut detected_mods = Vec::new();
    for mod_entry in &manifest.mods {
        if let Some(detected) = detected_by_id.remove(&mod_entry.id) {
            detected_mods.push(detected);
        }
    }

    let remaining_unmanaged_files: Vec<String> = unmanaged
        .into_iter()
        .filter(|f| !claimed_lower.contains(&f.to_ascii_lowercase()))
        .collect();

    Ok(ExistingModsScanReport {
        detected_mods,
        remaining_unmanaged_files,
    })
}

/// Adopts the specified already-installed mods into the **Staging Area** and
/// **Deployment Ledger** so Red River Sync tracks them (and Vanilla Mode can
/// cleanly remove and restore them).
pub fn adopt_existing_mods(
    manifest: &SquadPackManifest,
    mod_ids: &[String],
    install: &GameInstall,
    layout: &AppDataLayout,
    ledger: &mut DeploymentLedger,
) -> Result<AdoptModsReport, AdoptError> {
    if ledger.vanilla_mode {
        return Err(AdoptError::VanillaModeActive);
    }

    let scan = scan_existing_mods(manifest, install, ledger)?;
    let detected_map: HashMap<&str, &DetectedExistingMod> = scan
        .detected_mods
        .iter()
        .map(|d| (d.mod_id.as_str(), d))
        .collect();
    let manifest_map: HashMap<&str, &ModEntry> =
        manifest.mods.iter().map(|m| (m.id.as_str(), m)).collect();

    // Validate all requested mod_ids before mutating staging or ledger
    let mut requested_unique = Vec::new();
    let mut seen = HashSet::new();
    for mod_id in mod_ids {
        if !seen.insert(mod_id.as_str()) {
            continue;
        }
        let mod_entry = manifest_map
            .get(mod_id.as_str())
            .copied()
            .ok_or_else(|| AdoptError::UnknownMod(mod_id.clone()))?;
        let detected = detected_map
            .get(mod_id.as_str())
            .copied()
            .ok_or_else(|| AdoptError::NotDetected(mod_id.clone()))?;
        if detected.confidence == DetectionConfidence::VersionMismatch {
            return Err(AdoptError::VersionMismatch(mod_id.clone()));
        }
        requested_unique.push((mod_entry, detected));
    }

    let ue4ss_mods_prefix = rel_dir_prefix(&install.ue4ss_dir.join("Mods"), &install.project_dir);
    let mut adopted_mods = Vec::with_capacity(requested_unique.len());
    let mut total_files_adopted = 0usize;
    let mut mods_txt_folders_to_enable: BTreeSet<String> = BTreeSet::new();

    for (mod_entry, detected) in requested_unique {
        let staged_dir = layout.staged_dir(&mod_entry.id, &mod_entry.version);
        let mut files_adopted = 0usize;

        let enable_in_mods_txt = mod_entry
            .install_rules
            .iter()
            .find(|r| r.to == InstallTarget::Ue4ssMods)
            .and_then(|r| r.enable_in_mods_txt)
            .unwrap_or(mod_entry.enabled);

        for rel_path in &detected.matched_files {
            let disk_path = install.project_dir.join(rel_path);
            if !disk_path.is_file() {
                continue;
            }

            let staged_dst = staged_dir.join(rel_path);
            if let Some(parent) = staged_dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&disk_path, &staged_dst)?;

            let sha256 = sha256_file(&disk_path)?;
            let source_path = staged_dst
                .strip_prefix(layout.root())
                .ok()
                .map(normalize_rel_path);

            ledger.record_file(
                rel_path,
                DeployedFile {
                    mod_id: mod_entry.id.clone(),
                    sha256,
                    source_path,
                    shared: false,
                },
            );
            files_adopted += 1;

            if enable_in_mods_txt {
                if let Some(folder) = ue4ss_mod_folder_from_rel(rel_path, &ue4ss_mods_prefix) {
                    mods_txt_folders_to_enable.insert(folder.to_string());
                }
            }
        }

        ledger.locally_disabled_mods.remove(&mod_entry.id);
        ledger.disabled_mod_files.remove(&mod_entry.id);
        ledger.record_mod(
            &mod_entry.id,
            &mod_entry.version,
            mod_entry.sha256.trim().to_ascii_lowercase(),
        );

        total_files_adopted += files_adopted;
        adopted_mods.push(AdoptedModSummary {
            mod_id: mod_entry.id.clone(),
            mod_name: mod_entry.name.clone(),
            version: mod_entry.version.clone(),
            confidence: detected.confidence,
            files_adopted,
        });
    }

    if !mods_txt_folders_to_enable.is_empty() {
        let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
        let mut mods_txt = ModsTxt::load_or_default(&mods_txt_path)?;
        let mut changed = false;
        for folder in &mods_txt_folders_to_enable {
            if mods_txt.is_enabled(folder) != Some(true) {
                mods_txt.set_mod(folder, true);
                changed = true;
            }
        }
        if changed || !mods_txt_path.is_file() {
            mods_txt.save(&mods_txt_path)?;
        }
        // Always record mods.txt in the Deployment Ledger once an adopted UE4SS mod
        // relies on it, so it isn't left unmanaged and swept into quarantine.
        if mods_txt_path.is_file() {
            let sha256 = sha256_file(&mods_txt_path)?;
            record_shared_file(&mods_txt_path, &install.project_dir, sha256, ledger)?;
        }
    }

    Ok(AdoptModsReport {
        adopted_mods,
        total_files_adopted,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum InstallTargetKey {
    PaksMods,
    LogicMods,
}

impl InstallTargetKey {
    fn from_install_target(target: InstallTarget) -> Option<Self> {
        match target {
            InstallTarget::PaksMods => Some(Self::PaksMods),
            InstallTarget::LogicMods => Some(Self::LogicMods),
            InstallTarget::Ue4ssMods => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct PakGroupKey {
    target: InstallTargetKey,
    parent_lower: String,
    stem_lower: String,
}

/// Returns the candidate with the strictly highest non-zero score, or `None` if no
/// candidate scored above 0 or if there is a tie for first place.
fn pick_unique_best<T>(candidates: impl IntoIterator<Item = (u32, T)>) -> Option<T> {
    let mut best: Option<(u32, T)> = None;
    let mut tied = false;
    for (score, item) in candidates {
        if score == 0 {
            continue;
        }
        match &best {
            None => {
                best = Some((score, item));
                tied = false;
            }
            Some((best_score, _)) if score > *best_score => {
                best = Some((score, item));
                tied = false;
            }
            Some((best_score, _)) if score == *best_score => {
                tied = true;
            }
            _ => {}
        }
    }
    if tied {
        None
    } else {
        best.map(|(_, item)| item)
    }
}

fn ue4ss_mod_folder_from_rel<'a>(rel_path: &'a str, ue4ss_mods_prefix: &str) -> Option<&'a str> {
    let rest = strip_prefix_ignore_ascii_case(rel_path, ue4ss_mods_prefix)?;
    let (folder, _) = rest.split_once('/')?;
    Some(folder)
}

fn is_mod_already_synced(mod_entry: &ModEntry, ledger: &DeploymentLedger) -> bool {
    ledger.mods.get(&mod_entry.id).is_some_and(|installed| {
        installed.version == mod_entry.version
            && installed.sha256.eq_ignore_ascii_case(&mod_entry.sha256)
    })
}

fn rel_dir_prefix(dir: &Path, project_dir: &Path) -> String {
    let rel = dir
        .strip_prefix(project_dir)
        .map(normalize_rel_path)
        .unwrap_or_default();
    if rel.is_empty() || rel.ends_with('/') {
        rel
    } else {
        format!("{rel}/")
    }
}

fn strip_prefix_ignore_ascii_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if value.len() < prefix.len() {
        return None;
    }
    let (head, tail) = value.split_at(prefix.len());
    if head.eq_ignore_ascii_case(prefix) {
        Some(tail)
    } else {
        None
    }
}

fn is_pak_asset_rel(rel_path: &str) -> bool {
    Path::new(rel_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pak" | "ucas" | "utoc"))
        .unwrap_or(false)
}

fn derive_explicit_folder_name(from: &str) -> Option<String> {
    let normalized = from.replace('\\', "/");
    Path::new(&normalized)
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .next_back()
        .map(|s| s.to_string())
}

struct ModTokens {
    compact_phrases: Vec<String>,
    significant_words: Vec<String>,
}

fn mod_search_tokens(mod_entry: &ModEntry, extra_names: &[String]) -> ModTokens {
    let mut compact_phrases = Vec::new();
    let mut seen_phrases = HashSet::new();

    for raw in std::iter::once(mod_entry.name.as_str())
        .chain(std::iter::once(mod_entry.id.as_str()))
        .chain(extra_names.iter().map(String::as_str))
    {
        let compact = compact_alnum(raw);
        if compact.len() >= 4 && seen_phrases.insert(compact.clone()) {
            compact_phrases.push(compact);
        }
    }

    let mut significant_words = Vec::new();
    let mut seen_words = HashSet::new();
    for word in split_words(&mod_entry.name) {
        if word.len() >= 3 && !STOP_WORDS.contains(&word.as_str()) && seen_words.insert(word.clone())
        {
            significant_words.push(word);
        }
    }

    ModTokens {
        compact_phrases,
        significant_words,
    }
}

/// Collects top-level non-vanilla `.pak`/`.ucas`/`.utoc` files sitting directly inside
/// `install.paks_dir` (`Content/Paks/`). Many manual/Vortex installs place mod paks here
/// instead of `Content/Paks/~mods/`. Vanilla game paks and merger outputs are excluded,
/// and these files are never added to `remaining_unmanaged_files` for quarantine.
fn collect_loose_paks_dir_files(
    install: &GameInstall,
    ledger: &DeploymentLedger,
) -> Result<Vec<String>, AdoptError> {
    if !install.paks_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&install.paks_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(&install.project_dir) else {
            continue;
        };
        let norm_rel = normalize_rel_path(rel);
        if !is_pak_asset_rel(&norm_rel) || ledger.contains_rel_path(&norm_rel) {
            continue;
        }
        let stem_lower = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if is_vanilla_or_merged_pak_stem(&stem_lower) {
            continue;
        }
        out.push(norm_rel);
    }
    out.sort();
    Ok(out)
}

fn resolve_expected_file_path(
    install: &GameInstall,
    norm_rel: &str,
    paks_mods_prefix: &str,
    paks_dir_prefix: &str,
) -> Option<(String, std::path::PathBuf)> {
    let primary = install.project_dir.join(norm_rel);
    if primary.is_file() {
        return Some((norm_rel.to_string(), primary));
    }

    // Backwards-compatible fallback: older manifests may point to `Content/Paks/~mods/<file>`,
    // while v0.4.0 deploys and migrates PAK mods flat into `Content/Paks/<file>`.
    if strip_prefix_ignore_ascii_case(norm_rel, paks_mods_prefix).is_some()
        && !paks_dir_prefix.is_empty()
    {
        let path = Path::new(norm_rel);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if !is_vanilla_or_merged_pak_stem(stem) {
            if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                let fallback_rel = format!("{paks_dir_prefix}{file_name}");
                let fallback_path = install.project_dir.join(&fallback_rel);
                if fallback_path.is_file() {
                    return Some((fallback_rel, fallback_path));
                }
            }
        }
    }

    None
}

fn score_name_match(candidate_name: &str, tokens: &ModTokens) -> u32 {
    let stripped = strip_pak_affixes(candidate_name);
    let compact_candidate = compact_alnum(&stripped);
    if compact_candidate.is_empty() {
        return 0;
    }
    let singular_candidate = singularize_word(&compact_candidate);

    // 1. Exact compact match (highest confidence, tolerating trailing plural 's')
    for phrase in &tokens.compact_phrases {
        if compact_candidate == *phrase
            || singular_candidate == singularize_word(phrase)
        {
            return 100 + phrase.len() as u32;
        }
    }

    // 2. Substring match of full normalized mod name / id / UE4SS folder
    let mut best_sub = 0u32;
    for phrase in &tokens.compact_phrases {
        let singular_phrase = singularize_word(phrase);
        if compact_candidate.contains(phrase.as_str())
            || (singular_phrase.len() >= 4 && compact_candidate.contains(singular_phrase))
        {
            best_sub = best_sub.max(70 + phrase.len() as u32);
        }
    }
    if best_sub > 0 {
        return best_sub;
    }

    // 3. All significant words from mod name appear in the candidate stem
    // (e.g. "Hunger and Thirst" -> ["hunger", "thirst"] matches "HungerThirst_P",
    //  "Secure Containers" -> ["secure", "container"] matches "pakchunk958-SecureContainer_P")
    if tokens.significant_words.len() >= 2
        && tokens.significant_words.iter().all(|w| {
            let sw = singularize_word(w);
            compact_candidate.contains(w.as_str()) || compact_candidate.contains(sw)
        })
    {
        let total_len: usize = tokens.significant_words.iter().map(String::len).sum();
        return 50 + total_len as u32;
    }

    // 4. Single significant word exact match (e.g. "IRR ShowMeTheKeys" or "FreeLook Mod"
    //    -> significant_words = ["showmethekeys"] matching folder "ShowMeTheKeys").
    if tokens.significant_words.len() == 1 {
        let word = &tokens.significant_words[0];
        if word.len() >= 4
            && (compact_candidate == *word || singular_candidate == singularize_word(word))
        {
            return 85 + word.len() as u32;
        }
    }

    0
}

fn singularize_word(word: &str) -> &str {
    if word.len() >= 4 && word.ends_with('s') && !word.ends_with("ss") {
        &word[..word.len() - 1]
    } else {
        word
    }
}

fn strip_pak_affixes(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let mut s = lower.as_str();
    if let Some(stripped) = s.strip_suffix("_p") {
        s = stripped;
    }
    if let Some(stripped) = s.strip_prefix("z_") {
        s = stripped;
    }
    if let Some(stripped) = s.strip_prefix("zz_") {
        s = stripped;
    }
    if let Some(rest) = s.strip_prefix("pakchunk") {
        let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        s = after_digits.trim_start_matches(['-', '_']);
    }
    s.to_string()
}

fn compact_alnum(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn split_words(raw: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}
