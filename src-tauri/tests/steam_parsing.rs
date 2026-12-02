use std::path::PathBuf;

use red_river_sync_lib::platform::steam::{parse_app_manifest, parse_library_folders, AppManifest};

#[test]
fn parses_multiple_steam_libraries_and_unescapes_windows_backslashes() {
    let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"123456"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		"Games"
		"apps"
		{
			"2116120"		"987654321"
		}
	}
}
"#;

    let libraries = parse_library_folders(vdf).expect("should parse valid libraryfolders.vdf");

    assert_eq!(
        libraries,
        vec![
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"D:\SteamLibrary"),
        ]
    );
}

#[test]
fn parses_app_manifest_extracting_app_id_install_dir_and_build_id() {
    let acf = r#"
"AppState"
{
	"appid"		"2116120"
	"Universe"		"1"
	"name"		"Incursion Red River"
	"StateFlags"		"4"
	"installdir"		"Incursion Red River"
	"buildid"		"16482910"
	"MountedDepots"
	{
		"2116121"		"5555555555555555555"
	}
}
"#;

    let manifest = parse_app_manifest(acf).expect("should parse valid appmanifest.acf");

    assert_eq!(
        manifest,
        AppManifest {
            app_id: 2116120,
            install_dir: "Incursion Red River".to_string(),
            build_id: "16482910".to_string(),
        }
    );
}

#[test]
fn rejects_app_manifest_missing_build_id_or_malformed_vdf() {
    let missing_build_id = r#"
"AppState"
{
	"appid"		"2116120"
	"installdir"		"Incursion Red River"
}
"#;
    assert!(parse_app_manifest(missing_build_id).is_err());

    let malformed_vdf = r#""libraryfolders" { "0" { "path" "unterminated }"#;
    assert!(parse_library_folders(malformed_vdf).is_err());
}
