use std::collections::BTreeMap;
use std::fs;

use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::diff::{
    compute_sync_report, diff_against_game_install, BuildMismatch, ConfigDriftReason,
    LocalSyncState, Ue4ssStatus,
};
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::TempDir;

const HASH_UE4SS: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const HASH_UE4SS_OLD: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const HASH_MOD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_MOD_A_OLD: &str = "9999999999999999999999999999999999999999999999999999999999999999";
const HASH_MOD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HASH_CFG_ALWAYS: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const HASH_CFG_SEED: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const HASH_CFG_LOCAL_EDIT: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

const CFG_ALWAYS_PATH: &str = "Binaries/Win64/ue4ss/Mods/TacticalAI/config.ini";
const CFG_SEED_PATH: &str = "Binaries/Win64/ue4ss/Mods/SquadHud/settings.json";

fn sample_manifest() -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "2026.12.01".to_string(),
        tested_steam_build_id: "16543210".to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: HASH_UE4SS.to_string(),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 999,
            version: "1.2.0".to_string(),
        },
        mods: vec![
            ModEntry {
                id: "tactical-ai".to_string(),
                name: "Tactical AI".to_string(),
                author: "AuthorA".to_string(),
                version: "1.4.2".to_string(),
                enabled: true,
                optional: false,
                load_order: 10,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".to_string(),
                    mod_id: 42,
                    file_id: 1001,
                },
                sha256: HASH_MOD_A.to_string(),
                install_rules: vec![InstallRule {
                    from: "Paks".to_string(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![SyncedConfig {
                    repo_path: "configs/tactical.ini".to_string(),
                    target_rel_path: CFG_ALWAYS_PATH.to_string(),
                    policy: ConfigPolicy::AlwaysSync,
                    sha256: HASH_CFG_ALWAYS.to_string(),
                }],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "squad-hud".to_string(),
                name: "Squad HUD".to_string(),
                author: "AuthorB".to_string(),
                version: "0.9.0".to_string(),
                enabled: true,
                optional: false,
                load_order: 20,
                requires_merge: false,
                source: ModSource::Direct {
                    url: "https://example.com/squad-hud.zip".to_string(),
                },
                sha256: HASH_MOD_B.to_string(),
                install_rules: vec![InstallRule {
                    from: ".".to_string(),
                    to: InstallTarget::Ue4ssMods,
                    enable_in_mods_txt: Some(true),
                }],
                configs: vec![SyncedConfig {
                    repo_path: "configs/hud.json".to_string(),
                    target_rel_path: CFG_SEED_PATH.to_string(),
                    policy: ConfigPolicy::SeedOnce,
                    sha256: HASH_CFG_SEED.to_string(),
                }],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "disabled-optional".to_string(),
                name: "Disabled Mod".to_string(),
                author: "AuthorC".to_string(),
                version: "0.1.0".to_string(),
                enabled: false,
                optional: false,
                load_order: 30,
                requires_merge: false,
                source: ModSource::Direct {
                    url: "https://example.com/disabled.zip".to_string(),
                },
                sha256: HASH_MOD_B.to_string(),
                install_rules: vec![],
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
        ],
    }
}

fn clean_ledger() -> DeploymentLedger {
    let mut ledger = DeploymentLedger::default();
    ledger.merge_fingerprint = Some("fp-v1".to_string());
    ledger.record_mod("ue4ss", "3.0.1", HASH_UE4SS);
    ledger.record_mod("tactical-ai", "1.4.2", HASH_MOD_A);
    ledger.record_mod("squad-hud", "0.9.0", HASH_MOD_B);
    ledger
}

fn clean_local_state() -> LocalSyncState {
    let mut config_hashes = BTreeMap::new();
    config_hashes.insert(
        CFG_ALWAYS_PATH.to_string(),
        Some(HASH_CFG_ALWAYS.to_string()),
    );
    // seed_once file has local user edits — must still be considered clean!
    config_hashes.insert(
        CFG_SEED_PATH.to_string(),
        Some(HASH_CFG_LOCAL_EDIT.to_string()),
    );
    LocalSyncState {
        steam_build_id: Some("16543210".to_string()),
        config_hashes,
    }
}

#[test]
fn table_driven_diff_states() {
    struct Case {
        name: &'static str,
        setup: fn(&mut SquadPackManifest, &mut DeploymentLedger, &mut LocalSyncState),
        expected_fp: Option<&'static str>,
        assert_report: fn(&red_river_sync_lib::diff::SyncReport),
    }

    let cases = [
        Case {
            name: "clean state (including locally edited seed_once config and disabled mod)",
            setup: |_, _, _| {},
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(r.is_clean);
                assert!(!r.vanilla_mode);
                assert!(r.missing_mods.is_empty());
                assert!(r.outdated_mods.is_empty());
                assert_eq!(r.synced_mod_ids, vec!["tactical-ai", "squad-hud"]);
                assert!(r.config_drifts.is_empty());
                assert!(!r.merge_required);
                assert_eq!(r.build_mismatch, None);
                assert_eq!(
                    r.ue4ss_status,
                    Ue4ssStatus::Synced {
                        version: "3.0.1".to_string(),
                        sha256: HASH_UE4SS.to_string(),
                    }
                );
            },
        },
        Case {
            name: "missing mod",
            setup: |_, ledger, _| {
                ledger.mods.remove("squad-hud");
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(r.missing_mods.len(), 1);
                assert_eq!(r.missing_mods[0].mod_id, "squad-hud");
                assert_eq!(r.missing_mods[0].expected_version, "0.9.0");
                assert!(r.outdated_mods.is_empty());
            },
        },
        Case {
            name: "outdated mod by version",
            setup: |_, ledger, _| {
                ledger.record_mod("tactical-ai", "1.3.0", HASH_MOD_A_OLD);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.missing_mods.is_empty());
                assert_eq!(r.outdated_mods.len(), 1);
                assert_eq!(r.outdated_mods[0].mod_id, "tactical-ai");
                assert_eq!(r.outdated_mods[0].installed_version.as_deref(), Some("1.3.0"));
                assert_eq!(r.outdated_mods[0].expected_version, "1.4.2");
            },
        },
        Case {
            name: "outdated mod by sha256 mismatch on same version",
            setup: |_, ledger, _| {
                ledger.record_mod("tactical-ai", "1.4.2", HASH_MOD_A_OLD);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(r.outdated_mods.len(), 1);
                assert_eq!(r.outdated_mods[0].mod_id, "tactical-ai");
            },
        },
        Case {
            name: "outdated mod when only legacy ledger.files exist",
            setup: |_, ledger, _| {
                ledger.mods.remove("tactical-ai");
                ledger.record_file(
                    "Content/Paks/~mods/TacticalAI_P.pak",
                    DeployedFile::new("tactical-ai", "deadbeef"),
                );
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.missing_mods.is_empty());
                assert_eq!(r.outdated_mods.len(), 1);
                assert_eq!(r.outdated_mods[0].mod_id, "tactical-ai");
                assert_eq!(r.outdated_mods[0].installed_version, None);
            },
        },
        Case {
            name: "config drift on always_sync hash mismatch",
            setup: |_, _, local| {
                local.config_hashes.insert(
                    CFG_ALWAYS_PATH.to_string(),
                    Some(HASH_CFG_LOCAL_EDIT.to_string()),
                );
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(r.config_drifts.len(), 1);
                assert_eq!(r.config_drifts[0].target_rel_path, CFG_ALWAYS_PATH);
                assert_eq!(r.config_drifts[0].policy, ConfigPolicy::AlwaysSync);
                assert_eq!(r.config_drifts[0].reason, ConfigDriftReason::HashMismatch);
                assert_eq!(
                    r.config_drifts[0].actual_sha256.as_deref(),
                    Some(HASH_CFG_LOCAL_EDIT)
                );
            },
        },
        Case {
            name: "config drift on seed_once missing file",
            setup: |_, _, local| {
                local.config_hashes.insert(CFG_SEED_PATH.to_string(), None);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(r.config_drifts.len(), 1);
                assert_eq!(r.config_drifts[0].target_rel_path, CFG_SEED_PATH);
                assert_eq!(r.config_drifts[0].policy, ConfigPolicy::SeedOnce);
                assert_eq!(r.config_drifts[0].reason, ConfigDriftReason::Missing);
                assert_eq!(r.config_drifts[0].actual_sha256, None);
            },
        },
        Case {
            name: "stale Merge Fingerprint triggers merge_required",
            setup: |_, ledger, _| {
                ledger.merge_fingerprint = Some("fp-old".to_string());
            },
            expected_fp: Some("fp-v2"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.merge_required);
            },
        },
        Case {
            name: "unknown expected Merge Fingerprint still requires merge when merger is enabled",
            setup: |_, ledger, _| {
                ledger.merge_fingerprint = Some("fp-unverified".to_string());
            },
            expected_fp: None,
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.merge_required);
            },
        },
        Case {
            name: "merge not required when merger disabled and no enabled mod requires merge",
            setup: |manifest, ledger, _| {
                manifest.irr_mod_merger.required = false;
                for m in &mut manifest.mods {
                    m.requires_merge = false;
                }
                ledger.merge_fingerprint = None;
            },
            expected_fp: None,
            assert_report: |r| {
                assert!(r.is_clean);
                assert!(!r.merge_required);
            },
        },
        Case {
            name: "Steam build mismatch",
            setup: |_, _, local| {
                local.steam_build_id = Some("16999999".to_string());
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(
                    r.build_mismatch,
                    Some(BuildMismatch {
                        installed_build_id: Some("16999999".to_string()),
                        tested_build_id: "16543210".to_string(),
                    })
                );
            },
        },
        Case {
            name: "Vanilla Mode active marks report not clean",
            setup: |_, ledger, _| {
                ledger.vanilla_mode = true;
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.vanilla_mode);
            },
        },
        Case {
            name: "UE4SS missing from ledger.mods marks report not clean",
            setup: |_, ledger, _| {
                ledger.mods.remove("ue4ss");
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(
                    r.ue4ss_status,
                    Ue4ssStatus::Missing {
                        expected_version: "3.0.1".to_string(),
                        expected_sha256: HASH_UE4SS.to_string(),
                    }
                );
            },
        },
        Case {
            name: "UE4SS outdated by version marks report not clean",
            setup: |_, ledger, _| {
                ledger.record_mod("ue4ss", "2.5.2", HASH_UE4SS_OLD);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(
                    r.ue4ss_status,
                    Ue4ssStatus::Outdated {
                        installed_version: "2.5.2".to_string(),
                        expected_version: "3.0.1".to_string(),
                        installed_sha256: HASH_UE4SS_OLD.to_string(),
                        expected_sha256: HASH_UE4SS.to_string(),
                    }
                );
            },
        },
        Case {
            name: "UE4SS outdated by sha256 mismatch on same version marks report not clean",
            setup: |_, ledger, _| {
                ledger.record_mod("ue4ss", "3.0.1", HASH_UE4SS_OLD);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(
                    r.ue4ss_status,
                    Ue4ssStatus::Outdated {
                        installed_version: "3.0.1".to_string(),
                        expected_version: "3.0.1".to_string(),
                        installed_sha256: HASH_UE4SS_OLD.to_string(),
                        expected_sha256: HASH_UE4SS.to_string(),
                    }
                );
            },
        },
        Case {
            name: "optional mod disabled locally stays clean and skips missing/outdated/config drift",
            setup: |manifest, ledger, local| {
                manifest.mods[0].optional = true;
                manifest.mods[0].requires_merge = false;
                ledger.mods.remove("tactical-ai");
                ledger.locally_disabled_mods.insert("tactical-ai".to_string());
                // Even if its always_sync config is absent on disk, no config drift should fire.
                local.config_hashes.remove(CFG_ALWAYS_PATH);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(r.is_clean, "optional locally disabled mod must keep is_clean=true");
                assert!(r.missing_mods.is_empty());
                assert!(r.outdated_mods.is_empty());
                assert!(r.config_drifts.is_empty());
                assert!(r.locally_disabled_required_mods.is_empty());
                assert_eq!(r.locally_disabled_optional_mods, vec!["tactical-ai"]);
            },
        },
        Case {
            name: "required mod disabled locally marks not clean without double-counting missing",
            setup: |manifest, ledger, local| {
                manifest.mods[0].optional = false;
                manifest.mods[0].requires_merge = false;
                ledger.mods.remove("tactical-ai");
                ledger.locally_disabled_mods.insert("tactical-ai".to_string());
                local.config_hashes.remove(CFG_ALWAYS_PATH);
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert!(r.missing_mods.is_empty());
                assert!(r.outdated_mods.is_empty());
                assert!(r.config_drifts.is_empty());
                assert_eq!(r.locally_disabled_required_mods, vec!["tactical-ai"]);
                assert!(r.locally_disabled_optional_mods.is_empty());
            },
        },
        Case {
            name: "curator-disabled mod with leftover ledger-owned files populates disabled_mods_to_clean",
            setup: |_, ledger, _| {
                ledger.record_file(
                    "Content/Paks/DisabledOpt_P.pak",
                    DeployedFile::new("disabled-optional", HASH_MOD_B),
                );
            },
            expected_fp: Some("fp-v1"),
            assert_report: |r| {
                assert!(!r.is_clean);
                assert_eq!(r.disabled_mods_to_clean, vec!["disabled-optional"]);
            },
        },
        Case {
            name: "only optional merge input locally disabled with merger not required needs no merge",
            setup: |manifest, ledger, _| {
                manifest.irr_mod_merger.required = false;
                manifest.mods[0].optional = true;
                manifest.mods[0].requires_merge = true;
                manifest.mods[1].requires_merge = false;
                ledger.merge_fingerprint = None;
                ledger.locally_disabled_mods.insert("tactical-ai".to_string());
            },
            expected_fp: None,
            assert_report: |r| {
                assert!(!r.merge_required);
                assert!(r.is_clean);
            },
        },
    ];

    for case in cases {
        let mut manifest = sample_manifest();
        let mut ledger = clean_ledger();
        let mut local = clean_local_state();
        (case.setup)(&mut manifest, &mut ledger, &mut local);

        let report = compute_sync_report(&manifest, &ledger, &local, case.expected_fp);
        assert!(
            !case.name.is_empty(),
            "test case name must be non-empty"
        );
        (case.assert_report)(&report);
    }
}

