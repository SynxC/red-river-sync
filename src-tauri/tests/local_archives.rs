use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::diff::diff_against_game_install;
use red_river_sync_lib::downloader::{ModUpdateProgress, ModUpdateStage};
use red_river_sync_lib::intake::{
    ingest_existing_local_archives, IntakeError, LocalArchiveFailure, LocalArchiveIntakeReport,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for (name, content) in entries {
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(content).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

fn nexus_pak_mod(
    id: &str,
    name: &str,
    load_order: u32,
    mod_id: u64,
    file_id: u64,
    sha256: String,
    from: &str,
) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: name.into(),
        author: "Modder".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id,
            file_id,
        },
        sha256,
        install_rules: vec![InstallRule {
            from: from.into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

fn test_manifest(mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "16500000".into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".into(),
            },
            sha256: "a".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 1,
            version: "1.0.0".into(),
        },
        mods,
    }
}

#[test]
fn ingests_preexisting_archives_from_cache_and_downloads_and_returns_only_remaining_mods() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Mod A: already present in archives/<sha256> cache
    let mod_a_zip = fixtures_dir.join("mod_a.zip");
    build_zip(&mod_a_zip, &[("paks/ModA_P.pak", b"pak-a-bytes")]);
    let sha_a = sha256_file(&mod_a_zip).unwrap();
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&mod_a_zip, layout.archives_dir().join(&sha_a)).unwrap();

    // Mod B: not present anywhere locally
    let sha_b = "b".repeat(64);

    // Mod C: already downloaded in Downloads/ as a .zip
    let mod_c_zip = downloads_dir.join("ModC-103-1-0-0-1700000000.zip");
    build_zip(&mod_c_zip, &[("paks/ModC_P.pak", b"pak-c-bytes")]);
    let sha_c = sha256_file(&mod_c_zip).unwrap();

    // Mod D: not present anywhere locally (to verify order preservation in remaining_mod_ids)
    let sha_d = "d".repeat(64);

    let manifest = test_manifest(vec![
        nexus_pak_mod("mod-a", "Mod A", 10, 101, 1, sha_a.to_ascii_uppercase(), "paks"),
        nexus_pak_mod("mod-b", "Mod B", 20, 102, 2, sha_b, "paks"),
        nexus_pak_mod("mod-c", "Mod C", 30, 103, 3, sha_c.clone(), "paks"),
        nexus_pak_mod("mod-d", "Mod D", 40, 104, 4, sha_d, "paks"),
    ]);

    let progress_events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = progress_events.clone();
    let sink = move |p: ModUpdateProgress| {
        sink_events.lock().unwrap().push(p);
    };

    let queued = vec![
        "mod-a".to_string(),
        "mod-b".to_string(),
        "mod-c".to_string(),
        "mod-d".to_string(),
    ];

    let report: LocalArchiveIntakeReport = ingest_existing_local_archives(
        &manifest,
        &queued,
        Some(&downloads_dir),
        &install,
        &layout,
        &sink,
    )
    .expect("local archive intake should succeed");

    let ingested_ids: Vec<&str> = report.ingested.iter().map(|r| r.mod_id.as_str()).collect();
    assert_eq!(ingested_ids, vec!["mod-a", "mod-c"]);
    assert!(report.failed.is_empty(), "expected no failures: {:?}", report.failed);
    assert_eq!(
        report.remaining_mod_ids,
        vec!["mod-b".to_string(), "mod-d".to_string()]
    );

    // Deployed files exist on disk and are tracked in the persisted Deployment Ledger.
    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    for result in &report.ingested {
        assert!(ledger.mods.contains_key(&result.mod_id));
        assert!(!result.deployed_files.is_empty());
        for rel_path in &result.deployed_files {
            assert!(
                install.project_dir.join(rel_path).is_file(),
                "expected deployed file on disk: {rel_path}"
            );
            assert!(
                ledger.contains_rel_path(rel_path),
                "expected ledger to track: {rel_path}"
            );
        }
    }

    // U1 progress stages were emitted for both locally ingested mods.
    let progress = progress_events.lock().unwrap();
    for mod_id in ["mod-a", "mod-c"] {
        let stages: Vec<ModUpdateStage> = progress
            .iter()
            .filter(|p| p.mod_id == mod_id)
            .map(|p| p.stage)
            .collect();
        assert_eq!(
            stages,
            vec![
                ModUpdateStage::Verifying,
                ModUpdateStage::Extracting,
                ModUpdateStage::Deploying,
                ModUpdateStage::Done,
            ],
            "unexpected progress stages for {mod_id}"
        );
    }

    // Sync diff reflects mod-a and mod-c as synced, and mod-b/mod-d as missing.
    let sync = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(sync.synced_mod_ids.contains(&"mod-a".to_string()));
    assert!(sync.synced_mod_ids.contains(&"mod-c".to_string()));
    let missing_ids: Vec<&str> = sync.missing_mods.iter().map(|m| m.mod_id.as_str()).collect();
    assert_eq!(missing_ids, vec!["mod-b", "mod-d"]);
}

