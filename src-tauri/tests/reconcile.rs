use std::fs;

use red_river_sync_lib::deploy::UE4SS_MOD_ID;
use red_river_sync_lib::diff::{diff_against_game_install, Ue4ssStatus};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{
    clear_archive_cache_in_layout, reconcile_ledger_with_disk, reset_mod_tracking_in_layout,
    DeployedFile, DeploymentLedger, MaintenanceError,
};
use red_river_sync_lib::settings::AppSettings;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::merger::{compute_merge_fingerprint, MERGED_PAK_BASENAME};
use red_river_sync_lib::platform::macos::{create_mock_game_dir, DEFAULT_MOCK_BUILD_ID};
use tempfile::TempDir;

fn sample_manifest() -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Reconcile Test Pack".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: DEFAULT_MOCK_BUILD_ID.to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: "1".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 900,
            version: "1.2.0".to_string(),
        },
        mods: vec![
            ModEntry {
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
                sha256: "a".repeat(64),
                install_rules: vec![InstallRule {
                    from: "ArmorPlates_P.pak".to_string(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "tactical-hud".to_string(),
                name: "Tactical HUD".to_string(),
                author: "tester".to_string(),
                version: "2.0.0".to_string(),
                enabled: true,
                optional: false,
                load_order: 20,
                requires_merge: false,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".to_string(),
                    mod_id: 200,
                    file_id: 600,
                },
                sha256: "b".repeat(64),
                install_rules: vec![InstallRule {
                    from: "TacticalHud".to_string(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
        ],
    }
}

fn seed_clean_install_and_ledger(
    install: &red_river_sync_lib::platform::GameInstall,
    manifest: &SquadPackManifest,
) -> DeploymentLedger {
    let mut ledger = DeploymentLedger::default();

    // Standalone mod (2 files, requires_merge = false)
    fs::write(install.paks_dir.join("TacticalHud_P.pak"), b"hud-pak").unwrap();
    fs::write(install.paks_dir.join("TacticalHud_P.ucas"), b"hud-ucas").unwrap();
    ledger.record_mod("tactical-hud", "2.0.0", "b".repeat(64));
    ledger.record_file(
        "Content/Paks/TacticalHud_P.pak",
        DeployedFile::new("tactical-hud", "hash-hud-pak"),
    );
    ledger.record_file(
        "Content/Paks/TacticalHud_P.ucas",
        DeployedFile::new("tactical-hud", "hash-hud-ucas"),
    );

    // Merge-input mod (1 file, requires_merge = true)
    fs::write(install.paks_dir.join("ArmorPlates_P.pak"), b"armor-pak").unwrap();
    ledger.record_mod("armor-plates", "1.4.2", "a".repeat(64));
    ledger.record_file(
        "Content/Paks/ArmorPlates_P.pak",
        DeployedFile::new("armor-plates", "hash-armor-pak"),
    );

    // UE4SS runtime
    let win64_dir = install.ue4ss_dir.parent().unwrap();
    fs::create_dir_all(&install.ue4ss_dir).unwrap();
    fs::write(win64_dir.join("dwmapi.dll"), b"proxy").unwrap();
    fs::write(install.ue4ss_dir.join("UE4SS.dll"), b"ue4ss").unwrap();
    ledger.record_mod(UE4SS_MOD_ID, "3.0.1", "1".repeat(64));
    ledger.record_file(
        "Binaries/Win64/dwmapi.dll",
        DeployedFile::new(UE4SS_MOD_ID, "hash-dwmapi"),
    );
    ledger.record_file(
        "Binaries/Win64/ue4ss/UE4SS.dll",
        DeployedFile::new(UE4SS_MOD_ID, "hash-ue4ss"),
    );

    // Merged pak
    let merged_name = format!("{MERGED_PAK_BASENAME}.pak");
    fs::write(install.paks_dir.join(&merged_name), b"merged").unwrap();
    ledger.merge_fingerprint = compute_merge_fingerprint(manifest);
    ledger.record_file(
        format!("Content/Paks/{merged_name}"),
        DeployedFile::new("irr-mod-merger", "hash-merged"),
    );

    ledger
}

#[test]
fn full_mod_deletion_reconciles_to_missing_without_clearing_unrelated_merge_fingerprint() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    // Manually delete all files of tactical-hud (requires_merge = false)
    fs::remove_file(install.paks_dir.join("TacticalHud_P.pak")).unwrap();
    fs::remove_file(install.paks_dir.join("TacticalHud_P.ucas")).unwrap();

    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(report.changed());
    assert_eq!(report.removed_files.len(), 2);
    assert_eq!(report.dropped_mods, vec!["tactical-hud".to_string()]);
    assert!(!report.cleared_merge_fingerprint);
    assert!(ledger.merge_fingerprint.is_some());
    assert!(!ledger.mods.contains_key("tactical-hud"));
    assert!(!ledger.contains_rel_path("Content/Paks/TacticalHud_P.pak"));
    assert!(!ledger.contains_rel_path("Content/Paks/TacticalHud_P.ucas"));

    let expected_fp = compute_merge_fingerprint(&manifest);
    let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
        .unwrap();
    assert_eq!(diff.missing_mods.len(), 1);
    assert_eq!(diff.missing_mods[0].mod_id, "tactical-hud");
    assert!(diff.outdated_mods.is_empty());
    assert!(!diff.merge_required);
    assert!(diff.ue4ss_status.is_synced());
}

#[test]
fn partial_mod_deletion_reconciles_to_outdated() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    // Delete only one of tactical-hud's two tracked files
    fs::remove_file(install.paks_dir.join("TacticalHud_P.ucas")).unwrap();

    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(report.changed());
    assert_eq!(
        report.removed_files,
        vec!["Content/Paks/TacticalHud_P.ucas".to_string()]
    );
    assert_eq!(report.dropped_mods, vec!["tactical-hud".to_string()]);
    assert!(ledger.contains_rel_path("Content/Paks/TacticalHud_P.pak"));
    assert!(!ledger.contains_rel_path("Content/Paks/TacticalHud_P.ucas"));
    assert!(!ledger.mods.contains_key("tactical-hud"));

    let expected_fp = compute_merge_fingerprint(&manifest);
    let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
        .unwrap();
    assert!(diff.missing_mods.is_empty());
    assert_eq!(diff.outdated_mods.len(), 1);
    assert_eq!(diff.outdated_mods[0].mod_id, "tactical-hud");
    assert_eq!(diff.outdated_mods[0].installed_version, None);
    assert!(!diff.is_clean);
}

#[test]
fn merge_input_mod_deletion_clears_merge_fingerprint() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    // Delete armor-plates which has requires_merge = true
    fs::remove_file(install.paks_dir.join("ArmorPlates_P.pak")).unwrap();

    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(report.changed());
    assert_eq!(report.dropped_mods, vec!["armor-plates".to_string()]);
    assert!(report.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);

    let expected_fp = compute_merge_fingerprint(&manifest);
    let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
        .unwrap();
    assert_eq!(diff.missing_mods.len(), 1);
    assert_eq!(diff.missing_mods[0].mod_id, "armor-plates");
    assert!(diff.merge_required);
}

#[test]
fn ue4ss_binary_deletion_reconciles_to_ue4ss_missing() {
    for target in ["dwmapi", "ue4ss_dll", "untracked_dwmapi"] {
        let tmp = TempDir::new().unwrap();
        let install = create_mock_game_dir(tmp.path()).unwrap();
        let manifest = sample_manifest();
        let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

        let win64_dir = install.ue4ss_dir.parent().unwrap();
        match target {
            "dwmapi" => fs::remove_file(win64_dir.join("dwmapi.dll")).unwrap(),
            "ue4ss_dll" => fs::remove_file(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
            "untracked_dwmapi" => {
                // Even if dwmapi.dll was not in ledger.files, missing DLL must drop ledger.mods["ue4ss"]
                ledger.files.remove("Binaries/Win64/dwmapi.dll");
                fs::remove_file(win64_dir.join("dwmapi.dll")).unwrap();
            }
            _ => unreachable!(),
        }

        let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
        assert!(report.changed(), "case {target}");
        assert_eq!(
            report.dropped_mods,
            vec![UE4SS_MOD_ID.to_string()],
            "case {target}"
        );
        assert!(!ledger.mods.contains_key(UE4SS_MOD_ID), "case {target}");

        let expected_fp = compute_merge_fingerprint(&manifest);
        let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
            .unwrap();
        assert!(
            matches!(diff.ue4ss_status, Ue4ssStatus::Missing { .. }),
            "case {target} expected Ue4ssStatus::Missing, got {:?}",
            diff.ue4ss_status
        );
    }
}

#[test]
fn merged_pak_deletion_clears_merge_fingerprint_and_marks_merge_required() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    let merged_rel = format!("Content/Paks/{MERGED_PAK_BASENAME}.pak");
    fs::remove_file(install.paks_dir.join(format!("{MERGED_PAK_BASENAME}.pak"))).unwrap();

    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(report.changed());
    assert!(report.cleared_merge_fingerprint);
    assert_eq!(report.removed_files, vec![merged_rel.clone()]);
    assert!(report.dropped_mods.is_empty());
    assert_eq!(ledger.merge_fingerprint, None);
    assert!(!ledger.contains_rel_path(&merged_rel));

    let expected_fp = compute_merge_fingerprint(&manifest);
    let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
        .unwrap();
    assert!(diff.merge_required);
    assert!(diff.missing_mods.is_empty());
    assert!(diff.outdated_mods.is_empty());
    assert!(!diff.is_clean);
}

#[test]
fn missing_shared_file_is_removed_without_dropping_any_mods() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    ledger.record_file(
        "Binaries/Win64/ue4ss/Mods/mods.txt",
        DeployedFile::new_shared("hash-mods-txt"),
    );

    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(report.changed());
    assert_eq!(
        report.removed_files,
        vec!["Binaries/Win64/ue4ss/Mods/mods.txt".to_string()]
    );
    assert!(report.dropped_mods.is_empty());
    assert!(!report.cleared_merge_fingerprint);
    assert!(ledger.mods.contains_key("armor-plates"));
    assert!(ledger.mods.contains_key("tactical-hud"));
    assert!(ledger.mods.contains_key(UE4SS_MOD_ID));
}

