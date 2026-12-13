use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{
    deploy_pak_mod, is_vanilla_or_merged_pak_stem, migrate_legacy_paks_mods_to_paks_dir,
    DeployError, PakTarget,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use red_river_sync_lib::vanilla::{disable_vanilla_mode, enable_vanilla_mode};
use tempfile::TempDir;

#[test]
fn deploys_pak_ucas_utoc_flat_into_content_paks_and_logic_mods_with_ledger_tracking() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    // Stage a nested paks_mods bundle (.pak + .ucas + .utoc + non-pak README)
    // Nested subdirectories inside the staged archive must flatten into Content/Paks/.
    let staged_ai = layout.staged_dir("tactical-ai", "1.2.0");
    fs::create_dir_all(staged_ai.join("Nested/Paks")).unwrap();
    fs::write(staged_ai.join("Nested/Paks/TacticalAI_P.pak"), b"pak-bytes").unwrap();
    fs::write(staged_ai.join("Nested/Paks/TacticalAI_P.ucas"), b"ucas-bytes").unwrap();
    fs::write(staged_ai.join("TacticalAI_P.utoc"), b"utoc-bytes").unwrap();
    fs::write(staged_ai.join("README.txt"), b"ignore me").unwrap();

    let deployed_ai = deploy_pak_mod(
        &install,
        &layout,
        &staged_ai,
        Path::new("."),
        PakTarget::PaksMods,
        "tactical-ai",
        &mut ledger,
    )
    .unwrap();

    assert_eq!(
        deployed_ai,
        vec![
            "Content/Paks/TacticalAI_P.pak",
            "Content/Paks/TacticalAI_P.ucas",
            "Content/Paks/TacticalAI_P.utoc",
        ]
    );
    assert!(install.paks_dir.join("TacticalAI_P.pak").is_file());
    assert!(install.paks_dir.join("TacticalAI_P.ucas").is_file());
    assert!(install.paks_dir.join("TacticalAI_P.utoc").is_file());
    assert!(!install.paks_dir.join("Nested").exists());
    assert!(!install.paks_dir.join("README.txt").exists());
    assert!(!install.mods_dir.join("TacticalAI_P.pak").exists());

    let pak_entry = ledger
        .files
        .get("Content/Paks/TacticalAI_P.pak")
        .expect("pak should be tracked in ledger");
    assert_eq!(pak_entry.mod_id, "tactical-ai");
    assert_eq!(
        pak_entry.sha256,
        sha256_file(&staged_ai.join("Nested/Paks/TacticalAI_P.pak")).unwrap()
    );
    assert_eq!(
        pak_entry.source_path.as_deref(),
        Some("staged/tactical-ai/1.2.0/Nested/Paks/TacticalAI_P.pak")
    );

    // Stage a LogicMod in a nested subfolder and deploy via `from` subpath
    let staged_logic = layout.staged_dir("nvg-logic", "0.9.0");
    fs::create_dir_all(staged_logic.join("LogicMods")).unwrap();
    fs::write(staged_logic.join("LogicMods/NVGLogic.pak"), b"logic-bytes").unwrap();

    let deployed_logic = deploy_pak_mod(
        &install,
        &layout,
        &staged_logic,
        Path::new("LogicMods"),
        PakTarget::LogicMods,
        "nvg-logic",
        &mut ledger,
    )
    .unwrap();

    assert_eq!(deployed_logic, vec!["Content/Paks/LogicMods/NVGLogic.pak"]);
    assert_eq!(
        fs::read(install.logic_mods_dir.join("NVGLogic.pak")).unwrap(),
        b"logic-bytes"
    );
    let logic_entry = ledger
        .files
        .get("Content/Paks/LogicMods/NVGLogic.pak")
        .expect("logic mod should be tracked in ledger");
    assert_eq!(logic_entry.mod_id, "nvg-logic");
    assert_eq!(
        logic_entry.source_path.as_deref(),
        Some("staged/nvg-logic/0.9.0/LogicMods/NVGLogic.pak")
    );
}

#[test]
fn rejects_path_traversal_and_missing_pak_files() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged_empty = layout.staged_dir("empty-mod", "1.0.0");
    fs::create_dir_all(&staged_empty).unwrap();
    fs::write(staged_empty.join("README.txt"), b"no paks here").unwrap();

    let err = deploy_pak_mod(
        &install,
        &layout,
        &staged_empty,
        Path::new("../escape"),
        PakTarget::PaksMods,
        "empty-mod",
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, DeployError::UnsafePath(_)));

    let err = deploy_pak_mod(
        &install,
        &layout,
        &staged_empty,
        Path::new("."),
        PakTarget::PaksMods,
        "empty-mod",
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, DeployError::NoMatchingFiles(_)));
}

