use red_river_sync_lib::commands::{build_sync_snapshot, validate_external_url};
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::{create_mock_game_dir, DEFAULT_MOCK_BUILD_ID};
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