#[test]
fn vanilla_mode_skips_reconciliation_completely() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    // Simulate Vanilla Mode: files removed from disk while vanilla_mode = true
    ledger.vanilla_mode = true;
    fs::remove_file(install.paks_dir.join("ArmorPlates_P.pak")).unwrap();
    fs::remove_file(install.paks_dir.join("TacticalHud_P.pak")).unwrap();
    fs::remove_file(install.paks_dir.join(format!("{MERGED_PAK_BASENAME}.pak"))).unwrap();
    fs::remove_file(install.ue4ss_dir.join("UE4SS.dll")).unwrap();

    let snapshot_before = ledger.clone();
    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(!report.changed());
    assert_eq!(ledger, snapshot_before);
}

#[test]
fn clean_disk_state_reports_no_changes() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();
    let manifest = sample_manifest();
    let mut ledger = seed_clean_install_and_ledger(&install, &manifest);

    let snapshot_before = ledger.clone();
    let report = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(!report.changed());
    assert_eq!(ledger, snapshot_before);

    let expected_fp = compute_merge_fingerprint(&manifest);
    let diff = diff_against_game_install(&manifest, &ledger, &install, expected_fp.as_deref())
        .unwrap();
    assert!(diff.is_clean);
}

fn seed_appdata_for_maintenance(layout: &AppDataLayout, vanilla_mode: bool) {
    let mut settings = AppSettings::default();
    settings.squad_pack_url = Some("https://github.com/squad/pack".to_string());
    settings.save_atomic(&layout.settings_path()).unwrap();

    let mut ledger = DeploymentLedger {
        vanilla_mode,
        ..DeploymentLedger::default()
    };
    ledger.record_mod("armor-plates", "1.4.2", "a".repeat(64));
    ledger.save_atomic(&layout.ledger_path()).unwrap();

    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::write(layout.archives_dir().join("archive1"), b"0123456789").unwrap();
    fs::write(layout.archives_dir().join("archive2"), b"abcde").unwrap();

    let staged_dir = layout.staged_dir("armor-plates", "1.4.2");
    fs::create_dir_all(&staged_dir).unwrap();
    fs::write(staged_dir.join("ArmorPlates_P.pak"), b"staged-pak-bytes").unwrap();

    fs::create_dir_all(layout.pre_existing_backup_dir()).unwrap();
    fs::write(
        layout.pre_existing_backup_dir().join("OldMod_P.pak"),
        b"quarantined",
    )
    .unwrap();
    fs::create_dir_all(layout.config_backups_dir()).unwrap();
    fs::write(layout.config_backups_dir().join("settings.ini"), b"backup").unwrap();
}

