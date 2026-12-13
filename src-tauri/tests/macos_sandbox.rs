use tempfile::TempDir;

use red_river_sync_lib::adopt::scan_existing_mods;
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::platform::macos::{
    create_mock_game_dir, seed_dev_sandbox, MacOsPlatform, DEFAULT_MOCK_BUILD_ID,
};
use red_river_sync_lib::platform::GamePlatform;

#[test]
fn create_mock_game_dir_creates_expected_tree_and_synthetic_appmanifest() {
    let tmp = TempDir::new().unwrap();
    let sandbox_root = tmp.path().join("mock-steam");

    let install = create_mock_game_dir(&sandbox_root).expect("should create mock sandbox");

    assert!(sandbox_root
        .join("steamapps/appmanifest_2116120.acf")
        .is_file());
    assert!(install.mods_dir.is_dir());
    assert!(install.logic_mods_dir.is_dir());
    assert!(install.ue4ss_dir.is_dir());
    assert_eq!(
        install.steam_build_id.as_deref(),
        Some(DEFAULT_MOCK_BUILD_ID)
    );
}

#[test]
fn macos_platform_discovers_and_resolves_mock_sandbox_round_trip() {
    let tmp = TempDir::new().unwrap();
    let platform = MacOsPlatform::new(tmp.path().join("mock-steam"));

    let discovered = platform
        .discover_game()
        .expect("should discover mock game install");
    let resolved = platform
        .resolve_game_install(&discovered.game_root)
        .expect("should resolve game install from root");
    let build_id = platform
        .read_steam_build_id(&discovered.game_root)
        .expect("should read synthetic buildid");

    assert_eq!(discovered, resolved);
    assert_eq!(build_id.as_deref(), Some(DEFAULT_MOCK_BUILD_ID));
}

#[test]
fn seed_dev_sandbox_places_pak_mods_directly_in_content_paks_and_keeps_quarantine_demo_in_mods_dir() {
    let tmp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("mock-steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let manifest = seed_dev_sandbox(&install, &layout).unwrap();
    assert!(install.paks_dir.join("SecureContainers_P.pak").is_file());
    assert!(install.paks_dir.join("SafehouseOverhaul_P.pak").is_file());
    assert!(install.paks_dir.join("ArmorPlates_P.pak").is_file());
    assert!(install.paks_dir.join("HungerAndThirst_P.pak").is_file());
    // Unmanaged demo file stays in ~mods/ so Quarantine remains demonstrable
    assert!(install.mods_dir.join("OldPersonalReshade_P.pak").is_file());

    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert!(ledger.contains_rel_path("Content/Paks/HungerAndThirst_P.pak"));

    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();
    assert_eq!(scan.detected_mods.len(), 4);
    assert!(scan
        .remaining_unmanaged_files
        .contains(&"Content/Paks/~mods/OldPersonalReshade_P.pak".to_string()));
    assert!(!scan
        .remaining_unmanaged_files
        .iter()
        .any(|p| p.starts_with("Content/Paks/") && !p.starts_with("Content/Paks/~mods/")));
}
