use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::curator::{
    check_squad_pack_updates, check_squad_pack_updates_with_threshold, evaluate_mod_update,
    export_squad_pack, export_squad_pack_with_ledger, prepare_squad_pack_export, CuratorError,
    ExportSquadPackRequest, ModUpdateStatus, PrepareSquadPackRequest,
};
use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::nexus::{
    NexusClient, NexusError, NexusHttpResponse, NexusModFile, NexusTransport,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::tempdir;

#[derive(Default)]
struct MockNexusTransport {
    requests: Mutex<Vec<String>>,
    responses: Mutex<BTreeMap<String, NexusHttpResponse>>,
}

impl MockNexusTransport {
    fn stub(&self, url: impl Into<String>, response: NexusHttpResponse) {
        self.responses.lock().unwrap().insert(url.into(), response);
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn requested_urls(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl NexusTransport for MockNexusTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        _api_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NexusHttpResponse, NexusError>> + Send + 'a>> {
        let url = url.to_string();
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.clone());
            match self.responses.lock().unwrap().get(&url).cloned() {
                Some(resp) => Ok(resp),
                None => Ok(NexusHttpResponse {
                    status: 404,
                    headers: BTreeMap::new(),
                    body: br#"{"message":"Not Found"}"#.to_vec(),
                }),
            }
        })
    }
}

fn dummy_sha(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn rl_headers(hourly_remaining: u32, daily_remaining: u32) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("x-rl-hourly-limit".into(), "500".into()),
        ("x-rl-hourly-remaining".into(), hourly_remaining.to_string()),
        ("x-rl-daily-limit".into(), "20000".into()),
        ("x-rl-daily-remaining".into(), daily_remaining.to_string()),
    ])
}

fn sample_manifest(mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Squad Ops".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "15432100".into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".into(),
            },
            sha256: dummy_sha('a'),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 412,
            version: "1.4.0".into(),
        },
        mods,
    }
}

fn nexus_mod(id: &str, name: &str, version: &str, mod_id: u64, file_id: u64) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: name.into(),
        author: "Author".into(),
        version: version.into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id,
            file_id,
        },
        sha256: dummy_sha('b'),
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

fn direct_mod(id: &str, name: &str, version: &str) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: name.into(),
        author: "Squad".into(),
        version: version.into(),
        enabled: true,
        optional: false,
        load_order: 2,
        requires_merge: false,
        source: ModSource::Direct {
            url: "https://example.com/custom.zip".into(),
        },
        sha256: dummy_sha('c'),
        install_rules: vec![],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

