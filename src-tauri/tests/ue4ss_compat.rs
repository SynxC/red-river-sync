use std::collections::BTreeMap;
use std::fs;

use red_river_sync_lib::curator::{export_squad_pack, ExportSquadPackRequest};
use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::diff::{compute_sync_report, LocalSyncState};
use red_river_sync_lib::launch::{evaluate_launch_preflight, LaunchWarningKind};
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ManifestError, ModEntry, ModSource,
    SquadPackManifest, SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::ue4ss_compat::{
    evaluate_ue4ss_compatibility, Ue4ssCompatibilityStatus,
};
use tempfile::TempDir;

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HASH_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

fn make_manifest(ue4ss_version: &str, mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "1.5.0".to_string(),
        tested_steam_build_id: "16543210".to_string(),
        ue4ss: Ue4ssSpec {
            version: ue4ss_version.to_string(),
            source: ModSource::Direct {
                url: "https://github.com/UE4SS-RE/RE-UE4SS/releases/download/v3.0.1/UE4SS.zip"
                    .to_string(),
            },
            sha256: HASH_A.to_string(),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 0,
            nexus_file_id: 0,
            version: String::new(),
        },
        mods,
    }
}

fn make_mod(
    id: &str,
    name: &str,
    enabled: bool,
    targets: &[InstallTarget],
    ue4ss_requirement: Option<&str>,
) -> ModEntry {
    ModEntry {
        id: id.to_string(),
        name: name.to_string(),
        author: "Curator".to_string(),
        version: "1.0.0".to_string(),
        enabled,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 42,
            file_id: 1001,
        },
        sha256: HASH_B.to_string(),
        install_rules: targets
            .iter()
            .map(|&to| InstallRule {
                from: ".".to_string(),
                to,
                enable_in_mods_txt: None,
            })
            .collect(),
        configs: Vec::new(),
        expected_files: Vec::new(),
        ue4ss_requirement: ue4ss_requirement.map(str::to_string),
    }
}