#[test]
fn is_vanilla_or_merged_pak_stem_matches_protected_patterns_case_insensitively() {
    for stem in [
        "global",
        "Global",
        "pakchunk0-Windows",
        "pakchunk0_s1",
        "PAKCHUNK0",
        "Test_C-Windows",
        "IncursionRedRiver-WindowsNoEditor",
        "pakchunk999-irrmm_P",
        "PAKCHUNK999-IRRMM_P",
    ] {
        assert!(
            is_vanilla_or_merged_pak_stem(stem),
            "expected '{stem}' to be recognized as protected"
        );
    }

    for stem in [
        "TacticalAI_P",
        "pakchunk958-SecureContainer_P",
        "pakchunk1-MyMod_P",
        "GlobalLighting_P",
        "WindowsFix_P",
    ] {
        assert!(
            !is_vanilla_or_merged_pak_stem(stem),
            "expected '{stem}' to be allowed as a mod pak stem"
        );
    }
}

#[test]
fn rejects_vanilla_and_merged_pak_overwrites_without_mutating_disk_or_ledger() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let protected_files = [
        "global.utoc",
        "pakchunk0-Windows.pak",
        "Test_C-Windows.pak",
        "IncursionRedRiver-WindowsNoEditor.ucas",
        "pakchunk999-irrmm_P.pak",
    ];

    for file_name in protected_files {
        let existing_disk = install.paks_dir.join(file_name);
        fs::write(&existing_disk, b"original-protected-bytes").unwrap();

        // Single-file rule must refuse
        let staged_single = layout.staged_dir("bad-single", file_name);
        fs::create_dir_all(&staged_single).unwrap();
        fs::write(staged_single.join(file_name), b"malicious-overwrite").unwrap();

        let err = deploy_pak_mod(
            &install,
            &layout,
            &staged_single,
            Path::new(file_name),
            PakTarget::PaksMods,
            "bad-single",
            &mut ledger,
        )
        .unwrap_err();
        assert!(
            matches!(err, DeployError::ProtectedPakFile(_)),
            "single-file deploy of {file_name} should fail with ProtectedPakFile, got {err:?}"
        );
        assert_eq!(fs::read(&existing_disk).unwrap(), b"original-protected-bytes");

        // Directory rule containing both a valid mod pak and a protected pak must refuse atomically
        let staged_dir = layout.staged_dir("bad-dir", file_name);
        fs::create_dir_all(&staged_dir).unwrap();
        fs::write(staged_dir.join("LegitMod_P.pak"), b"legit").unwrap();
        fs::write(staged_dir.join(file_name), b"malicious-overwrite").unwrap();

        let err = deploy_pak_mod(
            &install,
            &layout,
            &staged_dir,
            Path::new("."),
            PakTarget::PaksMods,
            "bad-dir",
            &mut ledger,
        )
        .unwrap_err();
        assert!(
            matches!(err, DeployError::ProtectedPakFile(_)),
            "directory deploy containing {file_name} should fail with ProtectedPakFile, got {err:?}"
        );
        assert_eq!(fs::read(&existing_disk).unwrap(), b"original-protected-bytes");
        assert!(!install.paks_dir.join("LegitMod_P.pak").exists());
        assert!(ledger.files.is_empty());
    }
}

#[test]
fn rejects_duplicate_pak_filename_collisions_within_single_rule() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged = layout.staged_dir("dup-mod", "1.0.0");
    fs::create_dir_all(staged.join("variant_a")).unwrap();
    fs::create_dir_all(staged.join("variant_b")).unwrap();
    fs::write(staged.join("variant_a/Unique_P.pak"), b"unique").unwrap();
    fs::write(staged.join("variant_a/Shared_P.pak"), b"variant-a").unwrap();
    fs::write(staged.join("variant_b/shared_p.pak"), b"variant-b").unwrap();

    let err = deploy_pak_mod(
        &install,
        &layout,
        &staged,
        Path::new("."),
        PakTarget::PaksMods,
        "dup-mod",
        &mut ledger,
    )
    .unwrap_err();

    assert!(matches!(err, DeployError::FilenameCollision(_)));
    assert!(!install.paks_dir.join("Unique_P.pak").exists());
    assert!(!install.paks_dir.join("Shared_P.pak").exists());
    assert!(!install.paks_dir.join("shared_p.pak").exists());
    assert!(ledger.files.is_empty());
}