#[test]
fn pure_evaluate_mod_update_handles_up_to_date_update_available_direct_and_no_main() {
    let entry = nexus_mod("better-ai", "Better AI", "1.0.0", 142, 500);

    // 1. Up to date: MAIN file matches pinned file_id even when OPTIONAL file is newer.
    let up_to_date_files = vec![
        NexusModFile {
            file_id: 500,
            name: "Better AI 1.0.0".into(),
            file_name: "better-ai-1.0.0.zip".into(),
            version: "1.0.0".into(),
            category_name: Some("MAIN".into()),
            uploaded_timestamp: 1_730_000_000,
            size_kb: 1024,
        },
        NexusModFile {
            file_id: 505,
            name: "Optional Harder AI".into(),
            file_name: "optional-harder-ai.zip".into(),
            version: "1.1.0".into(),
            category_name: Some("OPTIONAL".into()),
            uploaded_timestamp: 1_735_000_000,
            size_kb: 256,
        },
    ];
    let res = evaluate_mod_update(&entry, &up_to_date_files);
    assert_eq!(res.status, ModUpdateStatus::UpToDate);
    assert_eq!(res.latest_file_id, Some(500));
    assert_eq!(res.latest_version.as_deref(), Some("1.0.0"));

    // 2. Update available: newer MAIN file with bumped version and file_id.
    let update_files = vec![
        NexusModFile {
            file_id: 500,
            name: "Better AI 1.0.0".into(),
            file_name: "better-ai-1.0.0.zip".into(),
            version: "1.0.0".into(),
            category_name: Some("OLD_VERSION".into()),
            uploaded_timestamp: 1_730_000_000,
            size_kb: 1024,
        },
        NexusModFile {
            file_id: 612,
            name: "Better AI 1.2.0".into(),
            file_name: "better-ai-1.2.0.zip".into(),
            version: "1.2.0".into(),
            category_name: Some("MAIN".into()),
            uploaded_timestamp: 1_735_689_600,
            size_kb: 2048,
        },
    ];
    let res = evaluate_mod_update(&entry, &update_files);
    assert_eq!(res.status, ModUpdateStatus::UpdateAvailable);
    assert_eq!(res.latest_version.as_deref(), Some("1.2.0"));
    assert_eq!(res.latest_file_id, Some(612));
    assert_eq!(
        res.nexus_url.as_deref(),
        Some("https://www.nexusmods.com/incursionredriver/mods/142?tab=files&file_id=612")
    );

    // 3. Direct source skipped.
    let direct = direct_mod("squad-patch", "Squad Patch", "0.1.0");
    let res = evaluate_mod_update(&direct, &[]);
    assert_eq!(res.status, ModUpdateStatus::Skipped);
    assert!(res.nexus_url.is_none());

    // 4. Error when no MAIN files exist.
    let no_main = vec![NexusModFile {
        file_id: 505,
        name: "Archived".into(),
        file_name: "archived.zip".into(),
        version: "0.9.0".into(),
        category_name: Some("ARCHIVED".into()),
        uploaded_timestamp: 1_720_000_000,
        size_kb: 512,
    }];
    let res = evaluate_mod_update(&entry, &no_main);
    assert_eq!(res.status, ModUpdateStatus::Error);
}

#[tokio::test]
async fn check_squad_pack_updates_reports_mixed_statuses_and_skips_direct_sources() {
    let transport = Arc::new(MockNexusTransport::default());
    transport.stub(
        "https://api.nexusmods.com/v1/games/incursionredriver/mods/101/files.json",
        NexusHttpResponse {
            status: 200,
            headers: rl_headers(499, 19999),
            body: br#"{
                "files": [
                    {
                        "file_id": 1001,
                        "name": "Mod One 1.0",
                        "version": "1.0",
                        "category_name": "MAIN",
                        "uploaded_timestamp": 1730000000
                    }
                ]
            }"#
            .to_vec(),
        },
    );
    transport.stub(
        "https://api.nexusmods.com/v1/games/incursionredriver/mods/102/files.json",
        NexusHttpResponse {
            status: 200,
            headers: rl_headers(498, 19998),
            body: br#"{
                "files": [
                    {
                        "file_id": 2001,
                        "name": "Mod Two 1.0",
                        "version": "1.0",
                        "category_name": "OLD_VERSION",
                        "uploaded_timestamp": 1730000000
                    },
                    {
                        "file_id": 2050,
                        "name": "Mod Two 2.0",
                        "version": "2.0",
                        "category_name": "MAIN",
                        "uploaded_timestamp": 1736000000
                    }
                ]
            }"#
            .to_vec(),
        },
    );

    let manifest = sample_manifest(vec![
        nexus_mod("mod-one", "Mod One", "1.0", 101, 1001),
        direct_mod("custom-direct", "Custom Direct", "1.0"),
        nexus_mod("mod-two", "Mod Two", "1.0", 102, 2001),
    ]);

    let client = NexusClient::with_transport("curator-api-key", transport.clone()).unwrap();
    let report = check_squad_pack_updates(&manifest, &client).await;

    assert_eq!(report.total_mods, 3);
    assert_eq!(report.up_to_date, 1);
    assert_eq!(report.updates_available, 1);
    assert_eq!(report.skipped, 1);
    assert_eq!(report.errors, 0);
    assert!(!report.halted_by_rate_limit);
    assert_eq!(
        report.rate_limits.as_ref().and_then(|r| r.hourly_remaining),
        Some(498)
    );
    // Only 2 Nexus requests should be made; direct source must not trigger HTTP calls.
    assert_eq!(transport.request_count(), 2);
    assert_eq!(report.results[0].status, ModUpdateStatus::UpToDate);
    assert_eq!(report.results[1].status, ModUpdateStatus::Skipped);
    assert_eq!(report.results[2].status, ModUpdateStatus::UpdateAvailable);
    assert_eq!(report.results[2].latest_version.as_deref(), Some("2.0"));
    assert_eq!(report.results[2].latest_file_id, Some(2050));
}

