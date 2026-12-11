use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{
    deploy_lua_mod, deploy_ue4ss_runtime, deploy_ue4ss_runtime_with_options, DeployError,
    LuaModSpec, Ue4ssDeployOptions,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{DeploymentLedger, SHARED_MOD_ID};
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

#[test]
fn mods_txt_is_shared_and_never_flips_ownership_or_gets_removed_by_single_mod_cleanup() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged_ue4ss = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_ue4ss.join("ue4ss/Mods")).unwrap();
    fs::write(staged_ue4ss.join("dwmapi.dll"), b"proxy-v1").unwrap();
    fs::write(staged_ue4ss.join("ue4ss/UE4SS.dll"), b"core-v1").unwrap();
    fs::write(
        staged_ue4ss.join("ue4ss/Mods/mods.txt"),
        "BPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();

    deploy_ue4ss_runtime(&install, &layout, &staged_ue4ss, &mut ledger).unwrap();
    let after_ue4ss = ledger
        .files
        .get("Binaries/Win64/ue4ss/Mods/mods.txt")
        .expect("mods.txt tracked after ue4ss deploy");
    assert!(after_ue4ss.shared, "mods.txt must be marked shared");
    assert_eq!(after_ue4ss.mod_id, SHARED_MOD_ID);
    assert_eq!(after_ue4ss.source_path, None);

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

    let after_lua = ledger
        .files
        .get("Binaries/Win64/ue4ss/Mods/mods.txt")
        .expect("mods.txt tracked after lua deploy");
    assert!(after_lua.shared);
    assert_eq!(after_lua.mod_id, SHARED_MOD_ID);

    // Single-mod ledger cleanup must never drop shared mods.txt
    ledger.remove_files_for_mod("ue4ss");
    ledger.remove_files_for_mod("tactical-hud");
    assert!(
        ledger.contains_rel_path("Binaries/Win64/ue4ss/Mods/mods.txt"),
        "shared mods.txt must survive single-mod ledger cleanup"
    );

    // Legacy ledger.json without `shared` field deserializes cleanly with shared = false
    let legacy_json = r#"{
        "schema_version": 1,
        "vanilla_mode": false,
        "merge_fingerprint": null,
        "mods": {},
        "files": {
            "Binaries/Win64/dwmapi.dll": {
                "mod_id": "ue4ss",
                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }
        }
    }"#;
    let parsed: DeploymentLedger = serde_json::from_str(legacy_json).unwrap();
    assert!(!parsed.files["Binaries/Win64/dwmapi.dll"].shared);
}