#[test]
fn diff_against_game_install_hashes_on_disk_configs_and_checks_steam_build_id() {
    let temp = TempDir::new().unwrap();
    let mut install = create_mock_game_dir(temp.path()).unwrap();
    install.steam_build_id = Some("16543210".to_string());

    // Write real config files into the mock game dir.
    let always_dst = install.project_dir.join(CFG_ALWAYS_PATH);
    fs::create_dir_all(always_dst.parent().unwrap()).unwrap();
    fs::write(&always_dst, b"[AI]\nSkill=High\n").unwrap();
    let always_hash = sha256_file(&always_dst).unwrap();

    let seed_dst = install.project_dir.join(CFG_SEED_PATH);
    fs::create_dir_all(seed_dst.parent().unwrap()).unwrap();
    fs::write(&seed_dst, b"{\"user_customized\": true}").unwrap();

    let mut manifest = sample_manifest();
    manifest.mods[0].configs[0].sha256 = always_hash;
    // Note: seed_once manifest hash stays HASH_CFG_SEED (different from disk), which is allowed!

    let ledger = clean_ledger();

    let clean_report =
        diff_against_game_install(&manifest, &ledger, &install, Some("fp-v1")).unwrap();
    assert!(clean_report.is_clean);

    // Mutate always_sync file on disk and bump game Steam build ID.
    fs::write(&always_dst, b"[AI]\nSkill=ModifiedLocally\n").unwrap();
    install.steam_build_id = Some("17000001".to_string());

    let drifted_report =
        diff_against_game_install(&manifest, &ledger, &install, Some("fp-v1")).unwrap();
    assert!(!drifted_report.is_clean);
    assert_eq!(drifted_report.config_drifts.len(), 1);
    assert_eq!(
        drifted_report.config_drifts[0].reason,
        ConfigDriftReason::HashMismatch
    );
    assert_eq!(
        drifted_report.build_mismatch,
        Some(BuildMismatch {
            installed_build_id: Some("17000001".to_string()),
            tested_build_id: "16543210".to_string(),
        })
    );
}