#[test]
fn ignores_browser_temp_and_unmatched_files_and_supports_7z_in_downloads() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Build a valid .7z archive for mod-7z in Downloads/
    let src_dir = tmp.path().join("sevenz-src");
    fs::create_dir_all(src_dir.join("paks")).unwrap();
    fs::write(src_dir.join("paks/SevenZ_P.pak"), b"7z-data").unwrap();
    let mod_7z = downloads_dir.join("Mod7z-201-1-0.7z");
    sevenz_rust::compress_to_path(&src_dir, &mod_7z).unwrap();
    let sha_7z = sha256_file(&mod_7z).unwrap();

    // Build a valid zip for mod-temp, but save it ONLY with browser temp extensions
    let mod_temp_fixture = tmp.path().join("mod_temp.zip");
    build_zip(&mod_temp_fixture, &[("paks/Temp_P.pak", b"temp-data")]);
    let sha_temp = sha256_file(&mod_temp_fixture).unwrap();
    fs::copy(&mod_temp_fixture, downloads_dir.join("ModTemp.zip.crdownload")).unwrap();
    fs::copy(&mod_temp_fixture, downloads_dir.join("ModTemp.zip.part")).unwrap();
    fs::copy(&mod_temp_fixture, downloads_dir.join("ModTemp.zip.tmp")).unwrap();
    fs::write(downloads_dir.join("empty.zip"), b"").unwrap();

    // Also place an unrelated archive and non-archive text file in Downloads/
    build_zip(&downloads_dir.join("unrelated.zip"), &[("readme.txt", b"hello")]);
    fs::write(downloads_dir.join("notes.txt"), b"not an archive").unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("mod-7z", "Mod 7z", 10, 201, 1, sha_7z, "paks"),
        nexus_pak_mod("mod-temp", "Mod Temp", 20, 202, 2, sha_temp, "paks"),
    ]);

    let queued = vec!["mod-7z".to_string(), "mod-temp".to_string()];
    let report = ingest_existing_local_archives(
        &manifest,
        &queued,
        Some(&downloads_dir),
        &install,
        &layout,
        &|_| {},
    )
    .expect("scan should succeed");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "mod-7z");
    assert!(report.failed.is_empty());
    assert_eq!(report.remaining_mod_ids, vec!["mod-temp".to_string()]);
}

