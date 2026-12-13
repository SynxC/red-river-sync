use std::path::PathBuf;
use std::sync::Mutex;

use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::diff::{
    BuildMismatch, ConfigDrift, ConfigDriftReason, MissingMod, OutdatedMod, SyncReport,
    Ue4ssStatus,
};
use red_river_sync_lib::launch::{
    evaluate_launch_preflight, incursion_red_river_launch_url, launch_game_with_platform,
    steam_launch_url, LaunchWarningKind,
};
use red_river_sync_lib::platform::macos::MacOsPlatform;
use red_river_sync_lib::platform::{
    GameInstall, GamePlatform, PlatformError, INCURSION_RED_RIVER_APP_ID,
};

fn clean_sync_report() -> SyncReport {
    SyncReport {
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "1.2.0".to_string(),
        vanilla_mode: false,
        missing_mods: Vec::new(),
        outdated_mods: Vec::new(),
        synced_mod_ids: vec!["tactical-optics".to_string()],
        locally_disabled_required_mods: Vec::new(),
        locally_disabled_optional_mods: Vec::new(),
        disabled_mods_to_clean: Vec::new(),
        config_drifts: Vec::new(),
        merge_required: false,
        build_mismatch: None,
        ue4ss_status: Ue4ssStatus::Synced {
            version: "3.0.1".to_string(),
            sha256: "1".repeat(64),
        },
        ue4ss_compatibility: Default::default(),
        is_clean: true,
    }
}

struct RecordingPlatform {
    launched_urls: Mutex<Vec<String>>,
    simulated: bool,
}

impl RecordingPlatform {
    fn new(simulated: bool) -> Self {
        Self {
            launched_urls: Mutex::new(Vec::new()),
            simulated,
        }
    }

    fn recorded_urls(&self) -> Vec<String> {
        self.launched_urls.lock().unwrap().clone()
    }
}

impl GamePlatform for RecordingPlatform {
    fn discover_game(&self) -> Result<GameInstall, PlatformError> {
        Err(PlatformError::GameNotFound("unused in launch test".into()))
    }

    fn launch_steam_url(&self, url: &str) -> Result<bool, PlatformError> {
        self.launched_urls.lock().unwrap().push(url.to_string());
        Ok(self.simulated)
    }
}

#[test]
fn formats_incursion_red_river_steam_url() {
    assert_eq!(INCURSION_RED_RIVER_APP_ID, 2116120);
    assert_eq!(steam_launch_url(2116120), "steam://rungameid/2116120");
    assert_eq!(
        incursion_red_river_launch_url(),
        "steam://rungameid/2116120"
    );
}

#[test]
fn preflight_is_clean_when_no_squad_pack_loaded() {
    let report = evaluate_launch_preflight(None, false);
    assert!(report.can_launch_cleanly);
    assert!(!report.vanilla_mode);
    assert_eq!(report.launch_url, "steam://rungameid/2116120");
    assert!(report.warnings.is_empty());
}

#[test]
fn preflight_is_clean_when_sync_report_is_clean() {
    let sync = clean_sync_report();
    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(report.can_launch_cleanly);
    assert!(!report.vanilla_mode);
    assert!(report.warnings.is_empty());
}

#[test]
fn preflight_is_clean_when_vanilla_mode_is_active_even_with_unsynced_report() {
    let mut dirty = clean_sync_report();
    dirty.is_clean = false;
    dirty.merge_required = true;
    dirty.missing_mods.push(MissingMod {
        mod_id: "better-ai".to_string(),
        name: "Better AI".to_string(),
        expected_version: "2.0.0".to_string(),
        expected_sha256: "a".repeat(64),
    });
    dirty.build_mismatch = Some(BuildMismatch {
        installed_build_id: Some("16500001".to_string()),
        tested_build_id: "16500000".to_string(),
    });

    let report = evaluate_launch_preflight(Some(&dirty), true);
    assert!(report.can_launch_cleanly);
    assert!(report.vanilla_mode);
    assert!(report.warnings.is_empty());
}