#[tokio::test]
async fn check_squad_pack_updates_halts_gracefully_before_exhausting_rate_limit_or_on_429() {
    // Scenario 1: First response reports hourly_remaining == 5 (at threshold) -> second mod is NOT requested.
    let transport = Arc::new(MockNexusTransport::default());
    transport.stub(
        "https://api.nexusmods.com/v1/games/incursionredriver/mods/201/files.json",
        NexusHttpResponse {
            status: 200,
            headers: rl_headers(5, 19000),
            body: br#"{
                "files": [
                    {
                        "file_id": 3001,
                        "name": "Alpha 1.0",
                        "version": "1.0",
                        "category_name": "MAIN",
                        "uploaded_timestamp": 1730000000
                    }
                ]
            }"#
            .to_vec(),
        },
    );
    transport.stub(
        "https://api.nexusmods.com/v1/games/incursionredriver/mods/202/files.json",
        NexusHttpResponse {
            status: 200,
            headers: rl_headers(4, 18999),
            body: br#"{"files":[]}"#.to_vec(),
        },
    );

    let manifest = sample_manifest(vec![
        nexus_mod("alpha", "Alpha", "1.0", 201, 3001),
        nexus_mod("beta", "Beta", "1.0", 202, 3002),
    ]);

    let client = NexusClient::with_transport("curator-api-key", transport.clone()).unwrap();
    let report = check_squad_pack_updates_with_threshold(&manifest, &client, 5).await;

    assert!(report.halted_by_rate_limit);
    assert_eq!(report.up_to_date, 1);
    assert_eq!(report.errors, 1);
    assert_eq!(transport.request_count(), 1);
    assert_eq!(
        transport.requested_urls(),
        vec!["https://api.nexusmods.com/v1/games/incursionredriver/mods/201/files.json"]
    );

    // Scenario 2: First request returns HTTP 429 -> halts immediately without requesting second mod.
    let transport_429 = Arc::new(MockNexusTransport::default());
    transport_429.stub(
        "https://api.nexusmods.com/v1/games/incursionredriver/mods/201/files.json",
        NexusHttpResponse {
            status: 429,
            headers: rl_headers(0, 18500),
            body: br#"{"message":"Hourly rate limit exceeded"}"#.to_vec(),
        },
    );
    let client_429 = NexusClient::with_transport("curator-api-key", transport_429.clone()).unwrap();
    let report_429 = check_squad_pack_updates(&manifest, &client_429).await;

    assert!(report_429.halted_by_rate_limit);
    assert_eq!(report_429.errors, 2);
    assert_eq!(transport_429.request_count(), 1);
    assert_eq!(
        report_429
            .rate_limits
            .as_ref()
            .and_then(|r| r.hourly_remaining),
        Some(0)
    );
}