#[test]
fn table_driven_ue4ss_compatibility_evaluation() {
    struct Case {
        label: &'static str,
        ue4ss_version: &'static str,
        enabled: bool,
        targets: &'static [InstallTarget],
        requirement: Option<&'static str>,
        expected_present: bool,
        expected_status: Option<Ue4ssCompatibilityStatus>,
        expected_has_incompatible: bool,
        expected_has_warnings: bool,
    }

    let cases = [
        Case {
            label: "ue4ss_mods compatible with plain semver",
            ue4ss_version: "3.0.1",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: Some(">=3.0.0, <4.0.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Compatible),
            expected_has_incompatible: false,
            expected_has_warnings: false,
        },
        Case {
            label: "logic_mods compatible with leading v-prefixed version",
            ue4ss_version: "v3.0.1",
            enabled: true,
            targets: &[InstallTarget::LogicMods],
            requirement: Some(">=3.0.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Compatible),
            expected_has_incompatible: false,
            expected_has_warnings: false,
        },
        Case {
            label: "mixed paks_mods and ue4ss_mods is treated as UE4SS dependent",
            ue4ss_version: "V3.0.1",
            enabled: true,
            targets: &[InstallTarget::PaksMods, InstallTarget::Ue4ssMods],
            requirement: Some("^3.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Compatible),
            expected_has_incompatible: false,
            expected_has_warnings: false,
        },
        Case {
            label: "incompatible when pinned UE4SS is outside declared range",
            ue4ss_version: "v2.5.2",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: Some(">=3.0.0, <4.0.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Incompatible {
                requirement: ">=3.0.0, <4.0.0".to_string(),
                pinned_ue4ss: "v2.5.2".to_string(),
            }),
            expected_has_incompatible: true,
            expected_has_warnings: false,
        },
        Case {
            label: "undeclared when dependent mod omits ue4ss_requirement",
            ue4ss_version: "3.0.1",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: None,
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Undeclared),
            expected_has_incompatible: false,
            expected_has_warnings: true,
        },
        Case {
            label: "unknown_version when pinned UE4SS is experimental non-semver tag",
            ue4ss_version: "experimental-20260401-abc123",
            enabled: true,
            targets: &[InstallTarget::LogicMods],
            requirement: Some(">=3.0.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::UnknownVersion),
            expected_has_incompatible: false,
            expected_has_warnings: true,
        },
        Case {
            label: "unknown_version when pinned UE4SS is prerelease experimental tag",
            ue4ss_version: "v3.0.1-experimental.1",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: Some(">=3.0.0"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::UnknownVersion),
            expected_has_incompatible: false,
            expected_has_warnings: true,
        },
        Case {
            label: "undeclared takes precedence over non-semver UE4SS version",
            ue4ss_version: "experimental-nightly",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: None,
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::Undeclared),
            expected_has_incompatible: false,
            expected_has_warnings: true,
        },
        Case {
            label: "invalid_requirement reported by pure evaluator on unvalidated struct",
            ue4ss_version: "3.0.1",
            enabled: true,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: Some("not-a-semver-range"),
            expected_present: true,
            expected_status: Some(Ue4ssCompatibilityStatus::InvalidRequirement),
            expected_has_incompatible: false,
            expected_has_warnings: true,
        },
        Case {
            label: "pak-only mod is ignored even with incompatible requirement",
            ue4ss_version: "2.5.2",
            enabled: true,
            targets: &[InstallTarget::PaksMods],
            requirement: Some(">=3.0.0"),
            expected_present: false,
            expected_status: None,
            expected_has_incompatible: false,
            expected_has_warnings: false,
        },
        Case {
            label: "disabled dependent mod is ignored even when incompatible",
            ue4ss_version: "2.5.2",
            enabled: false,
            targets: &[InstallTarget::Ue4ssMods],
            requirement: Some(">=3.0.0"),
            expected_present: false,
            expected_status: None,
            expected_has_incompatible: false,
            expected_has_warnings: false,
        },
    ];

    for case in cases {
        let manifest = make_manifest(
            case.ue4ss_version,
            vec![make_mod(
                "test-mod",
                "Test Mod",
                case.enabled,
                case.targets,
                case.requirement,
            )],
        );

        let report = evaluate_ue4ss_compatibility(&manifest);
        assert_eq!(
            report.pinned_ue4ss_version, case.ue4ss_version,
            "case: {}",
            case.label
        );
        assert_eq!(
            report.has_incompatible, case.expected_has_incompatible,
            "case: {}",
            case.label
        );
        assert_eq!(
            report.has_warnings, case.expected_has_warnings,
            "case: {}",
            case.label
        );

        if case.expected_present {
            assert_eq!(report.entries.len(), 1, "case: {}", case.label);
            assert_eq!(
                report.entries[0].compatibility,
                case.expected_status.unwrap(),
                "case: {}",
                case.label
            );
            assert_eq!(
                report.entries[0].requirement.as_deref(),
                case.requirement,
                "case: {}",
                case.label
            );
        } else {
            assert!(report.entries.is_empty(), "case: {}", case.label);
        }
    }
}

#[test]
fn manifest_validation_accepts_optional_and_valid_ue4ss_requirements_and_rejects_invalid() {
    let valid_manifest = make_manifest(
        "v3.0.1",
        vec![
            make_mod(
                "lua-mod",
                "Lua Mod",
                true,
                &[InstallTarget::Ue4ssMods],
                Some(">=3.0.0, <4.0.0"),
            ),
            make_mod(
                "undeclared-mod",
                "Undeclared Mod",
                true,
                &[InstallTarget::LogicMods],
                None,
            ),
        ],
    );
    let json = serde_json::to_string(&valid_manifest).unwrap();
    let parsed = SquadPackManifest::parse_and_validate(&json).unwrap();
    assert_eq!(parsed.schema_version, MANIFEST_SCHEMA_VERSION);
    assert_eq!(
        parsed.mods[0].ue4ss_requirement.as_deref(),
        Some(">=3.0.0, <4.0.0")
    );
    assert_eq!(parsed.mods[1].ue4ss_requirement, None);

    for bad_req in ["", "   ", "not-a-range", ">=3.0.0 <4.0.0", "==="] {
        let bad_manifest = make_manifest(
            "3.0.1",
            vec![make_mod(
                "bad-mod",
                "Bad Mod",
                false,
                &[InstallTarget::PaksMods],
                Some(bad_req),
            )],
        );
        let bad_json = serde_json::to_string(&bad_manifest).unwrap();
        let err = SquadPackManifest::parse_and_validate(&bad_json)
            .expect_err(&format!("expected validation error for '{bad_req}'"));
        assert!(
            matches!(err, ManifestError::InvalidField { ref field, .. } if field == "mods[0].ue4ss_requirement"),
            "unexpected error for '{bad_req}': {err:?}"
        );
    }
}

#[test]
fn sync_report_and_launch_preflight_warn_on_incompatible_but_not_soft_warnings() {
    // 1. Incompatible mod triggers SyncReport.is_clean = false and LaunchWarningKind::Ue4ssIncompatible
    let incompatible_manifest = make_manifest(
        "v2.5.2",
        vec![make_mod(
            "swap-reload",
            "Swap Reload",
            true,
            &[InstallTarget::Ue4ssMods],
            Some(">=3.0.0"),
        )],
    );
    let mut ledger = DeploymentLedger::default();
    ledger.record_mod(
        "ue4ss",
        &incompatible_manifest.ue4ss.version,
        &incompatible_manifest.ue4ss.sha256,
    );
    ledger.record_mod("swap-reload", "1.0.0", HASH_B);
    let local = LocalSyncState {
        steam_build_id: Some("16543210".to_string()),
        config_hashes: BTreeMap::new(),
    };

    let sync_report = compute_sync_report(&incompatible_manifest, &ledger, &local, None);
    assert!(sync_report.ue4ss_compatibility.has_incompatible);
    assert!(!sync_report.is_clean);

    let preflight = evaluate_launch_preflight(Some(&sync_report), false);
    assert!(!preflight.can_launch_cleanly);
    assert!(preflight
        .warnings
        .iter()
        .any(|w| w.kind == LaunchWarningKind::Ue4ssIncompatible));

    // 2. Soft warnings (undeclared & unknown_version) stay clean for launch pre-flight
    let soft_manifest = make_manifest(
        "experimental-20260401",
        vec![
            make_mod(
                "swap-reload",
                "Swap Reload",
                true,
                &[InstallTarget::Ue4ssMods],
                Some(">=3.0.0"),
            ),
            make_mod(
                "logic-mod",
                "Logic Mod",
                true,
                &[InstallTarget::LogicMods],
                None,
            ),
        ],
    );
    ledger.record_mod(
        "ue4ss",
        &soft_manifest.ue4ss.version,
        &soft_manifest.ue4ss.sha256,
    );
    ledger.record_mod("logic-mod", "1.0.0", HASH_B);

    let soft_report = compute_sync_report(&soft_manifest, &ledger, &local, None);
    assert!(!soft_report.ue4ss_compatibility.has_incompatible);
    assert!(soft_report.ue4ss_compatibility.has_warnings);
    assert!(soft_report.is_clean);

    let soft_preflight = evaluate_launch_preflight(Some(&soft_report), false);
    assert!(soft_preflight.can_launch_cleanly);
    assert!(soft_preflight.warnings.is_empty());
}

#[test]
fn curator_export_round_trips_ue4ss_requirement_and_exposes_compatibility_report() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let export_dir = temp.path().join("export");

    let cfg_rel = "Binaries/Win64/ue4ss/Mods/SwapReload/config.ini";
    let cfg_full = install.project_dir.join(cfg_rel);
    fs::create_dir_all(cfg_full.parent().unwrap()).unwrap();
    fs::write(&cfg_full, b"[SwapReload]\nEnabled=true\n").unwrap();

    let mut lua_mod = make_mod(
        "swap-reload",
        "Swap Reload",
        true,
        &[InstallTarget::Ue4ssMods],
        Some(">=3.0.0, <4.0.0"),
    );
    lua_mod.configs.push(SyncedConfig {
        repo_path: "configs/swap-reload.ini".to_string(),
        target_rel_path: cfg_rel.to_string(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: HASH_C.to_string(),
    });

    let manifest = make_manifest("v2.5.2", vec![lua_mod]);
    let report = export_squad_pack(
        &manifest,
        &install,
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.6.0".to_string(),
            tested_steam_build_id: "16543210".to_string(),
        },
    )
    .unwrap();

    assert!(report.ue4ss_compatibility.has_incompatible);
    assert_eq!(report.ue4ss_compatibility.entries.len(), 1);
    assert_eq!(
        report.ue4ss_compatibility.entries[0].compatibility,
        Ue4ssCompatibilityStatus::Incompatible {
            requirement: ">=3.0.0, <4.0.0".to_string(),
            pinned_ue4ss: "v2.5.2".to_string(),
        }
    );

    let exported_json = fs::read_to_string(&report.manifest_path).unwrap();
    let round_tripped = SquadPackManifest::parse_and_validate(&exported_json).unwrap();
    assert_eq!(
        round_tripped.mods[0].ue4ss_requirement.as_deref(),
        Some(">=3.0.0, <4.0.0")
    );
}