#[test]
fn handles_missing_downloads_dir_gracefully_while_still_using_archives_cache() {
    let tmp = tempdir().unwrap();
    let missing_downloads_dir = tmp.path().join("does-not-exist");
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let cached_zip = fixtures_dir.join("cached.zip");
    build_zip(&cached_zip, &[("paks/Cached_P.pak", b"cached-bytes")]);
    let sha_cached = sha256_file(&cached_zip).unwrap();
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&cached_zip, layout.archives_dir().join(&sha_cached)).unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("mod-cached", "Mod Cached", 10, 301, 1, sha_cached, "paks"),
        nexus_pak_mod("mod-missing", "Mod Missing", 20, 302, 2, "e".repeat(64), "paks"),
    ]);

    let queued = vec!["mod-cached".to_string(), "mod-missing".to_string()];
    let report = ingest_existing_local_archives(
        &manifest,
        &queued,
        Some(&missing_downloads_dir),
        &install,
        &layout,
        &|_| {},
    )
    .expect("missing Downloads dir should not fail local archive scan");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "mod-cached");
    assert!(report.failed.is_empty());
    assert_eq!(report.remaining_mod_ids, vec!["mod-missing".to_string()]);
}

#[test]
fn skips_corrupted_cached_archive_and_recovers_from_valid_downloads_copy() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Valid archive in Downloads/
    let good_zip = downloads_dir.join("RecoveredMod-401-1-0.zip");
    build_zip(&good_zip, &[("paks/Recovered_P.pak", b"good-bytes")]);
    let expected_sha = sha256_file(&good_zip).unwrap();

    // Corrupt bytes sitting at layout.archives_dir().join(expected_sha)
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::write(layout.archives_dir().join(&expected_sha), b"corrupted-cache-bytes").unwrap();

    let manifest = test_manifest(vec![nexus_pak_mod(
        "mod-recovered",
        "Recovered Mod",
        10,
        401,
        1,
        expected_sha.clone(),
        "paks",
    )]);

    let report = ingest_existing_local_archives(
        &manifest,
        &["mod-recovered".to_string()],
        Some(&downloads_dir),
        &install,
        &layout,
        &|_| {},
    )
    .expect("should fall back to Downloads when cached archive hash mismatches");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "mod-recovered");
    assert!(report.failed.is_empty());
    assert!(report.remaining_mod_ids.is_empty());
    assert_eq!(
        sha256_file(&layout.archives_dir().join(&expected_sha)).unwrap(),
        expected_sha
    );
}

#[test]
fn records_deploy_failure_for_matching_local_archive_and_continues_other_mods() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Bad archive matches SHA-256, but install_rules points to missing_folder -> deploy fails.
    let bad_zip = downloads_dir.join("BadMod-501-1-0.zip");
    build_zip(&bad_zip, &[("other/readme.txt", b"no paks here")]);
    let sha_bad = sha256_file(&bad_zip).unwrap();

    // Good archive in Downloads/
    let good_zip = downloads_dir.join("GoodMod-502-1-0.zip");
    build_zip(&good_zip, &[("paks/Good_P.pak", b"good-pak")]);
    let sha_good = sha256_file(&good_zip).unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("bad-mod", "Bad Mod", 10, 501, 1, sha_bad, "missing_folder"),
        nexus_pak_mod("good-mod", "Good Mod", 20, 502, 2, sha_good, "paks"),
        nexus_pak_mod("remote-mod", "Remote Mod", 30, 503, 3, "f".repeat(64), "paks"),
    ]);

    let progress_events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = progress_events.clone();
    let sink = move |p: ModUpdateProgress| {
        sink_events.lock().unwrap().push(p);
    };

    let queued = vec![
        "bad-mod".to_string(),
        "good-mod".to_string(),
        "remote-mod".to_string(),
    ];

    let report = ingest_existing_local_archives(
        &manifest,
        &queued,
        Some(&downloads_dir),
        &install,
        &layout,
        &sink,
    )
    .expect("individual mod deploy failure should be reported in `failed`");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "good-mod");
    assert_eq!(report.failed.len(), 1);
    let failure: &LocalArchiveFailure = &report.failed[0];
    assert_eq!(failure.mod_id, "bad-mod");
    assert!(!failure.error.is_empty());
    assert_eq!(report.remaining_mod_ids, vec!["remote-mod".to_string()]);

    let bad_stages: Vec<ModUpdateStage> = progress_events
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.mod_id == "bad-mod")
        .map(|p| p.stage)
        .collect();
    assert_eq!(bad_stages.last(), Some(&ModUpdateStage::Failed));
}

