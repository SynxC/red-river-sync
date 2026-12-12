use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDataLayout {
    root: PathBuf,
}

impl AppDataLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn archives_dir(&self) -> PathBuf {
        self.root.join("archives")
    }

    pub fn staged_root(&self) -> PathBuf {
        self.root.join("staged")
    }

    pub fn staged_dir(&self, mod_id: &str, version: &str) -> PathBuf {
        self.staged_root().join(mod_id).join(version)
    }

    pub fn pre_existing_backup_dir(&self) -> PathBuf {
        self.root.join("backups").join("pre-existing")
    }

    pub fn config_backups_dir(&self) -> PathBuf {
        self.root.join("backups").join("configs")
    }

    pub fn vanilla_snapshot_dir(&self) -> PathBuf {
        self.root.join("backups").join("vanilla")
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.root.join("ledger.json")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn curator_draft_path(&self) -> PathBuf {
        self.root.join("curator-draft.json")
    }
}
