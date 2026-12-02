use tempfile::TempDir;

use red_river_sync_lib::platform::macos::{
    create_mock_game_dir, MacOsPlatform, DEFAULT_MOCK_BUILD_ID,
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
