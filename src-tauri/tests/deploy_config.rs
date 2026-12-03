use std::fs;
use std::path::Path;

use red_river_sync_lib::deploy::{
    deploy_synced_config, ConfigDeployOutcome, ConfigPolicy, DeployError,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use tempfile::TempDir;

#[test]
fn always_sync_writes_new_config_and_backs_up_existing_file_before_overwrite() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let repo_configs = temp.path().join("squad-pack/configs");
    fs::create_dir_all(&repo_configs).unwrap();
    let source_v1 = repo_configs.join("UE4SS-settings-v1.ini");
    fs::write(&source_v1, b"[General]\nConsoleEnabled = 0\n").unwrap();

    let target_rel = Path::new("Binaries/Win64/ue4ss/UE4SS-settings.ini");

    // Initial write when absent
    let first = deploy_synced_config(
        &install,
        &layout,
        &source_v1,
        target_rel,
        ConfigPolicy::AlwaysSync,
        "ue4ss",
        &mut ledger,
    )
    .unwrap();
    assert_eq!(first, ConfigDeployOutcome::Written);
    let target_abs = install.project_dir.join(target_rel);
    assert_eq!(
        fs::read(&target_abs).unwrap(),
        b"[General]\nConsoleEnabled = 0\n"
    );
    assert!(ledger.contains_rel_path(target_rel));
    assert!(!layout.config_backups_dir().exists());

    // Local edit followed by always_sync overwrite -> timestamped backup created
    fs::write(&target_abs, b"[General]\nConsoleEnabled = 1\n").unwrap();
    let source_v2 = repo_configs.join("UE4SS-settings-v2.ini");
    fs::write(&source_v2, b"[General]\nConsoleEnabled = 0\nMaxMemory = 4096\n").unwrap();

    let second = deploy_synced_config(
        &install,
        &layout,
        &source_v2,
        target_rel,
        ConfigPolicy::AlwaysSync,
        "ue4ss",
        &mut ledger,
    )
    .unwrap();

    let backup_path = match second {
        ConfigDeployOutcome::Overwritten { backup_path } => backup_path,
        other => panic!("expected Overwritten, got {other:?}"),
    };
    assert!(backup_path.starts_with(layout.config_backups_dir()));
    assert_eq!(
        fs::read(&backup_path).unwrap(),
        b"[General]\nConsoleEnabled = 1\n"
    );
    assert_eq!(
        fs::read(&target_abs).unwrap(),
        b"[General]\nConsoleEnabled = 0\nMaxMemory = 4096\n"
    );

    // Re-deploying identical content is a no-op with no extra backup
    let third = deploy_synced_config(
        &install,
        &layout,
        &source_v2,
        target_rel,
        ConfigPolicy::AlwaysSync,
        "ue4ss",
        &mut ledger,
    )
    .unwrap();
    assert_eq!(third, ConfigDeployOutcome::Unchanged);
}

#[test]
fn seed_once_writes_only_when_target_is_absent() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let repo_configs = temp.path().join("squad-pack/configs");
    fs::create_dir_all(&repo_configs).unwrap();
    let seed_src = repo_configs.join("hud-defaults.json");
    fs::write(&seed_src, br#"{"scale": 1.0}"#).unwrap();

    let target_rel = Path::new("Binaries/Win64/ue4ss/Mods/TacticalHud/config.json");
    let target_abs = install.project_dir.join(target_rel);

    let first = deploy_synced_config(
        &install,
        &layout,
        &seed_src,
        target_rel,
        ConfigPolicy::SeedOnce,
        "tactical-hud",
        &mut ledger,
    )
    .unwrap();
    assert_eq!(first, ConfigDeployOutcome::Written);
    assert_eq!(fs::read(&target_abs).unwrap(), br#"{"scale": 1.0}"#);
    assert!(ledger.contains_rel_path(target_rel));

    // User customizes their local file
    fs::write(&target_abs, br#"{"scale": 1.25}"#).unwrap();

    // Subsequent seed_once sync must preserve local customization
    let second = deploy_synced_config(
        &install,
        &layout,
        &seed_src,
        target_rel,
        ConfigPolicy::SeedOnce,
        "tactical-hud",
        &mut ledger,
    )
    .unwrap();
    assert_eq!(second, ConfigDeployOutcome::SkippedExisting);
    assert_eq!(fs::read(&target_abs).unwrap(), br#"{"scale": 1.25}"#);
    assert!(!layout.config_backups_dir().exists());
}

#[test]
fn rejects_unsafe_config_target_path() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let mut ledger = DeploymentLedger::default();

    let src = temp.path().join("config.ini");
    fs::write(&src, b"key=value").unwrap();

    let err = deploy_synced_config(
        &install,
        &layout,
        &src,
        Path::new("../escape.ini"),
        ConfigPolicy::AlwaysSync,
        "ue4ss",
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, DeployError::UnsafePath(_)));
}
