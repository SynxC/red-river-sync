use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::manifest::SquadPackManifest;

/// Compatibility status of a single enabled UE4SS-dependent **Mod Entry**
/// against the pinned `manifest.ue4ss.version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Ue4ssCompatibilityStatus {
    Compatible,
    Incompatible {
        requirement: String,
        pinned_ue4ss: String,
    },
    Undeclared,
    UnknownVersion,
    InvalidRequirement,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModUe4ssCompatibility {
    pub mod_id: String,
    pub mod_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub compatibility: Ue4ssCompatibilityStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ue4ssCompatibilityReport {
    pub pinned_ue4ss_version: String,
    pub entries: Vec<ModUe4ssCompatibility>,
    pub has_incompatible: bool,
    pub has_warnings: bool,
}

impl Ue4ssCompatibilityReport {
    pub fn incompatible_entries(&self) -> impl Iterator<Item = &ModUe4ssCompatibility> {
        self.entries.iter().filter(|entry| {
            matches!(
                entry.compatibility,
                Ue4ssCompatibilityStatus::Incompatible { .. }
            )
        })
    }
}

/// Leniently parses `manifest.ue4ss.version` by trimming whitespace and stripping
/// a single leading `v` / `V`. Returns `None` for non-semver strings or
/// prerelease/experimental build tags so they report `UnknownVersion` rather
/// than falsely failing stable semver ranges like `>=3.0.0`.
pub fn parse_ue4ss_version_lenient(raw: &str) -> Option<Version> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let version = Version::parse(stripped).ok()?;
    if !version.pre.is_empty() {
        return None;
    }
    Some(version)
}

/// Pure evaluator checking each enabled **Mod Entry** that depends on UE4SS
/// (`ue4ss_mods` or `logic_mods`) against the pinned `manifest.ue4ss.version`.
///
/// Pak-only mods and disabled mods are ignored.
pub fn evaluate_ue4ss_compatibility(manifest: &SquadPackManifest) -> Ue4ssCompatibilityReport {
    let pinned_raw = manifest.ue4ss.version.clone();
    let parsed_version = parse_ue4ss_version_lenient(&pinned_raw);

    let mut entries = Vec::new();
    let mut has_incompatible = false;
    let mut has_warnings = false;

    for mod_entry in manifest
        .mods
        .iter()
        .filter(|m| m.enabled && m.depends_on_ue4ss())
    {
        let compatibility = match mod_entry.ue4ss_requirement.as_deref() {
            None => {
                has_warnings = true;
                Ue4ssCompatibilityStatus::Undeclared
            }
            Some(req_raw) => match VersionReq::parse(req_raw) {
                Err(_) => {
                    has_warnings = true;
                    Ue4ssCompatibilityStatus::InvalidRequirement
                }
                Ok(req) => match &parsed_version {
                    None => {
                        has_warnings = true;
                        Ue4ssCompatibilityStatus::UnknownVersion
                    }
                    Some(version) => {
                        if req.matches(version) {
                            Ue4ssCompatibilityStatus::Compatible
                        } else {
                            has_incompatible = true;
                            Ue4ssCompatibilityStatus::Incompatible {
                                requirement: req_raw.to_string(),
                                pinned_ue4ss: pinned_raw.clone(),
                            }
                        }
                    }
                },
            },
        };

        entries.push(ModUe4ssCompatibility {
            mod_id: mod_entry.id.clone(),
            mod_name: mod_entry.name.clone(),
            requirement: mod_entry.ue4ss_requirement.clone(),
            compatibility,
        });
    }

    Ue4ssCompatibilityReport {
        pinned_ue4ss_version: pinned_raw,
        entries,
        has_incompatible,
        has_warnings,
    }
}
