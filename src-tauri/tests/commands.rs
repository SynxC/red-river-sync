use std::fs;

use red_river_sync_lib::commands::{
    build_sync_snapshot, load_and_prepare_ledger, resolve_known_directory_path,
    validate_external_url, KnownDirectoryTarget,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::{create_mock_game_dir, DEFAULT_MOCK_BUILD_ID};
use red_river_sync_lib::staging::sha256_file;
use tempfile::TempDir;

#[test]
fn validate_external_url_allows_http_and_https_only() {
    assert!(validate_external_url("https://www.nexusmods.com/incursionredriver/mods/142").is_ok());
    assert!(validate_external_url("http://localhost:8080/test").is_ok());
    assert!(validate_external_url("file:///etc/passwd").is_err());
    assert!(validate_external_url("javascript:alert(1)").is_err());
    assert!(validate_external_url("not a url").is_err());
}

#[test]
fn build_sync_snapshot_computes_merge_fingerprint_and_diff_report() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let ledger = DeploymentLedger::default();

    let manifest = SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Test Squad Pack".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: DEFAULT_MOCK_BUILD_ID.to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: "a".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 900,
            version: "1.2.0".to_string(),
        },
        mods: vec![ModEntry {
            id: "armor-plates".to_string(),
            name: "Armor Plates".to_string(),
            author: "s10th24b".to_string(),
            version: "1.4.2".to_string(),
            enabled: true,
            optional: false,
            load_order: 10,
            requires_merge: true,
            source: ModSource::Nexus {
                game_domain: "incursionredriver".to_string(),
                mod_id: 142,
                file_id: 500,
            },
            sha256: "b".repeat(64),
            install_rules: vec![InstallRule {
                from: "ArmorPlates_P.pak".to_string(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            configs: vec![],
            expected_files: vec![],
            ue4ss_requirement: None,
        }],
    };

    let snapshot = build_sync_snapshot(manifest, &ledger, &install).unwrap();
    assert!(snapshot.expected_merge_fingerprint.is_some());
    assert_eq!(snapshot.report.missing_mods.len(), 1);
    assert!(snapshot.report.merge_required);
    assert!(snapshot.report.build_mismatch.is_none());
    assert!(!snapshot.report.is_clean);
}

#[test]
fn resolve_known_directory_path_maps_paks_mods_directly_to_paks_dir() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Even when legacy ~mods/ exists on disk, KnownDirectoryTarget::PaksMods must open install.paks_dir
    assert!(install.mods_dir.is_dir());
    let resolved =
        resolve_known_directory_path(KnownDirectoryTarget::PaksMods, &install, &layout).unwrap();
    assert_eq!(resolved, install.paks_dir);

    let paks_resolved =
        resolve_known_directory_path(KnownDirectoryTarget::Paks, &install, &layout).unwrap();
    assert_eq!(paks_resolved, install.paks_dir);
}

#[test]
fn load_and_prepare_ledger_migrates_legacy_mods_and_persists_only_when_changed() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Empty / clean install: load_and_prepare_ledger must NOT create ledger.json
    let empty_ledger = load_and_prepare_ledger(&install, &layout, None).unwrap();
    assert!(empty_ledger.files.is_empty());
    assert!(!layout.ledger_path().exists());

    // Legacy ledger with a tracked pak under ~mods/ and an existing merge_fingerprint
    let legacy_pak = install.mods_dir.join("ArmorPlates_P.pak");
    fs::write(&legacy_pak, b"armor-bytes").unwrap();
    let mut legacy = DeploymentLedger {
        merge_fingerprint: Some("old-fp".into()),
        ..DeploymentLedger::default()
    };
    legacy.record_mod("armor-plates", "1.4.2", "b".repeat(64));
    legacy.record_file(
        "Content/Paks/~mods/ArmorPlates_P.pak",
        DeployedFile::new("armor-plates", sha256_file(&legacy_pak).unwrap()),
    );
    legacy.save_atomic(&layout.ledger_path()).unwrap();

    // Preparing the ledger migrates the file, clears merge_fingerprint, and persists ledger.json
    let prepared = load_and_prepare_ledger(&install, &layout, None).unwrap();
    assert!(prepared.contains_rel_path("Content/Paks/ArmorPlates_P.pak"));
    assert!(!prepared.contains_rel_path("Content/Paks/~mods/ArmorPlates_P.pak"));
    assert_eq!(prepared.merge_fingerprint, None);
    assert!(install.paks_dir.join("ArmorPlates_P.pak").is_file());
    assert!(!install.mods_dir.exists());

    let persisted = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(persisted, prepared);
}

