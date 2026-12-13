use std::fs::{self, OpenOptions};
use std::path::Path;
use std::time::{Duration, SystemTime};

use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::diff::diff_against_game_install;
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest, SyncedConfig, Ue4ssSpec,
    MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::merger::{
    compute_merge_fingerprint, detect_dotnet_8_in_dir, parse_dotnet_list_runtimes,
    run_irr_mod_merger, DotnetDetectionSource, DotnetDetector, DotnetRuntimeStatus, MergerError,
    MergerProcessExit, MergerProcessRunner, MergerRunRequest, MockDotnetDetector, MockMergerRunner,
    IRR_MOD_MERGER_MOD_ID,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use red_river_sync_lib::vanilla::{disable_vanilla_mode, enable_vanilla_mode};
use tempfile::tempdir;

fn hex_hash(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn backdate_file(path: &Path, seconds_ago: u64) {
    let old_time = SystemTime::now() - Duration::from_secs(seconds_ago);
    OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old_time)
        .unwrap();
}

fn sample_mod(id: &str, version: &str, hash_char: char, enabled: bool, requires_merge: bool) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: format!("Mod {id}"),
        author: "Squad".into(),
        version: version.into(),
        enabled,
        optional: false,
        load_order: 10,
        requires_merge,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 100,
            file_id: 200,
        },
        sha256: hex_hash(hash_char),
        install_rules: vec![],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

fn sample_manifest(merger_required: bool, mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad Pack".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "16500000".into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://example.invalid/ue4ss.zip".into(),
            },
            sha256: hex_hash('u'),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: merger_required,
            nexus_mod_id: 160,
            nexus_file_id: 500,
            version: "1.2.0".into(),
        },
        mods,
    }
}

#[test]
fn merge_fingerprint_is_none_when_no_active_merge_inputs_and_merger_not_required() {
    let manifest = sample_manifest(
        false,
        vec![
            sample_mod("pak-only", "1.0.0", 'a', true, false),
            sample_mod("disabled-merge", "1.0.0", 'b', false, true),
        ],
    );

    assert_eq!(compute_merge_fingerprint(&manifest), None);
}

