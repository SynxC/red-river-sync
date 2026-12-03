use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{deploy_pak_mod, DeployError, PakTarget};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::TempDir;

#[test]
fn deploys_pak_ucas_utoc_into_paks_mods_and_logic_mods_with_ledger_tracking() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    // Stage a standard ~mods pak bundle (.pak + .ucas + .utoc + non-pak README)
    let staged_ai = layout.staged_dir("tactical-ai", "1.2.0");
    fs::create_dir_all(&staged_ai).unwrap();
    fs::write(staged_ai.join("TacticalAI_P.pak"), b"pak-bytes").unwrap();
    fs::write(staged_ai.join("TacticalAI_P.ucas"), b"ucas-bytes").unwrap();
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
            "Content/Paks/~mods/TacticalAI_P.pak",
            "Content/Paks/~mods/TacticalAI_P.ucas",
            "Content/Paks/~mods/TacticalAI_P.utoc",
        ]
    );
    assert!(install.mods_dir.join("TacticalAI_P.pak").is_file());
    assert!(install.mods_dir.join("TacticalAI_P.ucas").is_file());
    assert!(install.mods_dir.join("TacticalAI_P.utoc").is_file());
    assert!(!install.mods_dir.join("README.txt").exists());

    let pak_entry = ledger
        .files
        .get("Content/Paks/~mods/TacticalAI_P.pak")
        .expect("pak should be tracked in ledger");
    assert_eq!(pak_entry.mod_id, "tactical-ai");
    assert_eq!(
        pak_entry.sha256,
        sha256_file(&staged_ai.join("TacticalAI_P.pak")).unwrap()
    );
    assert_eq!(
        pak_entry.source_path.as_deref(),
        Some("staged/tactical-ai/1.2.0/TacticalAI_P.pak")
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
