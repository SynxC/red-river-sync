use std::collections::HashSet;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::deploy::{ConfigPolicy, PakTarget};

pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SquadPackManifest {
    pub schema_version: u32,
    pub pack_name: String,
    pub pack_version: String,
    pub tested_steam_build_id: String,
    pub ue4ss: Ue4ssSpec,
    pub irr_mod_merger: IrrModMergerSpec,
    pub mods: Vec<ModEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ue4ssSpec {
    pub version: String,
    pub source: ModSource,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_override: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrrModMergerSpec {
    pub required: bool,
    pub nexus_mod_id: u64,
    pub nexus_file_id: u64,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModSource {
    Nexus {
        game_domain: String,
        mod_id: u64,
        file_id: u64,
    },
    Direct {
        url: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallTarget {
    PaksMods,
    LogicMods,
    Ue4ssMods,
}

impl InstallTarget {
    pub fn as_pak_target(self) -> Option<PakTarget> {
        match self {
            InstallTarget::PaksMods => Some(PakTarget::PaksMods),
            InstallTarget::LogicMods => Some(PakTarget::LogicMods),
            InstallTarget::Ue4ssMods => None,
        }
    }
}

impl From<PakTarget> for InstallTarget {
    fn from(target: PakTarget) -> Self {
        match target {
            PakTarget::PaksMods => InstallTarget::PaksMods,
            PakTarget::LogicMods => InstallTarget::LogicMods,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRule {
    pub from: String,
    pub to: InstallTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_in_mods_txt: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedConfig {
    pub repo_path: String,
    pub target_rel_path: String,
    #[serde(default)]
    pub policy: ConfigPolicy,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedFile {
    pub rel_path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    pub load_order: u32,
    pub requires_merge: bool,
    pub source: ModSource,
    pub sha256: String,
    #[serde(default)]
    pub install_rules: Vec<InstallRule>,
    #[serde(default)]
    pub configs: Vec<SyncedConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected_files: Vec<ExpectedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ue4ss_requirement: Option<String>,
}

impl ModEntry {
    /// Returns `true` when any install rule targets `ue4ss_mods` or `logic_mods`.
    pub fn depends_on_ue4ss(&self) -> bool {
        self.install_rules.iter().any(|rule| {
            matches!(rule.to, InstallTarget::Ue4ssMods | InstallTarget::LogicMods)
        })
    }
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("failed to parse manifest JSON: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("unsupported manifest schema_version {found} (expected {expected})")]
    UnsupportedSchemaVersion { found: u32, expected: u32 },
    #[error("duplicate mod ID in manifest: {0}")]
    DuplicateModId(String),
    #[error("unsafe path in {field}: {path}")]
    UnsafePath { field: String, path: String },
    #[error("invalid SHA-256 hash in {field}: {value}")]
    InvalidSha256 { field: String, value: String },
    #[error("invalid field {field}: {reason}")]
    InvalidField { field: String, reason: String },
}

impl SquadPackManifest {
    pub fn parse_and_validate(json: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(json)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchemaVersion {
                found: self.schema_version,
                expected: MANIFEST_SCHEMA_VERSION,
            });
        }

        validate_non_empty("pack_name", &self.pack_name)?;
        validate_non_empty("pack_version", &self.pack_version)?;
        validate_non_empty("tested_steam_build_id", &self.tested_steam_build_id)?;

        validate_single_segment("ue4ss.version", &self.ue4ss.version)?;
        if !matches!(self.ue4ss.source, ModSource::Direct { .. }) {
            return Err(ManifestError::InvalidField {
                field: "ue4ss.source".to_string(),
                reason: "must use source type \"direct\"".to_string(),
            });
        }
        validate_source("ue4ss.source", &self.ue4ss.source)?;
        validate_sha256("ue4ss.sha256", &self.ue4ss.sha256)?;
        if let Some(ref settings_override) = self.ue4ss.settings_override {
            validate_safe_rel_path("ue4ss.settings_override", settings_override, false)?;
        }

        if self.irr_mod_merger.required {
            validate_non_empty("irr_mod_merger.version", &self.irr_mod_merger.version)?;
            if self.irr_mod_merger.nexus_mod_id == 0 {
                return Err(ManifestError::InvalidField {
                    field: "irr_mod_merger.nexus_mod_id".to_string(),
                    reason: "must be greater than 0 when irr_mod_merger is required".to_string(),
                });
            }
            if self.irr_mod_merger.nexus_file_id == 0 {
                return Err(ManifestError::InvalidField {
                    field: "irr_mod_merger.nexus_file_id".to_string(),
                    reason: "must be greater than 0 when irr_mod_merger is required".to_string(),
                });
            }
        }

        let mut seen_ids = HashSet::with_capacity(self.mods.len());
        for (idx, mod_entry) in self.mods.iter().enumerate() {
            validate_single_segment(&format!("mods[{idx}].id"), &mod_entry.id)?;
            if !seen_ids.insert(mod_entry.id.as_str()) {
                return Err(ManifestError::DuplicateModId(mod_entry.id.clone()));
            }
            validate_non_empty(&format!("mods[{idx}].name"), &mod_entry.name)?;
            validate_single_segment(&format!("mods[{idx}].version"), &mod_entry.version)?;
            validate_source(&format!("mods[{idx}].source"), &mod_entry.source)?;
            validate_sha256(&format!("mods[{idx}].sha256"), &mod_entry.sha256)?;
            if let Some(ref req) = mod_entry.ue4ss_requirement {
                validate_ue4ss_requirement(&format!("mods[{idx}].ue4ss_requirement"), req)?;
            }

            for (rule_idx, rule) in mod_entry.install_rules.iter().enumerate() {
                validate_safe_rel_path(
                    &format!("mods[{idx}].install_rules[{rule_idx}].from"),
                    &rule.from,
                    true,
                )?;
            }

            for (cfg_idx, cfg) in mod_entry.configs.iter().enumerate() {
                validate_safe_rel_path(
                    &format!("mods[{idx}].configs[{cfg_idx}].repo_path"),
                    &cfg.repo_path,
                    false,
                )?;
                validate_safe_rel_path(
                    &format!("mods[{idx}].configs[{cfg_idx}].target_rel_path"),
                    &cfg.target_rel_path,
                    false,
                )?;
                validate_sha256(
                    &format!("mods[{idx}].configs[{cfg_idx}].sha256"),
                    &cfg.sha256,
                )?;
            }

            for (ef_idx, ef) in mod_entry.expected_files.iter().enumerate() {
                validate_safe_rel_path(
                    &format!("mods[{idx}].expected_files[{ef_idx}].rel_path"),
                    &ef.rel_path,
                    false,
                )?;
                validate_sha256(
                    &format!("mods[{idx}].expected_files[{ef_idx}].sha256"),
                    &ef.sha256,
                )?;
            }
        }

        Ok(())
    }
}

fn validate_non_empty(field: &str, value: &str) -> Result<(), ManifestError> {
    if value.trim().is_empty() {
        return Err(ManifestError::InvalidField {
            field: field.to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    Ok(())
}

fn validate_ue4ss_requirement(field: &str, value: &str) -> Result<(), ManifestError> {
    semver::VersionReq::parse(value).map_err(|err| ManifestError::InvalidField {
        field: field.to_string(),
        reason: format!("invalid semver range '{value}': {err}"),
    })?;
    Ok(())
}

fn validate_sha256(field: &str, value: &str) -> Result<(), ManifestError> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ManifestError::InvalidSha256 {
            field: field.to_string(),
            value: value.to_string(),
        });
    }
    Ok(())
}

fn validate_source(field: &str, source: &ModSource) -> Result<(), ManifestError> {
    match source {
        ModSource::Nexus {
            game_domain,
            mod_id,
            file_id,
        } => {
            validate_non_empty(&format!("{field}.game_domain"), game_domain)?;
            if *mod_id == 0 {
                return Err(ManifestError::InvalidField {
                    field: format!("{field}.mod_id"),
                    reason: "must be greater than 0".to_string(),
                });
            }
            if *file_id == 0 {
                return Err(ManifestError::InvalidField {
                    field: format!("{field}.file_id"),
                    reason: "must be greater than 0".to_string(),
                });
            }
            Ok(())
        }
        ModSource::Direct { url } => {
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(ManifestError::InvalidField {
                    field: format!("{field}.url"),
                    reason: "must start with https:// or http://".to_string(),
                });
            }
            Ok(())
        }
    }
}

fn validate_single_segment(field: &str, segment: &str) -> Result<(), ManifestError> {
    if segment.is_empty() || segment.contains('/') || segment.contains('\\') || has_windows_drive_prefix(segment) {
        return Err(ManifestError::UnsafePath {
            field: field.to_string(),
            path: segment.to_string(),
        });
    }
    let mut components = Path::new(segment).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(ManifestError::UnsafePath {
            field: field.to_string(),
            path: segment.to_string(),
        }),
    }
}

pub(crate) fn validate_safe_rel_path(
    field: &str,
    raw: &str,
    allow_root_dot: bool,
) -> Result<(), ManifestError> {
    if raw.is_empty() {
        return if allow_root_dot {
            Ok(())
        } else {
            Err(ManifestError::UnsafePath {
                field: field.to_string(),
                path: raw.to_string(),
            })
        };
    }

    if raw.starts_with('/') || raw.starts_with('\\') || has_windows_drive_prefix(raw) {
        return Err(ManifestError::UnsafePath {
            field: field.to_string(),
            path: raw.to_string(),
        });
    }

    let normalized = raw.replace('\\', "/");
    let mut has_normal = false;
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                if part.to_string_lossy().contains(':') {
                    return Err(ManifestError::UnsafePath {
                        field: field.to_string(),
                        path: raw.to_string(),
                    });
                }
                has_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ManifestError::UnsafePath {
                    field: field.to_string(),
                    path: raw.to_string(),
                });
            }
        }
    }

    if !has_normal && !allow_root_dot {
        return Err(ManifestError::UnsafePath {
            field: field.to_string(),
            path: raw.to_string(),
        });
    }

    Ok(())
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}