#[test]
fn merge_fingerprint_is_some_when_merger_is_explicitly_required_even_without_merge_mods() {
    let manifest = sample_manifest(
        true,
        vec![sample_mod("pak-only", "1.0.0", 'a', true, false)],
    );

    let fp = compute_merge_fingerprint(&manifest).expect("expected fingerprint when merger required");
    assert_eq!(fp.len(), 64);
    assert!(fp.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
}

#[test]
fn merge_fingerprint_is_deterministic_regardless_of_mod_or_config_order() {
    let mut mod_a = sample_mod("vendor-alpha", "1.0.0", 'a', true, true);
    mod_a.configs = vec![
        SyncedConfig {
            repo_path: "configs/alpha_b.ini".into(),
            target_rel_path: "Content/Paks/alpha_b.ini".into(),
            policy: ConfigPolicy::AlwaysSync,
            sha256: hex_hash('1'),
        },
        SyncedConfig {
            repo_path: "configs/alpha_a.ini".into(),
            target_rel_path: "Content/Paks/alpha_a.ini".into(),
            policy: ConfigPolicy::SeedOnce,
            sha256: hex_hash('2'),
        },
    ];

    let mut mod_a_reordered = mod_a.clone();
    mod_a_reordered.configs.reverse();
    mod_a_reordered.sha256 = mod_a.sha256.to_ascii_uppercase();

    let mod_b = sample_mod("vendor-beta", "2.1.0", 'b', true, true);

    let m1 = sample_manifest(true, vec![mod_a, mod_b.clone()]);
    let m2 = sample_manifest(true, vec![mod_b, mod_a_reordered]);

    let fp1 = compute_merge_fingerprint(&m1).unwrap();
    let fp2 = compute_merge_fingerprint(&m2).unwrap();
    assert_eq!(fp1, fp2);
    assert_eq!(fp1.len(), 64);
}

#[test]
fn merge_fingerprint_invalidates_on_merge_input_changes_and_ignores_non_merge_mods() {
    let mut merge_mod = sample_mod("vendor-overhaul", "1.0.0", 'a', true, true);
    merge_mod.configs.push(SyncedConfig {
        repo_path: "configs/vendor.ini".into(),
        target_rel_path: "Content/Paks/vendor.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: hex_hash('c'),
    });
    let non_merge = sample_mod("hud-tweaks", "1.0.0", 'd', true, false);

    let baseline = sample_manifest(false, vec![merge_mod.clone(), non_merge.clone()]);
    let base_fp = compute_merge_fingerprint(&baseline).unwrap();

    // Non-merge mod version/hash/config changes must NOT change Merge Fingerprint.
    let mut non_merge_changed = non_merge.clone();
    non_merge_changed.version = "2.0.0".into();
    non_merge_changed.sha256 = hex_hash('e');
    non_merge_changed.configs.push(SyncedConfig {
        repo_path: "configs/hud.ini".into(),
        target_rel_path: "Content/Paks/hud.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: hex_hash('f'),
    });
    let with_non_merge_change = sample_manifest(
        false,
        vec![
            merge_mod.clone(),
            non_merge_changed,
            sample_mod("extra-non-merge", "1.0.0", '9', true, false),
        ],
    );
    assert_eq!(compute_merge_fingerprint(&with_non_merge_change).unwrap(), base_fp);

    // Changing Merge Input version invalidates fingerprint.
    let mut version_bump = merge_mod.clone();
    version_bump.version = "1.0.1".into();
    assert_ne!(
        compute_merge_fingerprint(&sample_manifest(false, vec![version_bump])).unwrap(),
        base_fp
    );

    // Changing Merge Input archive SHA-256 invalidates fingerprint.
    let mut hash_bump = merge_mod.clone();
    hash_bump.sha256 = hex_hash('9');
    assert_ne!(
        compute_merge_fingerprint(&sample_manifest(false, vec![hash_bump])).unwrap(),
        base_fp
    );

    // Changing Merge Input Synced Config hash invalidates fingerprint.
    let mut cfg_bump = merge_mod.clone();
    cfg_bump.configs[0].sha256 = hex_hash('8');
    assert_ne!(
        compute_merge_fingerprint(&sample_manifest(false, vec![cfg_bump])).unwrap(),
        base_fp
    );

    // Disabling the only Merge Input changes fingerprint to None (when irr_mod_merger.required is false).
    let mut disabled = merge_mod.clone();
    disabled.enabled = false;
    assert_eq!(
        compute_merge_fingerprint(&sample_manifest(false, vec![disabled])),
        None
    );

    // Adding a second active Merge Input invalidates fingerprint.
    let second_merge = sample_mod("loot-tables", "1.0.0", '7', true, true);
    assert_ne!(
        compute_merge_fingerprint(&sample_manifest(false, vec![merge_mod, second_merge])).unwrap(),
        base_fp
    );
}

#[test]
fn parses_dotnet_list_runtimes_for_dotnet_8_and_ignores_other_major_versions() {
    let output = "\
Microsoft.AspNetCore.App 8.0.10 [C:\\Program Files\\dotnet\\shared\\Microsoft.AspNetCore.App]
Microsoft.NETCore.App 6.0.35 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.NETCore.App 8.0.11 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.NETCore.App 8.0.4 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.NETCore.App 9.0.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.NETCore.App 80.0.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.WindowsDesktop.App 8.0.11 [C:\\Program Files\\dotnet\\shared\\Microsoft.WindowsDesktop.App]
";

    let status = parse_dotnet_list_runtimes(output);
    assert!(status.installed);
    assert_eq!(status.detected_versions, vec!["8.0.11", "8.0.4"]);
    assert_eq!(status.source, Some(DotnetDetectionSource::DotnetCli));

    let only_other_versions = "\
Microsoft.NETCore.App 6.0.35 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.NETCore.App 9.0.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]
Microsoft.AspNetCore.App 8.0.10 [C:\\Program Files\\dotnet\\shared\\Microsoft.AspNetCore.App]
";
    let missing = parse_dotnet_list_runtimes(only_other_versions);
    assert!(!missing.installed);
    assert!(missing.detected_versions.is_empty());
}

#[test]
fn detects_dotnet_8_from_standard_runtime_directory_and_handles_missing_dir() {
    let dir = tempdir().unwrap();
    let netcore_dir = dir.path().join("shared/Microsoft.NETCore.App");

    let missing = detect_dotnet_8_in_dir(&netcore_dir);
    assert!(!missing.installed);
    assert!(missing.detected_versions.is_empty());

    fs::create_dir_all(netcore_dir.join("6.0.35")).unwrap();
    fs::create_dir_all(netcore_dir.join("8.0.10")).unwrap();
    fs::create_dir_all(netcore_dir.join("9.0.0")).unwrap();
    fs::write(netcore_dir.join("8.0.99"), b"not a directory").unwrap();

    let found = detect_dotnet_8_in_dir(&netcore_dir);
    assert!(found.installed);
    assert_eq!(found.detected_versions, vec!["8.0.10"]);
    assert_eq!(found.source, Some(DotnetDetectionSource::RuntimeDir));
}

#[test]
fn mock_dotnet_detector_exercises_installed_and_missing_states() {
    let installed_detector = MockDotnetDetector::installed("8.0.10");
    assert_eq!(
        installed_detector.detect_dotnet_8().unwrap(),
        DotnetRuntimeStatus {
            installed: true,
            detected_versions: vec!["8.0.10".into()],
            source: Some(DotnetDetectionSource::Mock),
        }
    );

    let missing_detector = MockDotnetDetector::missing();
    assert_eq!(
        missing_detector.detect_dotnet_8().unwrap(),
        DotnetRuntimeStatus {
            installed: false,
            detected_versions: vec![],
            source: Some(DotnetDetectionSource::Mock),
        }
    );
}

struct StaticExitRunner {
    exit: MergerProcessExit,
}

impl MergerProcessRunner for StaticExitRunner {
    fn run(&self, _request: &MergerRunRequest) -> Result<MergerProcessExit, MergerError> {
        Ok(self.exit.clone())
    }
}

struct SameTimestampRewriteRunner {
    fixed_mtime: SystemTime,
    payload: Vec<u8>,
}

impl MergerProcessRunner for SameTimestampRewriteRunner {
    fn run(&self, request: &MergerRunRequest) -> Result<MergerProcessExit, MergerError> {
        let pak_path = request.paks_dir.join("pakchunk999-irrmm_P.pak");
        fs::write(&pak_path, &self.payload)?;
        OpenOptions::new()
            .write(true)
            .open(&pak_path)?
            .set_modified(self.fixed_mtime)?;
        Ok(MergerProcessExit {
            exit_code: Some(0),
            success: true,
        })
    }
}

#[test]
fn run_irr_mod_merger_rejects_execution_while_vanilla_mode_is_active() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let manifest = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger {
        vanilla_mode: true,
        ..DeploymentLedger::default()
    };

    let dotnet = MockDotnetDetector::installed("8.0.10");
    let runner = MockMergerRunner::default();
    let err = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &runner,
        &mut ledger,
    )
    .unwrap_err();

    assert!(matches!(err, MergerError::VanillaModeActive));
    assert!(!install.paks_dir.join("pakchunk999-irrmm_P.pak").exists());
    assert_eq!(ledger.merge_fingerprint, None);
}