#[test]
fn export_squad_pack_copies_configs_updates_sha256_and_round_trips_manifest() {
    let temp = tempdir().unwrap();
    let game_root = temp.path().join("mock_game");
    let install = create_mock_game_dir(&game_root).unwrap();
    let export_dir = temp.path().join("squad-pack-repo");

    // Write tuned local Synced Config inside GameInstall.project_dir.
    let local_cfg_rel = "Binaries/Win64/ue4ss/Mods/BetterAI/config.ini";
    let local_cfg_path = install.project_dir.join(local_cfg_rel);
    fs::create_dir_all(local_cfg_path.parent().unwrap()).unwrap();
    fs::write(&local_cfg_path, "[AI]\nReactionTime=0.35\nAccuracy=0.72\n").unwrap();
    let expected_sha = sha256_file(&local_cfg_path).unwrap().to_ascii_lowercase();

    let mut mod_entry = nexus_mod("better-ai", "Better AI", "1.2.0", 142, 612);
    mod_entry.configs.push(SyncedConfig {
        repo_path: "configs/better-ai/config.ini".into(),
        target_rel_path: local_cfg_rel.into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('0'), // stale hash that should be recomputed
    });

    let mut disabled_mod = nexus_mod("optional-hud", "Optional HUD", "0.5.0", 200, 900);
    disabled_mod.enabled = false;
    disabled_mod.configs.push(SyncedConfig {
        repo_path: "configs/optional-hud/hud.ini".into(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/OptionalHUD/hud.ini".into(),
        policy: ConfigPolicy::SeedOnce,
        sha256: dummy_sha('f'),
    });

    let manifest = sample_manifest(vec![mod_entry, disabled_mod]);

    let report = export_squad_pack(
        &manifest,
        &install,
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.1.0".into(),
            tested_steam_build_id: "19001234".into(),
        },
    )
    .expect("export_squad_pack should succeed");

    assert_eq!(report.pack_version, "1.1.0");
    assert_eq!(report.tested_steam_build_id, "19001234");
    assert_eq!(report.exported_configs.len(), 1);
    assert_eq!(report.exported_configs[0].sha256, expected_sha);
    assert_eq!(
        report.missing_local_configs,
        vec!["Binaries/Win64/ue4ss/Mods/OptionalHUD/hud.ini"]
    );

    // Verify copied config file contents match local file.
    let copied_cfg = export_dir.join("configs/better-ai/config.ini");
    assert!(copied_cfg.is_file());
    assert_eq!(
        fs::read_to_string(&copied_cfg).unwrap(),
        "[AI]\nReactionTime=0.35\nAccuracy=0.72\n"
    );

    // Round-trip exported manifest.json cleanly through SquadPackManifest::parse_and_validate.
    let manifest_json = fs::read_to_string(export_dir.join("manifest.json")).unwrap();
    let parsed = SquadPackManifest::parse_and_validate(&manifest_json)
        .expect("exported manifest.json must pass parse_and_validate");

    assert_eq!(parsed.pack_version, "1.1.0");
    assert_eq!(parsed.tested_steam_build_id, "19001234");
    assert_eq!(parsed.mods[0].configs[0].sha256, expected_sha);
}

#[test]
fn export_squad_pack_rejects_unsafe_paths_and_missing_enabled_configs() {
    let temp = tempdir().unwrap();
    let game_root = temp.path().join("mock_game");
    let install = create_mock_game_dir(&game_root).unwrap();
    let export_dir = temp.path().join("export");

    // 1. Unsafe repo_path with parent directory traversal.
    let mut traversal_mod = nexus_mod("bad-mod", "Bad Mod", "1.0.0", 142, 612);
    traversal_mod.configs.push(SyncedConfig {
        repo_path: "../escape.ini".into(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/Bad/config.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('1'),
    });
    let manifest_bad_repo = sample_manifest(vec![traversal_mod]);
    let err = export_squad_pack(
        &manifest_bad_repo,
        &install,
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.0.1".into(),
            tested_steam_build_id: "15432100".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, CuratorError::UnsafePath { .. }));
    assert!(!export_dir.join("manifest.json").exists());

    // 2. Unsafe absolute target_rel_path.
    let mut abs_mod = nexus_mod("abs-mod", "Abs Mod", "1.0.0", 142, 612);
    abs_mod.configs.push(SyncedConfig {
        repo_path: "configs/abs.ini".into(),
        target_rel_path: "/etc/passwd".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('2'),
    });
    let manifest_bad_target = sample_manifest(vec![abs_mod]);
    let err = export_squad_pack(
        &manifest_bad_target,
        &install,
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.0.1".into(),
            tested_steam_build_id: "15432100".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, CuratorError::UnsafePath { .. }));

    // 3. Missing local config for enabled mod.
    let mut missing_mod = nexus_mod("missing-cfg", "Missing Cfg", "1.0.0", 142, 612);
    missing_mod.configs.push(SyncedConfig {
        repo_path: "configs/missing.ini".into(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/Missing/config.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('3'),
    });
    let manifest_missing = sample_manifest(vec![missing_mod]);
    let err = export_squad_pack(
        &manifest_missing,
        &install,
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.0.1".into(),
            tested_steam_build_id: "15432100".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, CuratorError::MissingLocalConfig { .. }));
}