#[test]
fn preflight_is_clean_when_sync_report_marks_vanilla_mode() {
    let mut sync = clean_sync_report();
    sync.vanilla_mode = true;
    sync.is_clean = false;
    sync.merge_required = true;

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(report.can_launch_cleanly);
    assert!(report.vanilla_mode);
    assert!(report.warnings.is_empty());
}

#[test]
fn preflight_warns_on_missing_mods() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.missing_mods.push(MissingMod {
        mod_id: "better-ai".to_string(),
        name: "Better AI".to_string(),
        expected_version: "2.0.0".to_string(),
        expected_sha256: "a".repeat(64),
    });

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, LaunchWarningKind::MissingMods);
    assert!(report.warnings[0].detail.contains("Better AI"));
}

#[test]
fn preflight_warns_on_outdated_mods() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.outdated_mods.push(OutdatedMod {
        mod_id: "tactical-optics".to_string(),
        name: "Tactical Optics".to_string(),
        installed_version: Some("1.0.0".to_string()),
        expected_version: "1.1.0".to_string(),
        installed_sha256: Some("b".repeat(64)),
        expected_sha256: "c".repeat(64),
    });

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, LaunchWarningKind::OutdatedMods);
    assert!(report.warnings[0].detail.contains("Tactical Optics"));
}

#[test]
fn preflight_warns_on_config_drift() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.config_drifts.push(ConfigDrift {
        mod_id: "better-ai".to_string(),
        repo_path: "configs/ai.ini".to_string(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/BetterAI/config.ini".to_string(),
        policy: ConfigPolicy::AlwaysSync,
        reason: ConfigDriftReason::HashMismatch,
        expected_sha256: "d".repeat(64),
        actual_sha256: Some("e".repeat(64)),
    });

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, LaunchWarningKind::ConfigDrift);
    assert!(report.warnings[0]
        .detail
        .contains("Binaries/Win64/ue4ss/Mods/BetterAI/config.ini"));
}

#[test]
fn preflight_warns_on_stale_merge_fingerprint() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.merge_required = true;

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, LaunchWarningKind::MergeRequired);
    assert!(report.warnings[0].detail.contains("IRR Mod Merger"));
}

#[test]
fn preflight_warns_on_steam_build_mismatch() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.build_mismatch = Some(BuildMismatch {
        installed_build_id: Some("16500999".to_string()),
        tested_build_id: "16500000".to_string(),
    });

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, LaunchWarningKind::BuildMismatch);
    assert!(report.warnings[0].detail.contains("16500999"));
    assert!(report.warnings[0].detail.contains("16500000"));
}

#[test]
fn preflight_aggregates_all_warning_categories() {
    let sync = SyncReport {
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "1.2.0".to_string(),
        vanilla_mode: false,
        missing_mods: vec![MissingMod {
            mod_id: "mod-a".to_string(),
            name: "Mod A".to_string(),
            expected_version: "1.0.0".to_string(),
            expected_sha256: "a".repeat(64),
        }],
        outdated_mods: vec![OutdatedMod {
            mod_id: "mod-b".to_string(),
            name: "Mod B".to_string(),
            installed_version: Some("1.0.0".to_string()),
            expected_version: "2.0.0".to_string(),
            installed_sha256: Some("b".repeat(64)),
            expected_sha256: "c".repeat(64),
        }],
        synced_mod_ids: Vec::new(),
        locally_disabled_required_mods: vec!["tactical-ai".to_string()],
        locally_disabled_optional_mods: Vec::new(),
        disabled_mods_to_clean: Vec::new(),
        config_drifts: vec![ConfigDrift {
            mod_id: "mod-a".to_string(),
            repo_path: "configs/a.ini".to_string(),
            target_rel_path: "Content/Paks/a.ini".to_string(),
            policy: ConfigPolicy::AlwaysSync,
            reason: ConfigDriftReason::Missing,
            expected_sha256: "d".repeat(64),
            actual_sha256: None,
        }],
        merge_required: true,
        build_mismatch: Some(BuildMismatch {
            installed_build_id: None,
            tested_build_id: "16500000".to_string(),
        }),
        ue4ss_status: Ue4ssStatus::Synced {
            version: "3.0.1".to_string(),
            sha256: "1".repeat(64),
        },
        ue4ss_compatibility: Default::default(),
        is_clean: false,
    };

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    let kinds: Vec<LaunchWarningKind> = report.warnings.iter().map(|w| w.kind).collect();
    assert_eq!(
        kinds,
        vec![
            LaunchWarningKind::MissingMods,
            LaunchWarningKind::OutdatedMods,
            LaunchWarningKind::RequiredModsDisabled,
            LaunchWarningKind::ConfigDrift,
            LaunchWarningKind::MergeRequired,
            LaunchWarningKind::BuildMismatch,
        ]
    );
}