#[test]
fn run_irr_mod_merger_rejects_execution_when_dotnet_8_is_missing() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let manifest = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger::default();

    let dotnet = MockDotnetDetector::missing();
    let runner = MockMergerRunner::default();
    let err = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &runner,
        &mut ledger,
    )
    .unwrap_err();

    assert!(matches!(err, MergerError::DotnetRuntimeMissing));
    assert!(!install.paks_dir.join("pakchunk999-irrmm_P.pak").exists());
    assert_eq!(ledger.merge_fingerprint, None);
}

#[test]
fn run_irr_mod_merger_executes_mock_runner_verifies_outputs_updates_ledger_and_satisfies_diff() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let merge_mod = sample_mod("vendor-overhaul", "1.2.0", 'a', true, true);
    let manifest = sample_manifest(true, vec![merge_mod.clone()]);

    let mut ledger = DeploymentLedger::default();
    ledger.record_mod("ue4ss", &manifest.ue4ss.version, &manifest.ue4ss.sha256);
    ledger.record_mod(&merge_mod.id, &merge_mod.version, &merge_mod.sha256);

    let expected_fp = compute_merge_fingerprint(&manifest).unwrap();

    let before =
        diff_against_game_install(&manifest, &ledger, &install, Some(&expected_fp)).unwrap();
    assert!(before.merge_required);
    assert!(!before.is_clean);

    let dotnet = MockDotnetDetector::installed("8.0.10");
    let runner = MockMergerRunner::with_ucas_utoc(true);
    let report = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &runner,
        &mut ledger,
    )
    .unwrap();

    assert_eq!(report.exit_code, Some(0));
    assert_eq!(report.merge_fingerprint.as_deref(), Some(expected_fp.as_str()));
    assert_eq!(
        report.output_files,
        vec![
            "Content/Paks/pakchunk999-irrmm_P.pak",
            "Content/Paks/pakchunk999-irrmm_P.ucas",
            "Content/Paks/pakchunk999-irrmm_P.utoc",
        ]
    );

    assert_eq!(
        ledger.merge_fingerprint.as_deref(),
        Some(expected_fp.as_str())
    );
    for rel in &report.output_files {
        let entry = ledger.files.get(rel).expect("merged output recorded in ledger");
        assert_eq!(entry.mod_id, IRR_MOD_MERGER_MOD_ID);
        assert_eq!(entry.source_path, None);
        let disk_path = install.project_dir.join(rel);
        assert!(disk_path.is_file());
        assert_eq!(entry.sha256, sha256_file(&disk_path).unwrap());
    }

    let after =
        diff_against_game_install(&manifest, &ledger, &install, Some(&expected_fp)).unwrap();
    assert!(!after.merge_required);
    assert!(after.is_clean);
}

