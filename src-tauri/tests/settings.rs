use std::fs;

use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::nxm_registry::{NxmHandlerSnapshot, NxmRegistrationState};
use red_river_sync_lib::settings::{AppSettings, SettingsError, SETTINGS_SCHEMA_VERSION};
use tempfile::TempDir;

#[test]
fn load_returns_defaults_when_settings_file_is_missing() {
    let tmp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(tmp.path());

    let settings = AppSettings::load(&layout.settings_path()).unwrap();
    assert_eq!(settings.schema_version, SETTINGS_SCHEMA_VERSION);
    assert_eq!(settings.game_path_override, None);
    assert_eq!(settings.nexus_api_key, None);
    assert_eq!(settings.squad_pack_url, None);
    assert_eq!(settings.github_pat, None);
    assert_eq!(settings.irr_mod_merger_path, None);
    assert_eq!(settings.downloads_dir_override, None);
    assert!(!settings.curator_mode);
    assert!(!settings.nxm_registration.enabled);
    assert_eq!(settings.nxm_registration.previous_handler, None);
}

#[test]
fn save_atomic_round_trips_all_fields_and_leaves_no_temp_files() {
    let tmp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("nested"));
    let settings_path = layout.settings_path();

    let original = AppSettings {
        schema_version: SETTINGS_SCHEMA_VERSION,
        game_path_override: Some("C:/Games/Incursion Red River".to_string()),
        nexus_api_key: Some("nexus-secret-key".to_string()),
        squad_pack_url: Some("https://github.com/squad/irr-pack".to_string()),
        github_pat: Some("ghp_example_pat".to_string()),
        irr_mod_merger_path: Some("C:/Tools/irr-mod-merger.exe".to_string()),
        downloads_dir_override: Some("D:/BrowserDownloads".to_string()),
        curator_mode: true,
        nxm_registration: NxmRegistrationState {
            enabled: true,
            previous_handler: Some(NxmHandlerSnapshot {
                default_description: Some("URL:NXM Protocol".to_string()),
                url_protocol: Some(String::new()),
                command: r#""C:\Program Files\Vortex\Vortex.exe" -d "%1""#.to_string(),
            }),
        },
    };

    original.save_atomic(&settings_path).unwrap();

    let loaded = AppSettings::load(&settings_path).unwrap();
    assert_eq!(loaded, original);

    let entries: Vec<String> = fs::read_dir(layout.root())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["settings.json"]);
}

#[test]
fn save_atomic_overwrites_existing_settings_cleanly() {
    let tmp = TempDir::new().unwrap();
    let settings_path = AppDataLayout::new(tmp.path()).settings_path();

    let mut settings = AppSettings::default();
    settings.curator_mode = true;
    settings.squad_pack_url = Some("https://github.com/squad/old".to_string());
    settings.save_atomic(&settings_path).unwrap();

    settings.curator_mode = false;
    settings.squad_pack_url = Some("https://github.com/squad/new".to_string());
    settings.save_atomic(&settings_path).unwrap();

    let loaded = AppSettings::load(&settings_path).unwrap();
    assert!(!loaded.curator_mode);
    assert_eq!(
        loaded.squad_pack_url.as_deref(),
        Some("https://github.com/squad/new")
    );
}

#[test]
fn load_fills_missing_optional_fields_with_defaults() {
    let tmp = TempDir::new().unwrap();
    let settings_path = AppDataLayout::new(tmp.path()).settings_path();
    fs::write(&settings_path, r#"{"curator_mode": true}"#).unwrap();

    let loaded = AppSettings::load(&settings_path).unwrap();
    assert_eq!(loaded.schema_version, SETTINGS_SCHEMA_VERSION);
    assert!(loaded.curator_mode);
    assert_eq!(loaded.game_path_override, None);
    assert_eq!(loaded.downloads_dir_override, None);
    assert!(!loaded.nxm_registration.enabled);
}

#[test]
fn normalized_trims_and_clears_blank_downloads_dir_override() {
    let mut settings = AppSettings::default();
    settings.downloads_dir_override = Some("   ".to_string());
    assert_eq!(settings.normalized().downloads_dir_override, None);

    let mut settings2 = AppSettings::default();
    settings2.downloads_dir_override = Some("  /tmp/my-downloads  ".to_string());
    assert_eq!(
        settings2.normalized().downloads_dir_override.as_deref(),
        Some("/tmp/my-downloads")
    );
}

#[test]
fn load_returns_parse_error_on_corrupt_json() {
    let tmp = TempDir::new().unwrap();
    let settings_path = AppDataLayout::new(tmp.path()).settings_path();
    fs::write(&settings_path, "{ not valid json").unwrap();

    let err = AppSettings::load(&settings_path).unwrap_err();
    assert!(matches!(err, SettingsError::Parse(_)));
}
