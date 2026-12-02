use std::fs;

use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger, LedgerError};
use tempfile::TempDir;

#[test]
fn load_returns_empty_default_ledger_when_file_missing() {
    let temp = TempDir::new().unwrap();
    let ledger_path = temp.path().join("ledger.json");

    let ledger = DeploymentLedger::load(&ledger_path).unwrap();

    assert_eq!(ledger.schema_version, 1);
    assert!(!ledger.vanilla_mode);
    assert_eq!(ledger.merge_fingerprint, None);
    assert!(ledger.files.is_empty());
}

#[test]
fn save_atomic_round_trips_ledger_and_leaves_no_temp_files() {
    let temp = TempDir::new().unwrap();
    let app_data_dir = temp.path().join("RedRiverSync");
    let ledger_path = app_data_dir.join("ledger.json");

    let mut ledger = DeploymentLedger::default();
    ledger.vanilla_mode = true;
    ledger.merge_fingerprint = Some("abc123fingerprint".to_string());
    ledger.record_file(
        "Content/Paks/~mods/TacticalAI_P.pak",
        DeployedFile {
            mod_id: "tactical-ai".to_string(),
            sha256: "deadbeef".to_string(),
        },
    );

    ledger.save_atomic(&ledger_path).unwrap();

    let reloaded = DeploymentLedger::load(&ledger_path).unwrap();
    assert_eq!(reloaded, ledger);

    let dir_entries: Vec<_> = fs::read_dir(&app_data_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(dir_entries, vec!["ledger.json".to_string()]);
}

#[test]
fn save_atomic_overwrites_existing_ledger_cleanly() {
    let temp = TempDir::new().unwrap();
    let ledger_path = temp.path().join("ledger.json");

    let mut ledger = DeploymentLedger::default();
    ledger.record_file(
        "Content/Paks/~mods/Old_P.pak",
        DeployedFile {
            mod_id: "old-mod".to_string(),
            sha256: "1111".to_string(),
        },
    );
    ledger.save_atomic(&ledger_path).unwrap();

    ledger.files.clear();
    ledger.merge_fingerprint = Some("new-fp".to_string());
    ledger.record_file(
        "Content/Paks/~mods/New_P.pak",
        DeployedFile {
            mod_id: "new-mod".to_string(),
            sha256: "2222".to_string(),
        },
    );
    ledger.save_atomic(&ledger_path).unwrap();

    let reloaded = DeploymentLedger::load(&ledger_path).unwrap();
    assert_eq!(reloaded.merge_fingerprint.as_deref(), Some("new-fp"));
    assert!(!reloaded.contains_rel_path("Content/Paks/~mods/Old_P.pak"));
    assert!(reloaded.contains_rel_path("Content/Paks/~mods/New_P.pak"));
}

#[test]
fn load_returns_parse_error_on_corrupt_json() {
    let temp = TempDir::new().unwrap();
    let ledger_path = temp.path().join("ledger.json");
    fs::write(&ledger_path, "{ not valid json").unwrap();

    let err = DeploymentLedger::load(&ledger_path).unwrap_err();
    assert!(matches!(err, LedgerError::Parse(_)));
}
