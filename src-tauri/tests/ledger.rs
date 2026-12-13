use std::fs;

use red_river_sync_lib::ledger::{
    with_locked_ledger_if_changed, DeployedFile, DeployedMod, DeploymentLedger, LedgerError,
};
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
        DeployedFile::new("tactical-ai", "deadbeef"),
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
        DeployedFile::new("old-mod", "1111"),
    );
    ledger.save_atomic(&ledger_path).unwrap();

    ledger.files.clear();
    ledger.merge_fingerprint = Some("new-fp".to_string());
    ledger.record_file(
        "Content/Paks/~mods/New_P.pak",
        DeployedFile::new("new-mod", "2222"),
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

#[test]
fn record_mod_round_trips_and_loads_legacy_ledger_without_mods_field() {
    let temp = TempDir::new().unwrap();
    let ledger_path = temp.path().join("ledger.json");

    let mut ledger = DeploymentLedger::default();
    ledger.record_mod("tactical-ai", "1.4.0", "a".repeat(64));
    ledger.save_atomic(&ledger_path).unwrap();

    let reloaded = DeploymentLedger::load(&ledger_path).unwrap();
    assert_eq!(
        reloaded.mods.get("tactical-ai"),
        Some(&DeployedMod {
            version: "1.4.0".to_string(),
            sha256: "a".repeat(64),
        })
    );

    let legacy_path = temp.path().join("legacy-ledger.json");
    fs::write(
        &legacy_path,
        r#"{
            "schema_version": 1,
            "vanilla_mode": false,
            "merge_fingerprint": null,
            "files": {}
        }"#,
    )
    .unwrap();
    let legacy = DeploymentLedger::load(&legacy_path).unwrap();
    assert!(legacy.mods.is_empty());
}

#[test]
fn with_locked_ledger_if_changed_skips_write_when_unchanged_and_persists_when_changed() {
    let temp = TempDir::new().unwrap();
    let ledger_path = temp.path().join("ledger.json");

    let count: usize = with_locked_ledger_if_changed(&ledger_path, |ledger| {
        Ok::<_, LedgerError>((ledger.files.len(), false))
    })
    .unwrap();
    assert_eq!(count, 0);
    assert!(
        !ledger_path.exists(),
        "unchanged callback must not create ledger.json"
    );

    let saved: usize = with_locked_ledger_if_changed(&ledger_path, |ledger| {
        ledger.record_file(
            "Content/Paks/Mod_P.pak",
            DeployedFile::new("mod-a", "abcd"),
        );
        Ok::<_, LedgerError>((ledger.files.len(), true))
    })
    .unwrap();
    assert_eq!(saved, 1);
    assert!(ledger_path.is_file());

    let reloaded = DeploymentLedger::load(&ledger_path).unwrap();
    assert!(reloaded.contains_rel_path("Content/Paks/Mod_P.pak"));
}

#[test]
fn locally_disabled_mods_and_disabled_mod_files_round_trip_and_default_empty() {
    let temp = TempDir::new().unwrap();
    let legacy_path = temp.path().join("legacy.json");
    fs::write(
        &legacy_path,
        r#"{
            "schema_version": 1,
            "vanilla_mode": false,
            "merge_fingerprint": null,
            "mods": {},
            "files": {}
        }"#,
    )
    .unwrap();
    let legacy = DeploymentLedger::load(&legacy_path).unwrap();
    assert!(legacy.locally_disabled_mods.is_empty());
    assert!(legacy.disabled_mod_files.is_empty());

    let ledger_path = temp.path().join("ledger.json");
    let mut ledger = DeploymentLedger::default();
    ledger.locally_disabled_mods.insert("reshade-lite".to_string());
    let mut snapshot = std::collections::BTreeMap::new();
    snapshot.insert(
        "Content/Paks/Reshade_P.pak".to_string(),
        DeployedFile {
            mod_id: "reshade-lite".to_string(),
            sha256: "a".repeat(64),
            source_path: Some("staged/reshade-lite/1.0.0/Reshade_P.pak".to_string()),
            shared: false,
        },
    );
    ledger
        .disabled_mod_files
        .insert("reshade-lite".to_string(), snapshot);
    ledger.save_atomic(&ledger_path).unwrap();

    let reloaded = DeploymentLedger::load(&ledger_path).unwrap();
    assert!(reloaded.locally_disabled_mods.contains("reshade-lite"));
    assert!(reloaded
        .disabled_mod_files
        .get("reshade-lite")
        .unwrap()
        .contains_key("Content/Paks/Reshade_P.pak"));
}
