use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{
    deploy_lua_mod, deploy_pak_mod, deploy_synced_config, deploy_ue4ss_runtime, ConfigPolicy,
    DeployError, LuaModSpec, PakTarget,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::quarantine::detect_unmanaged_files;
use red_river_sync_lib::vanilla::{disable_vanilla_mode, enable_vanilla_mode, VanillaError};
use tempfile::TempDir;

#[test]
fn full_round_trip_deploy_enable_vanilla_mode_and_restore() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    // 1. Stage & deploy Pak mod (~mods)
    let staged_ai = layout.staged_dir("tactical-ai", "1.0.0");
    fs::create_dir_all(&staged_ai).unwrap();
    fs::write(staged_ai.join("TacticalAI_P.pak"), b"ai-pak").unwrap();
    fs::write(staged_ai.join("TacticalAI_P.ucas"), b"ai-ucas").unwrap();
    fs::write(staged_ai.join("TacticalAI_P.utoc"), b"ai-utoc").unwrap();
    deploy_pak_mod(
        &install,
        &layout,
        &staged_ai,
        Path::new("."),
        PakTarget::PaksMods,
        "tactical-ai",
        &mut ledger,
    )
    .unwrap();

    // 2. Stage & deploy LogicMod
    let staged_logic = layout.staged_dir("nvg-logic", "1.0.0");
    fs::create_dir_all(&staged_logic).unwrap();
    fs::write(staged_logic.join("NVGLogic.pak"), b"nvg-logic-pak").unwrap();
    deploy_pak_mod(
        &install,
        &layout,
        &staged_logic,
        Path::new("."),
        PakTarget::LogicMods,
        "nvg-logic",
        &mut ledger,
    )
    .unwrap();

    // 3. Stage & deploy UE4SS runtime
    let staged_ue4ss = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_ue4ss.join("ue4ss/Mods/BPModLoaderMod/scripts")).unwrap();
    fs::write(staged_ue4ss.join("dwmapi.dll"), b"proxy-dll").unwrap();
    fs::write(staged_ue4ss.join("ue4ss/UE4SS.dll"), b"ue4ss-core").unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 1\n",
    )
    .unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/mods.txt"),
        "; UE4SS built-ins\nBPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/BPModLoaderMod/scripts/main.lua"),
        b"-- bp loader",
    )
    .unwrap();
    deploy_ue4ss_runtime(&install, &layout, &staged_ue4ss, &mut ledger).unwrap();

    // 4. Stage & deploy Lua mod + enable in mods.txt
    let staged_lua = layout.staged_dir("tactical-hud", "2.0.0");
    fs::create_dir_all(staged_lua.join("TacticalHud/scripts")).unwrap();
    fs::write(
        staged_lua.join("TacticalHud/scripts/main.lua"),
        b"print('hud')",
    )
    .unwrap();
    deploy_lua_mod(
        &install,
        &layout,
        &LuaModSpec {
            staged_dir: &staged_lua,
            from: Path::new("TacticalHud"),
            mod_folder_name: "TacticalHud",
            mod_id: "tactical-hud",
            enable_in_mods_txt: true,
        },
        &mut ledger,
    )
    .unwrap();

    // 5. Deploy Synced Configs (always_sync + seed_once with user edit)
    let repo_configs = temp.path().join("squad-pack/configs");
    fs::create_dir_all(&repo_configs).unwrap();
    let ue4ss_cfg = repo_configs.join("UE4SS-settings.ini");
    fs::write(&ue4ss_cfg, b"[General]\nConsoleEnabled = 0\n").unwrap();
    deploy_synced_config(
        &install,
        &layout,
        &ue4ss_cfg,
        Path::new("Binaries/Win64/ue4ss/UE4SS-settings.ini"),
        ConfigPolicy::AlwaysSync,
        "ue4ss",
        &mut ledger,
    )
    .unwrap();

    let hud_cfg = repo_configs.join("hud.json");
    fs::write(&hud_cfg, br#"{"scale":1.0}"#).unwrap();
    deploy_synced_config(
        &install,
        &layout,
        &hud_cfg,
        Path::new("Binaries/Win64/ue4ss/Mods/TacticalHud/config.json"),
        ConfigPolicy::SeedOnce,
        "tactical-hud",
        &mut ledger,
    )
    .unwrap();
    // Simulate local user edit to seed_once config
    let hud_cfg_target = install
        .ue4ss_dir
        .join("Mods/TacticalHud/config.json");
    fs::write(&hud_cfg_target, br#"{"scale":1.5}"#).unwrap();

    // Verify pre-vanilla state
    assert!(detect_unmanaged_files(&install, &ledger).unwrap().is_empty());
    let expected_mods_txt = fs::read_to_string(install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(
        expected_mods_txt,
        "; UE4SS built-ins\nBPModLoaderMod : 1\nTacticalHud : 1\nKeybinds : 1\n"
    );

    // 6. Enable Vanilla Mode
    let enable_report = enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(ledger.vanilla_mode);
    assert_eq!(enable_report.files_affected.len(), ledger.files.len());
    ledger.save_atomic(&layout.ledger_path()).unwrap();

    // Game dir is completely clean
    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert!(!win64_dir.join("dwmapi.dll").exists());
    assert!(!install.mods_dir.join("TacticalAI_P.pak").exists());
    assert!(!install.logic_mods_dir.join("NVGLogic.pak").exists());
    assert!(!install.ue4ss_dir.join("UE4SS.dll").exists());
    assert!(!install.ue4ss_dir.join("Mods/mods.txt").exists());
    assert!(!install.ue4ss_dir.join("Mods/TacticalHud").exists());
    assert!(detect_unmanaged_files(&install, &ledger).unwrap().is_empty());

    // Staging Area remains intact and staged pak was not duplicated into vanilla snapshot
    assert!(staged_ai.join("TacticalAI_P.pak").is_file());
    assert!(staged_ue4ss.join("dwmapi.dll").is_file());
    assert!(!layout
        .vanilla_snapshot_dir()
        .join("Content/Paks/~mods/TacticalAI_P.pak")
        .exists());

    // 7. Reload ledger and Disable Vanilla Mode
    let mut reloaded_ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert!(reloaded_ledger.vanilla_mode);

    let restore_report = disable_vanilla_mode(&install, &layout, &mut reloaded_ledger).unwrap();
    assert!(!reloaded_ledger.vanilla_mode);
    assert_eq!(
        restore_report.files_affected.len(),
        reloaded_ledger.files.len()
    );

    // Everything is fully restored byte-for-byte
    assert_eq!(
        fs::read(install.mods_dir.join("TacticalAI_P.pak")).unwrap(),
        b"ai-pak"
    );
    assert_eq!(
        fs::read(install.logic_mods_dir.join("NVGLogic.pak")).unwrap(),
        b"nvg-logic-pak"
    );
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-dll");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"ue4ss-core"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        b"[General]\nConsoleEnabled = 0\n"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"print('hud')"
    );
    assert_eq!(fs::read(&hud_cfg_target).unwrap(), br#"{"scale":1.5}"#);
    assert_eq!(
        fs::read_to_string(install.ue4ss_dir.join("Mods/mods.txt")).unwrap(),
        expected_mods_txt
    );
    let restored_mods = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(
        restored_mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", true),
            ("Keybinds", true),
        ]
    );
    assert!(!layout.vanilla_snapshot_dir().exists());
    assert!(detect_unmanaged_files(&install, &reloaded_ledger)
        .unwrap()
        .is_empty());
}

#[test]
fn vanilla_mode_toggles_are_idempotent() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged = layout.staged_dir("mod-a", "1.0.0");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("ModA_P.pak"), b"mod-a").unwrap();
    deploy_pak_mod(
        &install,
        &layout,
        &staged,
        Path::new("."),
        PakTarget::PaksMods,
        "mod-a",
        &mut ledger,
    )
    .unwrap();

    // Disabling when already disabled is a no-op
    let noop_disable = disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(noop_disable.files_affected.is_empty());
    assert!(!ledger.vanilla_mode);

    // Enabling twice: second call is a no-op
    let first_enable = enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert_eq!(first_enable.files_affected.len(), 1);
    let second_enable = enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(second_enable.files_affected.is_empty());
    assert!(ledger.vanilla_mode);
}

#[test]
fn disable_vanilla_mode_errors_if_staged_source_was_deleted() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged = layout.staged_dir("mod-a", "1.0.0");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("ModA_P.pak"), b"mod-a").unwrap();
    deploy_pak_mod(
        &install,
        &layout,
        &staged,
        Path::new("."),
        PakTarget::PaksMods,
        "mod-a",
        &mut ledger,
    )
    .unwrap();

    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    fs::remove_file(staged.join("ModA_P.pak")).unwrap();

    let err = disable_vanilla_mode(&install, &layout, &mut ledger).unwrap_err();
    assert!(matches!(err, VanillaError::MissingRestoreSource(_)));
    assert!(ledger.vanilla_mode);
}

#[test]
fn deployers_reject_writes_while_vanilla_mode_is_active() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();
    ledger.vanilla_mode = true;

    let staged = layout.staged_dir("mod-a", "1.0.0");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("ModA_P.pak"), b"mod-a").unwrap();

    let err = deploy_pak_mod(
        &install,
        &layout,
        &staged,
        Path::new("."),
        PakTarget::PaksMods,
        "mod-a",
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, DeployError::VanillaModeActive));
    assert!(!install.mods_dir.join("ModA_P.pak").exists());
}
