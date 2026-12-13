use std::fs;
use std::path::PathBuf;

use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::quarantine::{
    detect_unmanaged_files, list_quarantined_files, quarantine_unmanaged_files,
    restore_quarantined_files,
};
use tempfile::TempDir;

#[test]
fn detects_unmanaged_files_across_mod_dirs_and_ignores_ledger_tracked_files() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();

    // Unmanaged files across ~mods, LogicMods, and ue4ss
    fs::write(install.mods_dir.join("OldManual_P.pak"), b"manual-pak").unwrap();
    fs::write(install.logic_mods_dir.join("OldLogic.pak"), b"logic-pak").unwrap();
    fs::create_dir_all(install.ue4ss_dir.join("Mods/LegacyLua/scripts")).unwrap();
    fs::write(
        install.ue4ss_dir.join("Mods/LegacyLua/scripts/main.lua"),
        b"print('legacy')",
    )
    .unwrap();

    // Managed file tracked in the Deployment Ledger
    fs::write(install.mods_dir.join("Synced_P.pak"), b"synced-pak").unwrap();
    let mut ledger = DeploymentLedger::default();
    ledger.record_file(
        "Content/Paks/~mods/Synced_P.pak",
        DeployedFile::new("synced-mod", "abc123"),
    );

    let unmanaged = detect_unmanaged_files(&install, &ledger).unwrap();

    assert_eq!(
        unmanaged,
        vec![
            PathBuf::from("Binaries/Win64/ue4ss/Mods/LegacyLua/scripts/main.lua"),
            PathBuf::from("Content/Paks/LogicMods/OldLogic.pak"),
            PathBuf::from("Content/Paks/~mods/OldManual_P.pak"),
        ]
    );
}

#[test]
fn quarantines_unmanaged_files_into_pre_existing_backup_and_preserves_managed_files() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    // Unmanaged files
    let unmanaged_pak = install.mods_dir.join("OldManual_P.pak");
    fs::write(&unmanaged_pak, b"manual-pak").unwrap();
    let unmanaged_lua = install.ue4ss_dir.join("Mods/LegacyLua/scripts/main.lua");
    fs::create_dir_all(unmanaged_lua.parent().unwrap()).unwrap();
    fs::write(&unmanaged_lua, b"print('legacy')").unwrap();
    let unmanaged_proxy_dll = install.ue4ss_dir.parent().unwrap().join("dwmapi.dll");
    fs::write(&unmanaged_proxy_dll, b"ue4ss-proxy").unwrap();

    // Managed file
    let managed_pak = install.mods_dir.join("Synced_P.pak");
    fs::write(&managed_pak, b"synced-pak").unwrap();
    let mut ledger = DeploymentLedger::default();
    ledger.record_file(
        "Content/Paks/~mods/Synced_P.pak",
        DeployedFile::new("synced-mod", "abc123"),
    );

    let report =
        quarantine_unmanaged_files(&install, &ledger, &layout.pre_existing_backup_dir()).unwrap();

    assert_eq!(
        report.quarantined_files,
        vec![
            PathBuf::from("Binaries/Win64/dwmapi.dll"),
            PathBuf::from("Binaries/Win64/ue4ss/Mods/LegacyLua/scripts/main.lua"),
            PathBuf::from("Content/Paks/~mods/OldManual_P.pak"),
        ]
    );

    // Unmanaged files removed from game dir and moved to backups/pre-existing/
    assert!(!unmanaged_pak.exists());
    assert!(!unmanaged_lua.exists());
    assert!(!unmanaged_proxy_dll.exists());
    // Empty legacy subdirectory pruned cleanly while ue4ss root remains
    assert!(!install.ue4ss_dir.join("Mods/LegacyLua").exists());
    assert!(install.ue4ss_dir.exists());
    assert_eq!(
        fs::read(
            layout
                .pre_existing_backup_dir()
                .join("Binaries/Win64/dwmapi.dll")
        )
        .unwrap(),
        b"ue4ss-proxy"
    );
    assert_eq!(
        fs::read(
            layout
                .pre_existing_backup_dir()
                .join("Content/Paks/~mods/OldManual_P.pak")
        )
        .unwrap(),
        b"manual-pak"
    );
    assert_eq!(
        fs::read(
            layout
                .pre_existing_backup_dir()
                .join("Binaries/Win64/ue4ss/Mods/LegacyLua/scripts/main.lua")
        )
        .unwrap(),
        b"print('legacy')"
    );

    // Managed file remains untouched in game dir
    assert_eq!(fs::read(&managed_pak).unwrap(), b"synced-pak");
    assert!(detect_unmanaged_files(&install, &ledger).unwrap().is_empty());
}

