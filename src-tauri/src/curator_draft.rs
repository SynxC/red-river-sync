use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::manifest::{ManifestError, SquadPackManifest};

static DRAFT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratorDraft {
    pub base_pack_version: String,
    pub base_manifest: SquadPackManifest,
    pub manifest: SquadPackManifest,
    #[serde(default)]
    pub updated_mod_ids: Vec<String>,
    #[serde(default)]
    pub added_mod_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_pack_version: Option<String>,
}

impl CuratorDraft {
    pub fn from_remote(remote: &SquadPackManifest) -> Self {
        Self {
            base_pack_version: remote.pack_version.clone(),
            base_manifest: remote.clone(),
            manifest: remote.clone(),
            updated_mod_ids: Vec::new(),
            added_mod_ids: Vec::new(),
            exported_pack_version: None,
        }
    }

    pub fn load(path: &Path) -> Result<Option<Self>, CuratorDraftError> {
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(CuratorDraftError::Io(err)),
        };

        let draft: Self = serde_json::from_str(&raw)?;
        draft.manifest.validate()?;
        Ok(Some(draft))
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), CuratorDraftError> {
        self.manifest.validate()?;

        let mut serialized = serde_json::to_string_pretty(self)?;
        serialized.push('\n');

        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("curator-draft.json");
        let counter = DRAFT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".{file_name}.tmp-{}-{counter}",
            std::process::id()
        ));

        let write_result = (|| -> io::Result<()> {
            let mut file = File::create(&temp_path)?;
            file.write_all(serialized.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(CuratorDraftError::Io(err));
        }

        if let Err(err) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(CuratorDraftError::Io(err));
        }

        Ok(())
    }

    pub fn discard(path: &Path) -> Result<(), CuratorDraftError> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(CuratorDraftError::Io(err)),
        }
    }
}

#[derive(Debug, Error)]
pub enum CuratorDraftError {
    #[error("draft manifest failed validation: {0}")]
    ManifestValidation(#[from] ManifestError),
    #[error("failed to parse or serialize Curator Draft JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}