#[test]
fn refuses_local_archive_scan_when_vanilla_mode_is_active() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let mod_zip = downloads_dir.join("ModA-601-1-0.zip");
    build_zip(&mod_zip, &[("paks/ModA_P.pak", b"pak-a")]);
    let sha_a = sha256_file(&mod_zip).unwrap();

    let manifest = test_manifest(vec![nexus_pak_mod(
        "mod-a",
        "Mod A",
        10,
        601,
        1,
        sha_a,
        "paks",
    )]);

    let ledger = DeploymentLedger {
        vanilla_mode: true,
        ..DeploymentLedger::default()
    };
    ledger.save_atomic(&layout.ledger_path()).unwrap();

    let err = ingest_existing_local_archives(
        &manifest,
        &["mod-a".to_string()],
        Some(&downloads_dir),
        &install,
        &layout,
        &|_| {},
    )
    .unwrap_err();

    assert!(matches!(err, IntakeError::VanillaModeActive));
    assert!(!layout.staged_root().exists());
}

#[test]
fn only_ingests_queued_mod_ids_even_when_other_manifest_archives_exist_locally() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Both Mod A and Mod B exist locally (A in archives cache, B in Downloads)
    let mod_a_zip = tmp.path().join("mod_a.zip");
    build_zip(&mod_a_zip, &[("paks/ModA_P.pak", b"pak-a")]);
    let sha_a = sha256_file(&mod_a_zip).unwrap();
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&mod_a_zip, layout.archives_dir().join(&sha_a)).unwrap();

    let mod_b_zip = downloads_dir.join("ModB-702-1-0.zip");
    build_zip(&mod_b_zip, &[("paks/ModB_P.pak", b"pak-b")]);
    let sha_b = sha256_file(&mod_b_zip).unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("mod-a", "Mod A", 10, 701, 1, sha_a, "paks"),
        nexus_pak_mod("mod-b", "Mod B", 20, 702, 2, sha_b, "paks"),
    ]);

    // Single-mod Update for mod-b only
    let report = ingest_existing_local_archives(
        &manifest,
        &["mod-b".to_string()],
        Some(&downloads_dir),
        &install,
        &layout,
        &|_| {},
    )
    .expect("single-mod local scan should succeed");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "mod-b");
    assert!(report.failed.is_empty());
    assert!(report.remaining_mod_ids.is_empty());

    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert!(ledger.mods.contains_key("mod-b"));
    assert!(
        !ledger.mods.contains_key("mod-a"),
        "non-queued mod-a must not be ingested during single-mod Update"
    );
}

#[test]
fn handles_none_downloads_dir_while_still_ingesting_from_archives_cache() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let cached_zip = tmp.path().join("cached.zip");
    build_zip(&cached_zip, &[("paks/CachedOnly_P.pak", b"cached-only")]);
    let sha_cached = sha256_file(&cached_zip).unwrap();
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&cached_zip, layout.archives_dir().join(&sha_cached)).unwrap();

    let manifest = test_manifest(vec![nexus_pak_mod(
        "mod-cached",
        "Mod Cached",
        10,
        801,
        1,
        sha_cached,
        "paks",
    )]);

    let report = ingest_existing_local_archives(
        &manifest,
        &["mod-cached".to_string()],
        None,
        &install,
        &layout,
        &|_| {},
    )
    .expect("None downloads_dir should still ingest from archives cache");

    assert_eq!(report.ingested.len(), 1);
    assert_eq!(report.ingested[0].mod_id, "mod-cached");
    assert!(report.remaining_mod_ids.is_empty());
}