#[test]
fn updating_ue4ss_removes_stale_v1_files_while_preserving_mods_txt_lua_mods_and_settings_ini() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    // Deploy UE4SS v1
    let staged_v1 = layout.staged_dir("ue4ss", "2.5.2");
    fs::create_dir_all(staged_v1.join("ue4ss/Mods")).unwrap();
    fs::create_dir_all(staged_v1.join("ue4ss/OldDir")).unwrap();
    fs::write(staged_v1.join("dwmapi.dll"), b"proxy-v1").unwrap();
    fs::write(staged_v1.join("ue4ss/UE4SS.dll"), b"core-v1").unwrap();
    fs::write(staged_v1.join("ue4ss/legacy_v1_only.dll"), b"stale-v1").unwrap();
    fs::write(staged_v1.join("ue4ss/OldDir/obsolete.lua"), b"-- old").unwrap();
    fs::write(
        staged_v1.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 0\n",
    )
    .unwrap();
    fs::write(
        staged_v1.join("ue4ss/Mods/mods.txt"),
        "BPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();

    deploy_ue4ss_runtime(&install, &layout, &staged_v1, &mut ledger).unwrap();

    // User/curator customizes UE4SS-settings.ini on disk
    let settings_dst = install.ue4ss_dir.join("UE4SS-settings.ini");
    let custom_settings = b"[General]\nConsoleEnabled = 1\nGuiConsoleEnabled = 0\n";
    fs::write(&settings_dst, custom_settings).unwrap();

    // Deploy a Lua mod under ue4ss/Mods/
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

    // Deploy UE4SS v2 (drops legacy_v1_only.dll and OldDir/obsolete.lua, adds new_v2.dll)
    let staged_v2 = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_v2.join("ue4ss/Mods")).unwrap();
    fs::write(staged_v2.join("dwmapi.dll"), b"proxy-v2").unwrap();
    fs::write(staged_v2.join("ue4ss/UE4SS.dll"), b"core-v2").unwrap();
    fs::write(staged_v2.join("ue4ss/new_v2.dll"), b"fresh-v2").unwrap();
    fs::write(
        staged_v2.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 0\n",
    )
    .unwrap();
    fs::write(
        staged_v2.join("ue4ss/Mods/mods.txt"),
        "BPModLoaderMod : 1\nKeybinds : 1\n",
    )
    .unwrap();

    deploy_ue4ss_runtime(&install, &layout, &staged_v2, &mut ledger).unwrap();

    // v2 files deployed
    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-v2");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"core-v2"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("new_v2.dll")).unwrap(),
        b"fresh-v2"
    );

    // Stale v1 files removed from disk and ledger
    assert!(!install.ue4ss_dir.join("legacy_v1_only.dll").exists());
    assert!(!install.ue4ss_dir.join("OldDir/obsolete.lua").exists());
    assert!(!install.ue4ss_dir.join("OldDir").exists());
    assert!(!ledger.contains_rel_path("Binaries/Win64/ue4ss/legacy_v1_only.dll"));
    assert!(!ledger.contains_rel_path("Binaries/Win64/ue4ss/OldDir/obsolete.lua"));

    // Existing UE4SS-settings.ini preserved
    assert_eq!(fs::read(&settings_dst).unwrap(), custom_settings);

    // Lua mod and mods.txt intact
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"-- hud"
    );
    let mods = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods.is_enabled("TacticalHud"), Some(true));
    assert!(ledger.files["Binaries/Win64/ue4ss/Mods/mods.txt"].shared);
}

#[test]
fn updating_ue4ss_with_settings_override_replaces_settings_ini() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let staged_v1 = layout.staged_dir("ue4ss", "2.5.2");
    fs::create_dir_all(staged_v1.join("ue4ss/Mods")).unwrap();
    fs::write(staged_v1.join("dwmapi.dll"), b"proxy-v1").unwrap();
    fs::write(staged_v1.join("ue4ss/UE4SS.dll"), b"core-v1").unwrap();
    fs::write(
        staged_v1.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 0\n",
    )
    .unwrap();
    deploy_ue4ss_runtime(&install, &layout, &staged_v1, &mut ledger).unwrap();

    // Prepare a Squad Pack settings_override staged under layout
    let override_path = layout
        .staged_root()
        .join("_configs/ue4ss/UE4SS-settings.ini");
    fs::create_dir_all(override_path.parent().unwrap()).unwrap();
    let override_bytes = b"[General]\nConsoleEnabled = 1\nSquadPackOverride = 1\n";
    fs::write(&override_path, override_bytes).unwrap();

    let staged_v2 = layout.staged_dir("ue4ss", "3.0.1");
    fs::create_dir_all(staged_v2.join("ue4ss/Mods")).unwrap();
    fs::write(staged_v2.join("dwmapi.dll"), b"proxy-v2").unwrap();
    fs::write(staged_v2.join("ue4ss/UE4SS.dll"), b"core-v2").unwrap();
    fs::write(
        staged_v2.join("ue4ss/UE4SS-settings.ini"),
        b"[General]\nConsoleEnabled = 0\n",
    )
    .unwrap();

    deploy_ue4ss_runtime_with_options(
        &install,
        &layout,
        &staged_v2,
        &Ue4ssDeployOptions {
            settings_override_path: Some(&override_path),
        },
        &mut ledger,
    )
    .unwrap();

    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        override_bytes
    );
    assert_eq!(
        ledger.files["Binaries/Win64/ue4ss/UE4SS-settings.ini"]
            .source_path
            .as_deref(),
        Some("staged/_configs/ue4ss/UE4SS-settings.ini")
    );
}
