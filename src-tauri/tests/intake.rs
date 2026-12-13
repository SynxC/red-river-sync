use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use red_river_sync_lib::intake::{ingest_dropped_archive, IntakeError};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for (name, content) in entries {
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(content).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

fn manifest_with_mod(mod_entry: ModEntry) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "16500000".into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".into(),
            },
            sha256: "a".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 1,
            version: "1.0.0".into(),
        },
        mods: vec![mod_entry],
    }
}

#[test]
fn ingests_matching_dropped_zip_caches_stages_deploys_and_records_ledger() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let dropped_zip = tmp.path().join("tactical_bundle.zip");
    build_zip(
        &dropped_zip,
        &[
            ("paks/Tactical_P.pak", b"pak-bytes"),
            ("logic/LogicHelper.pak", b"logic-bytes"),
            ("lua/TacticalLua/scripts/main.lua", b"print('hi')"),
        ],
    );
    let archive_sha = sha256_file(&dropped_zip).unwrap();

    let manifest = manifest_with_mod(ModEntry {
        id: "tactical-bundle".into(),
        name: "Tactical Bundle".into(),
        author: "Modder".into(),
        version: "2.1.0".into(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 42,
            file_id: 108,
        },
        sha256: archive_sha.to_ascii_uppercase(),
        install_rules: vec![
            InstallRule {
                from: "paks".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            },
            InstallRule {
                from: "logic".into(),
                to: InstallTarget::LogicMods,
                enable_in_mods_txt: None,
            },
            InstallRule {
                from: "lua/TacticalLua".into(),
                to: InstallTarget::Ue4ssMods,
                enable_in_mods_txt: Some(true),
            },
        ],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    let mut ledger = DeploymentLedger::default();
    let result = ingest_dropped_archive(&dropped_zip, &manifest, &install, &layout, &mut ledger)
        .expect("matching archive should ingest cleanly");

    assert_eq!(result.mod_id, "tactical-bundle");
    assert_eq!(result.version, "2.1.0");
    assert_eq!(result.sha256, archive_sha);
    assert!(result.archive_path.is_file());
    assert_eq!(result.archive_path, layout.archives_dir().join(&archive_sha));
    assert!(result.staged_dir.is_dir());

    // Deployed files exist in GameInstall
    assert_eq!(
        fs::read(install.paks_dir.join("Tactical_P.pak")).unwrap(),
        b"pak-bytes"
    );
    assert_eq!(
        fs::read(install.logic_mods_dir.join("LogicHelper.pak")).unwrap(),
        b"logic-bytes"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalLua/scripts/main.lua")).unwrap(),
        b"print('hi')"
    );

    // mods.txt was enabled
    let mods_txt = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods_txt.is_enabled("TacticalLua"), Some(true));

    // Deployment Ledger recorded both files and mod metadata
    let deployed_mod = ledger
        .mods
        .get("tactical-bundle")
        .expect("mod should be recorded in ledger.mods");
    assert_eq!(deployed_mod.version, "2.1.0");
    assert_eq!(deployed_mod.sha256, archive_sha);
    assert!(ledger.contains_rel_path("Content/Paks/Tactical_P.pak"));
    assert!(ledger.contains_rel_path("Content/Paks/LogicMods/LogicHelper.pak"));
    assert!(ledger.contains_rel_path("Binaries/Win64/ue4ss/Mods/TacticalLua/scripts/main.lua"));
    assert_eq!(result.deployed_files.len(), 3);
}

#[test]
fn rejects_unmatched_archive_without_modifying_staging_or_ledger() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let dropped_zip = tmp.path().join("unknown.zip");
    build_zip(&dropped_zip, &[("SomeMod_P.pak", b"unknown-bytes")]);
    let actual_sha = sha256_file(&dropped_zip).unwrap();

    let manifest = manifest_with_mod(ModEntry {
        id: "expected-mod".into(),
        name: "Expected Mod".into(),
        author: "Modder".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 1,
            file_id: 2,
        },
        sha256: "f".repeat(64),
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    let mut ledger = DeploymentLedger::default();
    let err = ingest_dropped_archive(&dropped_zip, &manifest, &install, &layout, &mut ledger)
        .unwrap_err();

    match err {
        IntakeError::UnmatchedArchive { sha256, .. } => assert_eq!(sha256, actual_sha),
        other => panic!("expected UnmatchedArchive, got {other:?}"),
    }

    assert!(!layout.archives_dir().exists());
    assert!(!layout.staged_root().exists());
    assert!(ledger.mods.is_empty());
    assert!(ledger.files.is_empty());
}