#[test]
fn run_irr_mod_merger_fails_when_output_missing_stale_or_nonzero_exit() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let manifest = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger::default();
    let dotnet = MockDotnetDetector::installed("8.0.10");

    // 1. Non-zero exit code.
    let failing_runner = StaticExitRunner {
        exit: MergerProcessExit {
            exit_code: Some(1),
            success: false,
        },
    };
    let err = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &failing_runner,
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, MergerError::NonZeroExit { exit_code: Some(1) }));
    assert_eq!(ledger.merge_fingerprint, None);

    // 2. Exits 0 but never created pakchunk999-irrmm_P.pak.
    let noop_runner = StaticExitRunner {
        exit: MergerProcessExit {
            exit_code: Some(0),
            success: true,
        },
    };
    let err = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &noop_runner,
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, MergerError::OutputMissing(_)));
    assert_eq!(ledger.merge_fingerprint, None);

    // 3. Pre-existing pakchunk999-irrmm_P.pak is untouched (same mtime and same content).
    let pak_path = install.paks_dir.join("pakchunk999-irrmm_P.pak");
    fs::write(&pak_path, b"stale pak from yesterday").unwrap();
    backdate_file(&pak_path, 120);

    let err = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &noop_runner,
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, MergerError::OutputNotUpdated(_)));
    assert_eq!(ledger.merge_fingerprint, None);
    assert!(ledger.files.is_empty());
}

