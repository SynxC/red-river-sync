use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{deploy_lua_mod, deploy_ue4ss_runtime, DeployError, LuaModSpec};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use tempfile::TempDir;

#[test]
fn deploys_ue4ss_runtime_dwmapi_and_ue4ss_tree_with_ledger_tracking() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged_ue4ss = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_ue4ss.join("ue4ss/Mods/BPModLoaderMod/scripts")).unwrap();
    fs::write(staged_ue4ss.join("dwmapi.dll"), b"proxy-dll").unwrap();
    fs::write(staged_ue4ss.join("ue4ss/UE4SS.dll"), b"ue4ss-core").unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 0\n",
    )
    .unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/mods.txt"),
        "; Default UE4SS mods\nBPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/BPModLoaderMod/scripts/main.lua"),
        b"-- bp loader",
    )
    .unwrap();

    let deployed = deploy_ue4ss_runtime(&install, &layout, &staged_ue4ss, &mut ledger).unwrap();

    assert_eq!(
        deployed,
        vec![
            "Binaries/Win64/dwmapi.dll",
            "Binaries/Win64/ue4ss/Mods/BPModLoaderMod/scripts/main.lua",
            "Binaries/Win64/ue4ss/Mods/mods.txt",
            "Binaries/Win64/ue4ss/UE4SS-settings.ini",
            "Binaries/Win64/ue4ss/UE4SS.dll",
        ]
    );

    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-dll");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"ue4ss-core"
    );

    let proxy_entry = ledger.files.get("Binaries/Win64/dwmapi.dll").unwrap();
    assert_eq!(proxy_entry.mod_id, "ue4ss");
    assert_eq!(
        proxy_entry.source_path.as_deref(),
        Some("staged/ue4ss/3.0.1/dwmapi.dll")
    );
}

#[test]
fn deploys_lua_mod_into_ue4ss_mods_and_updates_mods_txt() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    // Pre-populate mods.txt as if UE4SS runtime was deployed
    let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
    fs::write(
        &mods_txt_path,
        "; Built-in\nBPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();

    let staged_lua = layout.staged_dir("tactical-hud", "2.1.0");
    fs::create_dir_all(staged_lua.join("TacticalHud/scripts")).unwrap();
    fs::write(
        staged_lua.join("TacticalHud/scripts/main.lua"),
        b"print('tactical hud')",
    )
    .unwrap();

    let deployed = deploy_lua_mod(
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

    assert_eq!(
        deployed,
        vec!["Binaries/Win64/ue4ss/Mods/TacticalHud/scripts/main.lua"]
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"print('tactical hud')"
    );

    let mods_txt = ModsTxt::load_or_default(&mods_txt_path).unwrap();
    assert_eq!(
        mods_txt.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", true),
            ("Keybinds", true),
        ]
    );
    assert!(fs::read_to_string(&mods_txt_path)
        .unwrap()
        .starts_with("; Built-in\nBPModLoaderMod : 1\n"));

    let mods_txt_entry = ledger
        .files
        .get("Binaries/Win64/ue4ss/Mods/mods.txt")
        .expect("mods.txt should be tracked in ledger");
    assert_eq!(mods_txt_entry.source_path, None);
}

#[test]
fn rejects_incomplete_ue4ss_runtime_and_unsafe_lua_mod_folder_name() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let broken_ue4ss = layout.staged_dir("ue4ss", "broken");
    fs::create_dir_all(&broken_ue4ss).unwrap();
    let err = deploy_ue4ss_runtime(&install, &layout, &broken_ue4ss, &mut ledger).unwrap_err();
    assert!(matches!(err, DeployError::MissingUe4ssRuntime(_)));

    let staged_lua = layout.staged_dir("bad-lua", "1.0.0");
    fs::create_dir_all(&staged_lua).unwrap();
    fs::write(staged_lua.join("main.lua"), b"-- lua").unwrap();
    let err = deploy_lua_mod(
        &install,
        &layout,
        &LuaModSpec {
            staged_dir: &staged_lua,
            from: Path::new("."),
            mod_folder_name: "../escape",
            mod_id: "bad-lua",
            enable_in_mods_txt: true,
        },
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, DeployError::UnsafePath(_)));
}

#[test]
fn redeploying_ue4ss_runtime_preserves_existing_lua_mod_entries_in_mods_txt() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged_ue4ss = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_ue4ss.join("ue4ss/Mods")).unwrap();
    fs::write(staged_ue4ss.join("dwmapi.dll"), b"proxy-dll").unwrap();
    fs::write(staged_ue4ss.join("ue4ss/UE4SS.dll"), b"ue4ss-core").unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/mods.txt"),
        "BPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();

    deploy_ue4ss_runtime(&install, &layout, &staged_ue4ss, &mut ledger).unwrap();

    let staged_lua = layout.staged_dir("tactical-hud", "1.0.0");
    fs::create_dir_all(staged_lua.join("TacticalHud/scripts")).unwrap();
    fs::write(staged_lua.join("TacticalHud/scripts/main.lua"), b"-- hud").unwrap();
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

    // Re-deploy UE4SS runtime; TacticalHud must remain enabled in mods.txt
    deploy_ue4ss_runtime(&install, &layout, &staged_ue4ss, &mut ledger).unwrap();
    let mods = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(
        mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", true),
            ("Keybinds", true),
        ]
    );
}
