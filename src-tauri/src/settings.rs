use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::nxm_registry::NxmRegistrationState;

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

static SETTINGS_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_schema_version() -> u32 {
    SETTINGS_SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_path_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexus_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squad_pack_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_pat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub irr_mod_merger_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads_dir_override: Option<String>,
    #[serde(default)]
    pub curator_mode: bool,
    #[serde(default)]
    pub nxm_registration: NxmRegistrationState,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            game_path_override: None,
            nexus_api_key: None,
            squad_pack_url: None,
            github_pat: None,
            irr_mod_merger_path: None,
            downloads_dir_override: None,
            curator_mode: false,
            nxm_registration: NxmRegistrationState::default(),
        }
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("failed to parse settings file: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

impl AppSettings {
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(serde_json::from_str(&contents)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(SettingsError::Io(err)),
        }
    }

    pub fn normalized(mut self) -> Self {
        self.game_path_override = clean_optional_string(self.game_path_override);
        self.nexus_api_key = clean_optional_string(self.nexus_api_key);
        self.squad_pack_url = clean_optional_string(self.squad_pack_url);
        self.github_pat = clean_optional_string(self.github_pat);
        self.irr_mod_merger_path = clean_optional_string(self.irr_mod_merger_path);
        self.downloads_dir_override = clean_optional_string(self.downloads_dir_override);
        if self.schema_version == 0 {
            self.schema_version = SETTINGS_SCHEMA_VERSION;
        }
        self
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), SettingsError> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let serialized = serde_json::to_vec_pretty(self)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let counter = SETTINGS_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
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
            return Err(SettingsError::Io(err));
        }

        if let Err(err) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(SettingsError::Io(err));
        }

        Ok(())
    }
}

fn clean_optional_string(val: Option<String>) -> Option<String> {
    val.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