#[test]
fn clear_archive_cache_deletes_only_archives_and_preserves_other_state() {
    let tmp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));
    seed_appdata_for_maintenance(&layout, false);

    let report = clear_archive_cache_in_layout(&layout).unwrap();
    assert_eq!(report.removed_files, 2);
    assert_eq!(report.freed_bytes, 15);
    assert!(!layout.archives_dir().exists());

    // Ledger, staged, settings, and backups must remain intact
    assert!(layout.ledger_path().is_file());
    assert!(layout
        .staged_dir("armor-plates", "1.4.2")
        .join("ArmorPlates_P.pak")
        .is_file());
    assert!(layout.settings_path().is_file());
    assert!(layout
        .pre_existing_backup_dir()
        .join("OldMod_P.pak")
        .is_file());
    assert!(layout.config_backups_dir().join("settings.ini").is_file());

    let settings = AppSettings::load(&layout.settings_path()).unwrap();
    assert_eq!(
        settings.squad_pack_url.as_deref(),
        Some("https://github.com/squad/pack")
    );

    // Calling again when archives/ is already gone succeeds cleanly
    let second = clear_archive_cache_in_layout(&layout).unwrap();
    assert_eq!(second.removed_files, 0);
    assert_eq!(second.freed_bytes, 0);
}