#[test]
fn prepare_squad_pack_export_matches_local_export_bytes_fingerprints_and_compat() {
    let temp = tempdir().unwrap();
    let game_root = temp.path().join("mock_game");
    let install = create_mock_game_dir(&game_root).unwrap();
    let export_dir = temp.path().join("local-export");

    let cfg_rel = "Binaries/Win64/ue4ss/Mods/BetterAI/config.ini";
    let cfg_path = install.project_dir.join(cfg_rel);
    fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
    let cfg_bytes = b"[AI]\nReactionTime=0.25\n";
    fs::write(&cfg_path, cfg_bytes).unwrap();

    let pak_rel = "Content/Paks/~mods/BetterAI_P.pak";
    let pak_path = install.project_dir.join(pak_rel);
    fs::create_dir_all(pak_path.parent().unwrap()).unwrap();
    fs::write(&pak_path, b"pak-payload-bytes").unwrap();
    let pak_sha = sha256_file(&pak_path).unwrap().to_ascii_lowercase();

    let mut ledger = DeploymentLedger::default();
    ledger.record_mod("better-ai", "1.2.0", &dummy_sha('b'));
    ledger.record_file(pak_rel, DeployedFile::new("better-ai", &pak_sha));
    ledger.record_file(cfg_rel, DeployedFile::new("better-ai", &dummy_sha('e')));

    let mut mod_entry = nexus_mod("better-ai", "Better AI", "1.2.0", 142, 612);
    mod_entry.configs.push(SyncedConfig {
        repo_path: "configs/better-ai/config.ini".into(),
        target_rel_path: cfg_rel.into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('0'),
    });
    let manifest = sample_manifest(vec![mod_entry]);

    let prepared = prepare_squad_pack_export(
        &manifest,
        &install,
        Some(&ledger),
        &PrepareSquadPackRequest {
            pack_version: "1.3.0".into(),
            tested_steam_build_id: "19990001".into(),
        },
    )
    .expect("prepare_squad_pack_export should succeed");

    let report = export_squad_pack_with_ledger(
        &manifest,
        &install,
        Some(&ledger),
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.3.0".into(),
            tested_steam_build_id: "19990001".into(),
        },
    )
    .expect("export_squad_pack_with_ledger should succeed");

    let local_manifest_bytes = fs::read(export_dir.join("manifest.json")).unwrap();
    assert_eq!(prepared.manifest_bytes, local_manifest_bytes);
    assert_eq!(prepared.pack_version, report.pack_version);
    assert_eq!(prepared.tested_steam_build_id, report.tested_steam_build_id);
    assert_eq!(prepared.fingerprinted_mods, 1);
    assert_eq!(prepared.fingerprinted_mods, report.fingerprinted_mods);
    assert_eq!(prepared.ue4ss_compatibility, report.ue4ss_compatibility);
    assert_eq!(prepared.config_payloads.len(), 1);
    assert_eq!(prepared.config_payloads[0].repo_path, "configs/better-ai/config.ini");
    assert_eq!(prepared.config_payloads[0].bytes, cfg_bytes);
    assert_eq!(prepared.config_payloads[0].meta, report.exported_configs[0]);

    let parsed =
        SquadPackManifest::parse_and_validate(std::str::from_utf8(&prepared.manifest_bytes).unwrap())
            .unwrap();
    assert_eq!(parsed.mods[0].expected_files.len(), 1);
    assert_eq!(parsed.mods[0].expected_files[0].rel_path, pak_rel);
    assert_eq!(parsed.mods[0].expected_files[0].sha256, pak_sha);
}