#[test]
fn migrates_legacy_paks_mods_to_paks_dir_clears_merge_fingerprint_prunes_empty_dir_and_round_trips_vanilla_mode() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    // Simulate legacy v0.3.x deployment inside Content/Paks/~mods/ (including nested subdir)
    let pak_path = install.mods_dir.join("SecureContainers_P.pak");
    fs::write(&pak_path, b"legacy-pak-bytes").unwrap();
    let staged_pak = layout
        .staged_dir("secure-containers", "1.0.0")
        .join("SecureContainers_P.pak");
    fs::create_dir_all(staged_pak.parent().unwrap()).unwrap();
    fs::write(&staged_pak, b"legacy-pak-bytes").unwrap();

    let nested_dir = install.mods_dir.join("SubMod");
    fs::create_dir_all(&nested_dir).unwrap();
    let ucas_path = nested_dir.join("SubMod_P.ucas");
    let utoc_path = nested_dir.join("SubMod_P.utoc");
    fs::write(&ucas_path, b"legacy-ucas-bytes").unwrap();
    fs::write(&utoc_path, b"legacy-utoc-bytes").unwrap();

    // LogicMod must remain untouched in Content/Paks/LogicMods/
    let logic_path = install.logic_mods_dir.join("NVGLogic.pak");
    fs::write(&logic_path, b"logic-pak-bytes").unwrap();

    let mut ledger = DeploymentLedger {
        merge_fingerprint: Some("existing-merge-fp".into()),
        ..DeploymentLedger::default()
    };
    ledger.record_file(
        "Content/Paks/~mods/SecureContainers_P.pak",
        DeployedFile {
            mod_id: "secure-containers".into(),
            sha256: sha256_file(&pak_path).unwrap(),
            source_path: Some("staged/secure-containers/1.0.0/SecureContainers_P.pak".into()),
            shared: false,
        },
    );
    ledger.record_file(
        "Content/Paks/~mods/SubMod/SubMod_P.ucas",
        DeployedFile::new("sub-mod", sha256_file(&ucas_path).unwrap()),
    );
    ledger.record_file(
        "Content/Paks/~mods/SubMod/SubMod_P.utoc",
        DeployedFile::new("sub-mod", sha256_file(&utoc_path).unwrap()),
    );
    ledger.record_file(
        "Content/Paks/LogicMods/NVGLogic.pak",
        DeployedFile::new("nvg-logic", sha256_file(&logic_path).unwrap()),
    );

    let report = migrate_legacy_paks_mods_to_paks_dir(&install, &mut ledger).unwrap();

    assert!(report.changed());
    assert_eq!(report.migrated_files.len(), 3);
    assert!(report.skipped_files.is_empty());
    assert!(report.removed_mods_dir);
    assert!(report.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);

    // Moved files live directly in Content/Paks/ and old ~mods/ directory is pruned
    assert!(!install.mods_dir.exists());
    assert_eq!(
        fs::read(install.paks_dir.join("SecureContainers_P.pak")).unwrap(),
        b"legacy-pak-bytes"
    );
    assert_eq!(
        fs::read(install.paks_dir.join("SubMod_P.ucas")).unwrap(),
        b"legacy-ucas-bytes"
    );
    assert_eq!(
        fs::read(install.paks_dir.join("SubMod_P.utoc")).unwrap(),
        b"legacy-utoc-bytes"
    );
    assert_eq!(fs::read(&logic_path).unwrap(), b"logic-pak-bytes");

    // Ledger keys updated while preserving metadata & LogicMods entry
    assert!(!ledger.contains_rel_path("Content/Paks/~mods/SecureContainers_P.pak"));
    assert!(ledger.contains_rel_path("Content/Paks/SecureContainers_P.pak"));
    assert!(ledger.contains_rel_path("Content/Paks/SubMod_P.ucas"));
    assert!(ledger.contains_rel_path("Content/Paks/SubMod_P.utoc"));
    assert!(ledger.contains_rel_path("Content/Paks/LogicMods/NVGLogic.pak"));
    assert_eq!(
        ledger
            .files
            .get("Content/Paks/SecureContainers_P.pak")
            .unwrap()
            .source_path
            .as_deref(),
        Some("staged/secure-containers/1.0.0/SecureContainers_P.pak")
    );

    // Second run is a clean idempotent no-op
    let second = migrate_legacy_paks_mods_to_paks_dir(&install, &mut ledger).unwrap();
    assert!(!second.changed());
    assert!(second.migrated_files.is_empty());

    // Vanilla Mode round-trips cleanly on migrated files (both staged and snapshot-backed)
    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!install.paks_dir.join("SecureContainers_P.pak").exists());
    assert!(!install.paks_dir.join("SubMod_P.ucas").exists());
    assert!(!install.paks_dir.join("SubMod_P.utoc").exists());
    assert!(!logic_path.exists());
    assert!(install.paks_dir.is_dir());

    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert_eq!(
        fs::read(install.paks_dir.join("SecureContainers_P.pak")).unwrap(),
        b"legacy-pak-bytes"
    );
    assert_eq!(
        fs::read(install.paks_dir.join("SubMod_P.ucas")).unwrap(),
        b"legacy-ucas-bytes"
    );
    assert_eq!(
        fs::read(install.paks_dir.join("SubMod_P.utoc")).unwrap(),
        b"legacy-utoc-bytes"
    );
    assert_eq!(fs::read(&logic_path).unwrap(), b"logic-pak-bytes");
}