#[test]
fn rejects_intake_while_vanilla_mode_is_active() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let dropped_zip = tmp.path().join("mod.zip");
    build_zip(&dropped_zip, &[("Mod_P.pak", b"pak")]);
    let sha = sha256_file(&dropped_zip).unwrap();

    let manifest = manifest_with_mod(ModEntry {
        id: "mod-a".into(),
        name: "Mod A".into(),
        author: "Modder".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 1,
            file_id: 2,
        },
        sha256: sha,
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    let mut ledger = DeploymentLedger {
        vanilla_mode: true,
        ..DeploymentLedger::default()
    };

    let err = ingest_dropped_archive(&dropped_zip, &manifest, &install, &layout, &mut ledger)
        .unwrap_err();
    assert!(matches!(err, IntakeError::VanillaModeActive));
}

#[test]
fn ingests_matching_dropped_7z_archive() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let src_dir = tmp.path().join("sevenz-src");
    fs::create_dir_all(src_dir.join("paks")).unwrap();
    fs::write(src_dir.join("paks/Realism_P.pak"), b"7z-pak-data").unwrap();

    let dropped_7z = tmp.path().join("realism.7z");
    sevenz_rust::compress_to_path(&src_dir, &dropped_7z).unwrap();
    let archive_sha = sha256_file(&dropped_7z).unwrap();

    let manifest = manifest_with_mod(ModEntry {
        id: "realism".into(),
        name: "Realism Overhaul".into(),
        author: "Modder".into(),
        version: "1.4.0".into(),
        enabled: true,
        optional: false,
        load_order: 5,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 77,
            file_id: 204,
        },
        sha256: archive_sha.clone(),
        install_rules: vec![InstallRule {
            from: "paks".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    let mut ledger = DeploymentLedger::default();
    let result = ingest_dropped_archive(&dropped_7z, &manifest, &install, &layout, &mut ledger)
        .expect("matching .7z archive should ingest cleanly");

    assert_eq!(result.mod_id, "realism");
    assert_eq!(result.sha256, archive_sha);
    assert_eq!(
        fs::read(install.paks_dir.join("Realism_P.pak")).unwrap(),
        b"7z-pak-data"
    );
    assert!(ledger.contains_rel_path("Content/Paks/Realism_P.pak"));
    assert_eq!(ledger.mods["realism"].version, "1.4.0");
}

#[test]
fn upgrading_mod_via_intake_removes_orphaned_files_from_previous_version() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let v1_zip = tmp.path().join("pack_v1.zip");
    build_zip(&v1_zip, &[("OldName_v1_P.pak", b"v1-bytes")]);
    let v1_sha = sha256_file(&v1_zip).unwrap();

    let v1_manifest = manifest_with_mod(ModEntry {
        id: "weapons".into(),
        name: "Weapons Pack".into(),
        author: "Modder".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 10,
            file_id: 100,
        },
        sha256: v1_sha,
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    let mut ledger = DeploymentLedger::default();
    ingest_dropped_archive(&v1_zip, &v1_manifest, &install, &layout, &mut ledger).unwrap();
    assert!(install.paks_dir.join("OldName_v1_P.pak").is_file());
    assert!(ledger.contains_rel_path("Content/Paks/OldName_v1_P.pak"));

    // Upgrade to v2 with a renamed pak file
    let v2_zip = tmp.path().join("pack_v2.zip");
    build_zip(&v2_zip, &[("NewName_v2_P.pak", b"v2-bytes")]);
    let v2_sha = sha256_file(&v2_zip).unwrap();

    let v2_manifest = manifest_with_mod(ModEntry {
        id: "weapons".into(),
        name: "Weapons Pack".into(),
        author: "Modder".into(),
        version: "2.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 10,
            file_id: 200,
        },
        sha256: v2_sha.clone(),
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    });

    ingest_dropped_archive(&v2_zip, &v2_manifest, &install, &layout, &mut ledger).unwrap();

    assert!(!install.paks_dir.join("OldName_v1_P.pak").exists());
    assert!(!ledger.contains_rel_path("Content/Paks/OldName_v1_P.pak"));
    assert_eq!(
        fs::read(install.paks_dir.join("NewName_v2_P.pak")).unwrap(),
        b"v2-bytes"
    );
    assert!(ledger.contains_rel_path("Content/Paks/NewName_v2_P.pak"));
    assert_eq!(ledger.mods["weapons"].version, "2.0.0");
    assert_eq!(ledger.mods["weapons"].sha256, v2_sha);
}