#[test]
fn preflight_warns_when_ue4ss_is_missing_or_outdated() {
    let mut missing_sync = clean_sync_report();
    missing_sync.is_clean = false;
    missing_sync.ue4ss_status = Ue4ssStatus::Missing {
        expected_version: "3.0.1".to_string(),
        expected_sha256: "a".repeat(64),
    };

    let missing_report = evaluate_launch_preflight(Some(&missing_sync), false);
    assert!(!missing_report.can_launch_cleanly);
    assert_eq!(missing_report.warnings.len(), 1);
    assert_eq!(missing_report.warnings[0].kind, LaunchWarningKind::Ue4ssMissing);
    assert!(missing_report.warnings[0].detail.contains("3.0.1"));

    let mut outdated_sync = clean_sync_report();
    outdated_sync.is_clean = false;
    outdated_sync.ue4ss_status = Ue4ssStatus::Outdated {
        installed_version: "2.5.2".to_string(),
        expected_version: "3.0.1".to_string(),
        installed_sha256: "b".repeat(64),
        expected_sha256: "a".repeat(64),
    };

    let outdated_report = evaluate_launch_preflight(Some(&outdated_sync), false);
    assert!(!outdated_report.can_launch_cleanly);
    assert_eq!(outdated_report.warnings.len(), 1);
    assert_eq!(outdated_report.warnings[0].kind, LaunchWarningKind::Ue4ssOutdated);
    assert!(outdated_report.warnings[0].detail.contains("2.5.2"));
    assert!(outdated_report.warnings[0].detail.contains("3.0.1"));
}

#[test]
fn launch_game_with_platform_dispatches_steam_rungameid_url() {
    let platform = RecordingPlatform::new(false);
    let result = launch_game_with_platform(&platform).expect("launch should succeed");

    assert_eq!(result.launch_url, "steam://rungameid/2116120");
    assert!(!result.simulated);
    assert_eq!(
        platform.recorded_urls(),
        vec!["steam://rungameid/2116120".to_string()]
    );
}

#[test]
fn macos_platform_launch_is_mock_safe() {
    let platform = MacOsPlatform::new(PathBuf::from("/tmp/red-river-sync-unused"));
    let result = launch_game_with_platform(&platform).expect("mock launch should succeed");

    assert_eq!(result.launch_url, "steam://rungameid/2116120");
    assert!(result.simulated);
}

#[test]
fn preflight_warns_when_required_mods_are_disabled_locally() {
    let mut sync = clean_sync_report();
    sync.is_clean = false;
    sync.locally_disabled_required_mods = vec!["secure-containers".to_string()];

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(!report.can_launch_cleanly);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(
        report.warnings[0].kind,
        LaunchWarningKind::RequiredModsDisabled
    );
    assert!(report.warnings[0].detail.contains("secure-containers"));
}

#[test]
fn preflight_has_no_warning_when_only_optional_mods_are_disabled_locally() {
    let mut sync = clean_sync_report();
    sync.locally_disabled_optional_mods = vec!["client-reshade".to_string()];
    sync.is_clean = true;

    let report = evaluate_launch_preflight(Some(&sync), false);
    assert!(report.can_launch_cleanly);
    assert!(report.warnings.is_empty());
}