#[test]
fn run_irr_mod_merger_accepts_same_mtime_rerun_when_pak_content_changes() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let manifest = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger::default();
    let dotnet = MockDotnetDetector::installed("8.0.10");

    let pak_path = install.paks_dir.join("pakchunk999-irrmm_P.pak");
    let fixed_mtime = SystemTime::now() - Duration::from_secs(30);
    fs::write(&pak_path, b"old merged bytes").unwrap();
    OpenOptions::new()
        .write(true)
        .open(&pak_path)
        .unwrap()
        .set_modified(fixed_mtime)
        .unwrap();

    // Simulates a coarse-resolution filesystem where mtime stays identical but content changed.
    let runner = SameTimestampRewriteRunner {
        fixed_mtime,
        payload: b"newly merged bytes".to_vec(),
    };
    let report = run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &runner,
        &mut ledger,
    )
    .unwrap();

    assert_eq!(report.output_files, vec!["Content/Paks/pakchunk999-irrmm_P.pak"]);
    assert_eq!(ledger.merge_fingerprint, compute_merge_fingerprint(&manifest));
}

#[test]
fn run_irr_mod_merger_rerun_ignores_untouched_sidecars_and_updates_ledger() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(dir.path()).unwrap();
    let manifest_v1 = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger::default();
    let dotnet = MockDotnetDetector::installed("8.0.10");

    // First run with .pak + .ucas + .utoc.
    run_irr_mod_merger(
        &install,
        &manifest_v1,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &MockMergerRunner::with_ucas_utoc(true),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(ledger.files.len(), 3);

    // Backdate existing .pak, .ucas, and .utoc; second run only rewrites .pak (leaving sidecars untouched).
    backdate_file(&install.paks_dir.join("pakchunk999-irrmm_P.pak"), 60);
    backdate_file(&install.paks_dir.join("pakchunk999-irrmm_P.ucas"), 60);
    backdate_file(&install.paks_dir.join("pakchunk999-irrmm_P.utoc"), 60);

    let manifest_v2 = sample_manifest(true, vec![sample_mod("vendor", "1.1.0", 'b', true, true)]);
    let report = run_irr_mod_merger(
        &install,
        &manifest_v2,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &MockMergerRunner::with_ucas_utoc(false),
        &mut ledger,
    )
    .unwrap();

    assert_eq!(report.output_files, vec!["Content/Paks/pakchunk999-irrmm_P.pak"]);
    assert_eq!(ledger.files.len(), 1);
    assert!(ledger.contains_rel_path("Content/Paks/pakchunk999-irrmm_P.pak"));
    assert_eq!(
        ledger.merge_fingerprint,
        compute_merge_fingerprint(&manifest_v2)
    );
}

#[test]
fn merged_pak_files_round_trip_cleanly_through_vanilla_mode() {
    let dir = tempdir().unwrap();
    let install = create_mock_game_dir(&dir.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(dir.path().join("appdata"));
    let manifest = sample_manifest(true, vec![sample_mod("vendor", "1.0.0", 'a', true, true)]);
    let mut ledger = DeploymentLedger::default();
    let dotnet = MockDotnetDetector::installed("8.0.10");

    run_irr_mod_merger(
        &install,
        &manifest,
        Path::new("irr-mod-merger.exe"),
        &dotnet,
        &MockMergerRunner::with_ucas_utoc(true),
        &mut ledger,
    )
    .unwrap();

    let pak_path = install.paks_dir.join("pakchunk999-irrmm_P.pak");
    let original_bytes = fs::read(&pak_path).unwrap();

    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(ledger.vanilla_mode);
    assert!(!pak_path.exists());
    assert!(!install.paks_dir.join("pakchunk999-irrmm_P.ucas").exists());
    assert!(!install.paks_dir.join("pakchunk999-irrmm_P.utoc").exists());

    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!ledger.vanilla_mode);
    assert_eq!(fs::read(&pak_path).unwrap(), original_bytes);
    assert!(install.paks_dir.join("pakchunk999-irrmm_P.ucas").is_file());
    assert!(install.paks_dir.join("pakchunk999-irrmm_P.utoc").is_file());
}