#[test]
fn quarantine_is_noop_when_game_dir_has_no_unmanaged_files() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let ledger = DeploymentLedger::default();

    let report =
        quarantine_unmanaged_files(&install, &ledger, &layout.pre_existing_backup_dir()).unwrap();

    assert!(report.quarantined_files.is_empty());
    assert!(!layout.pre_existing_backup_dir().exists());
}

#[test]
fn restores_quarantined_files_back_into_game_directory() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let ledger = DeploymentLedger::default();
    let backup_dir = layout.pre_existing_backup_dir();

    let pak = install.mods_dir.join("MyManual_P.pak");
    fs::write(&pak, b"manual-pak").unwrap();
    let lua = install.ue4ss_dir.join("Mods/MyLua/scripts/main.lua");
    fs::create_dir_all(lua.parent().unwrap()).unwrap();
    fs::write(&lua, b"print('hi')").unwrap();

    let q_report = quarantine_unmanaged_files(&install, &ledger, &backup_dir).unwrap();
    assert_eq!(q_report.quarantined_files.len(), 2);
    assert!(!pak.exists());
    assert!(!lua.exists());
    assert_eq!(list_quarantined_files(&backup_dir).unwrap().len(), 2);

    let r_report = restore_quarantined_files(&install, &backup_dir).unwrap();
    assert_eq!(r_report.quarantined_files.len(), 2);
    assert_eq!(fs::read(&pak).unwrap(), b"manual-pak");
    assert_eq!(fs::read(&lua).unwrap(), b"print('hi')");
    assert!(list_quarantined_files(&backup_dir).unwrap().is_empty());
}

#[test]
fn quarantine_never_scans_or_moves_top_level_content_paks() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let ledger = DeploymentLedger::default();

    // Top-level Content/Paks files (vanilla, future Steam DLC, merger output, loose paks)
    fs::write(install.paks_dir.join("global.utoc"), b"global").unwrap();
    fs::write(install.paks_dir.join("pakchunk0-Windows.pak"), b"vanilla").unwrap();
    fs::write(install.paks_dir.join("DLC_NewMap_P.pak"), b"dlc").unwrap();
    fs::write(install.paks_dir.join("pakchunk999-irrmm_P.pak"), b"merged").unwrap();

    // Unmanaged file in legacy ~mods/ must still be detected & quarantined
    fs::write(install.mods_dir.join("OldManual_P.pak"), b"old-manual").unwrap();

    let unmanaged = detect_unmanaged_files(&install, &ledger).unwrap();
    assert_eq!(unmanaged, vec![PathBuf::from("Content/Paks/~mods/OldManual_P.pak")]);

    let report =
        quarantine_unmanaged_files(&install, &ledger, &layout.pre_existing_backup_dir()).unwrap();
    assert_eq!(
        report.quarantined_files,
        vec![PathBuf::from("Content/Paks/~mods/OldManual_P.pak")]
    );
    assert!(install.paks_dir.join("global.utoc").is_file());
    assert!(install.paks_dir.join("pakchunk0-Windows.pak").is_file());
    assert!(install.paks_dir.join("DLC_NewMap_P.pak").is_file());
    assert!(install.paks_dir.join("pakchunk999-irrmm_P.pak").is_file());
}
