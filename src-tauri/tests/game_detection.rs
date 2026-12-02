use std::fs;
use tempfile::TempDir;

use red_river_sync_lib::platform::steam::{
    detect_game_install_in_libraries, detect_project_subfolder,
};
use red_river_sync_lib::platform::{GameInstall, PlatformError, INCURSION_RED_RIVER_APP_ID};

#[test]
fn detects_test_c_project_subfolder() {
    let tmp = TempDir::new().unwrap();
    let game_root = tmp.path().join("Incursion Red River");
    fs::create_dir_all(game_root.join("Test_C/Content/Paks")).unwrap();

    let detected = detect_project_subfolder(&game_root).expect("should detect Test_C");

    assert_eq!(detected, game_root.join("Test_C"));
}

#[test]
fn detects_incursion_red_river_project_subfolder() {
    let tmp = TempDir::new().unwrap();
    let game_root = tmp.path().join("Incursion Red River");
    fs::create_dir_all(game_root.join("IncursionRedRiver/Content/Paks")).unwrap();

    let detected =
        detect_project_subfolder(&game_root).expect("should detect IncursionRedRiver");

    assert_eq!(detected, game_root.join("IncursionRedRiver"));
}

#[test]
fn errors_when_no_known_project_subfolder_exists() {
    let tmp = TempDir::new().unwrap();
    let game_root = tmp.path().join("Incursion Red River");
    fs::create_dir_all(game_root.join("Engine/Binaries")).unwrap();

    let err = detect_project_subfolder(&game_root).unwrap_err();
    assert!(matches!(err, PlatformError::ProjectSubfolderNotFound(_)));
}

#[test]
fn detects_game_install_across_multiple_steam_libraries() {
    let tmp = TempDir::new().unwrap();
    let lib_primary = tmp.path().join("SteamPrimary");
    let lib_secondary = tmp.path().join("SteamSecondary");

    fs::create_dir_all(lib_primary.join("steamapps/common")).unwrap();
    fs::create_dir_all(
        lib_secondary.join("steamapps/common/Incursion Red River/Test_C/Content/Paks"),
    )
    .unwrap();
    fs::write(
        lib_secondary.join("steamapps/appmanifest_2116120.acf"),
        r#"
"AppState"
{
	"appid"		"2116120"
	"installdir"		"Incursion Red River"
	"buildid"		"17104200"
}
"#,
    )
    .unwrap();

    let install = detect_game_install_in_libraries(
        &[lib_primary, lib_secondary.clone()],
        INCURSION_RED_RIVER_APP_ID,
    )
    .expect("should locate game in secondary library");

    let expected_root = lib_secondary.join("steamapps/common/Incursion Red River");
    let expected_project = expected_root.join("Test_C");
    assert_eq!(
        install,
        GameInstall {
            game_root: expected_root,
            project_dir: expected_project.clone(),
            paks_dir: expected_project.join("Content/Paks"),
            mods_dir: expected_project.join("Content/Paks/~mods"),
            logic_mods_dir: expected_project.join("Content/Paks/LogicMods"),
            ue4ss_dir: expected_project.join("Binaries/Win64/ue4ss"),
            steam_build_id: Some("17104200".to_string()),
        }
    );
}

#[test]
fn returns_game_not_found_when_app_manifest_absent_in_all_libraries() {
    let tmp = TempDir::new().unwrap();
    let empty_lib = tmp.path().join("EmptySteam");
    fs::create_dir_all(empty_lib.join("steamapps")).unwrap();

    let err = detect_game_install_in_libraries(&[empty_lib], INCURSION_RED_RIVER_APP_ID)
        .unwrap_err();
    assert!(matches!(err, PlatformError::GameNotFound(_)));
}
