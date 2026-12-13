use serde::{Deserialize, Serialize};

use crate::diff::{SyncReport, Ue4ssStatus};
use crate::platform::{current_platform, GamePlatform, PlatformError, INCURSION_RED_RIVER_APP_ID};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchWarningKind {
    MissingMods,
    OutdatedMods,
    RequiredModsDisabled,
    ConfigDrift,
    MergeRequired,
    BuildMismatch,
    Ue4ssMissing,
    Ue4ssOutdated,
    Ue4ssIncompatible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchWarning {
    pub kind: LaunchWarningKind,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPreflightReport {
    pub can_launch_cleanly: bool,
    pub vanilla_mode: bool,
    pub launch_url: String,
    pub warnings: Vec<LaunchWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchGameResult {
    pub launch_url: String,
    pub simulated: bool,
    pub message: String,
}

pub fn steam_launch_url(app_id: u32) -> String {
    format!("steam://rungameid/{app_id}")
}

pub fn incursion_red_river_launch_url() -> String {
    steam_launch_url(INCURSION_RED_RIVER_APP_ID)
}

fn format_version_label(version: &str) -> String {
    let trimmed = version.trim();
    if trimmed.starts_with('v') || trimmed.starts_with('V') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

fn summarize_names(names: &[String], max_shown: usize) -> String {
    if names.len() <= max_shown {
        names.join(", ")
    } else {
        let shown = names[..max_shown].join(", ");
        format!("{shown}, and {} more", names.len() - max_shown)
    }
}

/// Pure pre-flight evaluator for launching *Incursion Red River*.
///
/// Clean when **Vanilla Mode** is active, when no **Squad Pack** is loaded,
/// or when `SyncReport.is_clean` is true. Otherwise emits soft warnings for
/// missing/outdated **Mod Entries**, drifted **Synced Configs**, stale
/// **Merge Fingerprint**, and Steam build mismatches.
pub fn evaluate_launch_preflight(
    sync_report: Option<&SyncReport>,
    vanilla_mode: bool,
) -> LaunchPreflightReport {
    let launch_url = incursion_red_river_launch_url();
    let effective_vanilla = vanilla_mode || sync_report.is_some_and(|report| report.vanilla_mode);

    if effective_vanilla {
        return LaunchPreflightReport {
            can_launch_cleanly: true,
            vanilla_mode: true,
            launch_url,
            warnings: Vec::new(),
        };
    }

    let Some(report) = sync_report else {
        return LaunchPreflightReport {
            can_launch_cleanly: true,
            vanilla_mode: false,
            launch_url,
            warnings: Vec::new(),
        };
    };

    let mut warnings = Vec::new();

    if !report.missing_mods.is_empty() {
        let count = report.missing_mods.len();
        let names: Vec<String> = report.missing_mods.iter().map(|m| m.name.clone()).collect();
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::MissingMods,
            title: format!(
                "{count} missing Mod {}",
                if count == 1 { "Entry" } else { "Entries" }
            ),
            detail: format!(
                "Not installed yet: {}.",
                summarize_names(&names, 3)
            ),
        });
    }

    if !report.outdated_mods.is_empty() {
        let count = report.outdated_mods.len();
        let names: Vec<String> = report.outdated_mods.iter().map(|m| m.name.clone()).collect();
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::OutdatedMods,
            title: format!(
                "{count} outdated Mod {}",
                if count == 1 { "Entry" } else { "Entries" }
            ),
            detail: format!(
                "Version or hash mismatch: {}.",
                summarize_names(&names, 3)
            ),
        });
    }

    if !report.locally_disabled_required_mods.is_empty() {
        let count = report.locally_disabled_required_mods.len();
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::RequiredModsDisabled,
            title: format!(
                "{count} required Mod {} disabled locally",
                if count == 1 { "Entry" } else { "Entries" }
            ),
            detail: format!(
                "Turned off locally (required for co-op): {}. Re-enable before joining squad co-op, or click Launch Anyway for solo play.",
                summarize_names(&report.locally_disabled_required_mods, 3)
            ),
        });
    }

    if !report.config_drifts.is_empty() {
        let count = report.config_drifts.len();
        let paths: Vec<String> = report
            .config_drifts
            .iter()
            .map(|c| c.target_rel_path.clone())
            .collect();
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::ConfigDrift,
            title: format!(
                "{count} drifted Synced Config{}",
                if count == 1 { "" } else { "s" }
            ),
            detail: format!(
                "Out of sync with Squad Pack: {}.",
                summarize_names(&paths, 2)
            ),
        });
    }

    if report.merge_required {
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::MergeRequired,
            title: "Stale Merge Fingerprint".to_string(),
            detail: "Active Merge Inputs changed since the last merge. Run IRR Mod Merger to refresh pakchunk999-irrmm_P.".to_string(),
        });
    }

    if let Some(ref mismatch) = report.build_mismatch {
        let local = mismatch
            .installed_build_id
            .as_deref()
            .unwrap_or("unknown");
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::BuildMismatch,
            title: "Steam Build Mismatch".to_string(),
            detail: format!(
                "Local Steam build is {local}, while this Squad Pack was tested against build {}.",
                mismatch.tested_build_id
            ),
        });
    }

    match &report.ue4ss_status {
        Ue4ssStatus::Missing {
            expected_version, ..
        } => {
            warnings.push(LaunchWarning {
                kind: LaunchWarningKind::Ue4ssMissing,
                title: "UE4SS not installed".to_string(),
                detail: format!(
                    "This Squad Pack requires UE4SS {}. Install UE4SS from Sync View before launching.",
                    format_version_label(expected_version)
                ),
            });
        }
        Ue4ssStatus::Outdated {
            installed_version,
            expected_version,
            ..
        } => {
            warnings.push(LaunchWarning {
                kind: LaunchWarningKind::Ue4ssOutdated,
                title: "UE4SS outdated".to_string(),
                detail: format!(
                    "Installed UE4SS is {}, while this Squad Pack pins {}. Update UE4SS from Sync View.",
                    format_version_label(installed_version),
                    format_version_label(expected_version)
                ),
            });
        }
        Ue4ssStatus::Synced { .. } => {}
    }

    if report.ue4ss_compatibility.has_incompatible {
        let incompatible_names: Vec<String> = report
            .ue4ss_compatibility
            .incompatible_entries()
            .map(|entry| entry.mod_name.clone())
            .collect();
        let count = incompatible_names.len();
        warnings.push(LaunchWarning {
            kind: LaunchWarningKind::Ue4ssIncompatible,
            title: format!(
                "{count} UE4SS-incompatible Mod {}",
                if count == 1 { "Entry" } else { "Entries" }
            ),
            detail: format!(
                "Incompatible with pinned UE4SS {}: {}.",
                report.ue4ss_compatibility.pinned_ue4ss_version,
                summarize_names(&incompatible_names, 3)
            ),
        });
    }

    LaunchPreflightReport {
        can_launch_cleanly: warnings.is_empty(),
        vanilla_mode: false,
        launch_url,
        warnings,
    }
}

pub fn launch_game_with_platform(
    platform: &dyn GamePlatform,
) -> Result<LaunchGameResult, PlatformError> {
    let launch_url = incursion_red_river_launch_url();
    let simulated = platform.launch_steam_url(&launch_url)?;
    let message = if simulated {
        format!("Simulated Steam launch in dev sandbox ({launch_url}).")
    } else {
        format!("Launched Incursion Red River via Steam ({launch_url}).")
    };

    Ok(LaunchGameResult {
        launch_url,
        simulated,
        message,
    })
}

pub fn launch_game() -> Result<LaunchGameResult, PlatformError> {
    let platform = current_platform();
    launch_game_with_platform(platform.as_ref())
}