#[test]
fn load_and_prepare_ledger_reconciles_deleted_files_and_skips_write_when_clean() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let manifest = SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Reconcile Cmd Pack".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: DEFAULT_MOCK_BUILD_ID.to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: "a".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 900,
            version: "1.2.0".to_string(),
        },
        mods: vec![ModEntry {
            id: "armor-plates".to_string(),
            name: "Armor Plates".to_string(),
            author: "tester".to_string(),
            version: "1.4.2".to_string(),
            enabled: true,
            optional: false,
            load_order: 10,
            requires_merge: true,
            source: ModSource::Nexus {
                game_domain: "incursionredriver".to_string(),
                mod_id: 142,
                file_id: 500,
            },
            sha256: "b".repeat(64),
            install_rules: vec![InstallRule {
                from: "ArmorPlates_P.pak".to_string(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            configs: vec![],
            expected_files: vec![],
            ue4ss_requirement: None,
        }],
    };

    let pak_path = install.paks_dir.join("ArmorPlates_P.pak");
    let merged_path = install.paks_dir.join("pakchunk999-irrmm_P.pak");
    fs::write(&pak_path, b"armor").unwrap();
    fs::write(&merged_path, b"merged").unwrap();

    let mut ledger = DeploymentLedger {
        merge_fingerprint: Some("fp-123".to_string()),
        ..DeploymentLedger::default()
    };
    ledger.record_mod("armor-plates", "1.4.2", "b".repeat(64));
    ledger.record_file(
        "Content/Paks/ArmorPlates_P.pak",
        DeployedFile::new("armor-plates", "hash-armor"),
    );

    // Write compact (non-pretty) JSON so we can detect whether save_atomic rewrote the file.
    fs::create_dir_all(layout.root()).unwrap();
    let compact_json = serde_json::to_string(&ledger).unwrap();
    fs::write(layout.ledger_path(), &compact_json).unwrap();

    // Clean disk state: ledger.json must NOT be rewritten
    let loaded_clean = load_and_prepare_ledger(&install, &layout, Some(&manifest)).unwrap();
    assert_eq!(loaded_clean, ledger);
    assert_eq!(
        fs::read_to_string(layout.ledger_path()).unwrap(),
        compact_json,
        "clean disk state must not rewrite ledger.json"
    );

    // Delete the merge-input mod file on disk: must reconcile and persist updated ledger.json
    fs::remove_file(&pak_path).unwrap();
    let reconciled = load_and_prepare_ledger(&install, &layout, Some(&manifest)).unwrap();
    assert!(!reconciled.mods.contains_key("armor-plates"));
    assert!(!reconciled.contains_rel_path("Content/Paks/ArmorPlates_P.pak"));
    assert_eq!(reconciled.merge_fingerprint, None);

    let persisted = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(persisted, reconciled);

    // Vanilla Mode active: load_and_prepare_ledger must NOT reconcile missing files or rewrite ledger.json
    let mut vanilla_ledger = DeploymentLedger {
        vanilla_mode: true,
        merge_fingerprint: Some("fp-vanilla".to_string()),
        ..DeploymentLedger::default()
    };
    vanilla_ledger.record_mod("armor-plates", "1.4.2", "b".repeat(64));
    vanilla_ledger.record_file(
        "Content/Paks/ArmorPlates_P.pak",
        DeployedFile::new("armor-plates", "hash-armor"),
    );
    let compact_vanilla = serde_json::to_string(&vanilla_ledger).unwrap();
    fs::write(layout.ledger_path(), &compact_vanilla).unwrap();

    let prepared_vanilla = load_and_prepare_ledger(&install, &layout, Some(&manifest)).unwrap();
    assert_eq!(prepared_vanilla, vanilla_ledger);
    assert_eq!(
        fs::read_to_string(layout.ledger_path()).unwrap(),
        compact_vanilla,
        "Vanilla Mode must not reconcile or rewrite ledger.json"
    );
}