#[test]
fn migration_noops_in_vanilla_mode_skips_protected_or_conflicting_files_and_keeps_non_empty_mods_dir() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();

    // Vanilla pak in Content/Paks/ + colliding tracked file in ~mods/
    let vanilla_pak = install.paks_dir.join("pakchunk0-Windows.pak");
    fs::write(&vanilla_pak, b"real-vanilla-pak").unwrap();
    let bad_legacy = install.mods_dir.join("pakchunk0-Windows.pak");
    fs::write(&bad_legacy, b"bogus-override").unwrap();

    // Existing untracked file in Content/Paks/ with different contents
    let existing_conflict = install.paks_dir.join("Conflict_P.pak");
    fs::write(&existing_conflict, b"existing-different").unwrap();
    let legacy_conflict = install.mods_dir.join("Conflict_P.pak");
    fs::write(&legacy_conflict, b"legacy-conflict").unwrap();

    // Legit legacy pak + unmanaged file in ~mods/
    let legit_legacy = install.mods_dir.join("Legit_P.pak");
    fs::write(&legit_legacy, b"legit-bytes").unwrap();
    let unmanaged = install.mods_dir.join("ManualUntracked_P.pak");
    fs::write(&unmanaged, b"unmanaged-bytes").unwrap();

    let mut ledger = DeploymentLedger {
        vanilla_mode: true,
        merge_fingerprint: Some("keep-fp".into()),
        ..DeploymentLedger::default()
    };
    ledger.record_file(
        "Content/Paks/~mods/pakchunk0-Windows.pak",
        DeployedFile::new("bad", sha256_file(&bad_legacy).unwrap()),
    );
    ledger.record_file(
        "Content/Paks/~mods/Conflict_P.pak",
        DeployedFile::new("conflict", sha256_file(&legacy_conflict).unwrap()),
    );
    ledger.record_file(
        "Content/Paks/~mods/Legit_P.pak",
        DeployedFile::new("legit", sha256_file(&legit_legacy).unwrap()),
    );

    // Part A: Vanilla Mode active -> complete no-op
    let noop_report = migrate_legacy_paks_mods_to_paks_dir(&install, &mut ledger).unwrap();
    assert!(!noop_report.changed());
    assert!(legit_legacy.is_file());
    assert!(!install.paks_dir.join("Legit_P.pak").exists());
    assert_eq!(ledger.merge_fingerprint.as_deref(), Some("keep-fp"));

    // Part B: Vanilla Mode off -> migrates Legit_P.pak, skips protected & conflicting, keeps ~mods/
    ledger.vanilla_mode = false;
    let report = migrate_legacy_paks_mods_to_paks_dir(&install, &mut ledger).unwrap();
    assert!(report.changed());
    assert_eq!(
        report.migrated_files,
        vec![(
            "Content/Paks/~mods/Legit_P.pak".to_string(),
            "Content/Paks/Legit_P.pak".to_string()
        )]
    );
    assert_eq!(report.skipped_files.len(), 2);
    assert!(!report.removed_mods_dir);
    assert!(report.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);

    // Protected & conflicting files in Content/Paks/ untouched
    assert_eq!(fs::read(&vanilla_pak).unwrap(), b"real-vanilla-pak");
    assert_eq!(fs::read(&existing_conflict).unwrap(), b"existing-different");
    assert_eq!(fs::read(&unmanaged).unwrap(), b"unmanaged-bytes");
    assert!(install.mods_dir.is_dir());
    assert_eq!(
        fs::read(install.paks_dir.join("Legit_P.pak")).unwrap(),
        b"legit-bytes"
    );
}