#[test]
fn reset_mod_tracking_deletes_ledger_and_staged_while_preserving_settings_backups_and_archives() {
    let tmp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));
    seed_appdata_for_maintenance(&layout, false);

    let report = reset_mod_tracking_in_layout(&layout).unwrap();
    assert!(report.removed_ledger);
    assert_eq!(report.removed_staged_files, 1);
    assert_eq!(report.freed_bytes, b"staged-pak-bytes".len() as u64);

    assert!(!layout.ledger_path().exists());
    assert!(!layout.staged_root().exists());

    // settings.json, backups/, and archives/ must remain intact
    assert!(layout.settings_path().is_file());
    assert!(layout
        .pre_existing_backup_dir()
        .join("OldMod_P.pak")
        .is_file());
    assert!(layout.config_backups_dir().join("settings.ini").is_file());
    assert!(layout.archives_dir().join("archive1").is_file());
    assert!(layout.archives_dir().join("archive2").is_file());

    let settings = AppSettings::load(&layout.settings_path()).unwrap();
    assert_eq!(
        settings.squad_pack_url.as_deref(),
        Some("https://github.com/squad/pack")
    );

    // Calling again when ledger.json and staged/ are missing succeeds cleanly (treats vanilla_mode as false)
    let second = reset_mod_tracking_in_layout(&layout).unwrap();
    assert!(!second.removed_ledger);
    assert_eq!(second.removed_staged_files, 0);
    assert_eq!(second.freed_bytes, 0);
}

#[test]
fn maintenance_operations_refuse_in_vanilla_mode_without_deleting_anything() {
    let tmp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));
    seed_appdata_for_maintenance(&layout, true);

    let cache_err = clear_archive_cache_in_layout(&layout).unwrap_err();
    assert!(matches!(cache_err, MaintenanceError::VanillaModeActive));

    let reset_err = reset_mod_tracking_in_layout(&layout).unwrap_err();
    assert!(matches!(reset_err, MaintenanceError::VanillaModeActive));

    // Everything must still exist untouched
    assert!(layout.ledger_path().is_file());
    assert!(layout.archives_dir().join("archive1").is_file());
    assert!(layout
        .staged_dir("armor-plates", "1.4.2")
        .join("ArmorPlates_P.pak")
        .is_file());
    assert!(layout.settings_path().is_file());
    assert!(layout
        .pre_existing_backup_dir()
        .join("OldMod_P.pak")
        .is_file());
}
