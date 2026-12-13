use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use red_river_sync_lib::diff::diff_against_game_install;
use red_river_sync_lib::downloader::{ModUpdateProgress, ModUpdateStage};
use red_river_sync_lib::downloads_watcher::{
    is_supported_archive_path, resolve_downloads_dir, start_downloads_watcher,
    DownloadsWatcherError, DownloadsWatcherEvent, DownloadsWatcherParams, WatcherConfig,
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

fn nexus_pak_mod(id: &str, name: &str, load_order: u32, mod_id: u64, file_id: u64, sha256: String, from: &str) -> ModEntry {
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

fn fast_watcher_config() -> WatcherConfig {
    WatcherConfig {
        poll_interval: Duration::from_millis(25),
        stability_window: Duration::from_millis(40),
    }
}

fn wait_until<F>(timeout: Duration, mut predicate: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    predicate()
}

#[test]
fn resolve_downloads_dir_prefers_override_and_falls_back_to_os_default() {
    let os_default = Some(PathBuf::from("/Users/alice/Downloads"));
    assert_eq!(
        resolve_downloads_dir(Some("  /custom/downloads  "), os_default.clone()),
        Some(PathBuf::from("/custom/downloads"))
    );
    assert_eq!(
        resolve_downloads_dir(Some("   "), os_default.clone()),
        os_default
    );
    assert_eq!(resolve_downloads_dir(None, os_default.clone()), os_default);
    assert_eq!(resolve_downloads_dir(None, None), None);
}

#[test]
fn supported_archive_filter_accepts_zip_7z_rar_and_rejects_browser_temp_files() {
    assert!(is_supported_archive_path(Path::new("mod.zip")));
    assert!(is_supported_archive_path(Path::new("MOD.ZIP")));
    assert!(is_supported_archive_path(Path::new("mod.7z")));
    assert!(is_supported_archive_path(Path::new("mod.rar")));

    assert!(!is_supported_archive_path(Path::new("mod.zip.crdownload")));
    assert!(!is_supported_archive_path(Path::new("mod.zip.part")));
    assert!(!is_supported_archive_path(Path::new("mod.zip.tmp")));
    assert!(!is_supported_archive_path(Path::new("Unconfirmed 12345.crdownload")));
    assert!(!is_supported_archive_path(Path::new("notes.txt")));
}

#[test]
fn watcher_ignores_temp_and_unmatched_files_and_ingests_three_mods_out_of_order() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let mod_a_zip = fixtures_dir.join("mod_a.zip");
    let mod_b_zip = fixtures_dir.join("mod_b.zip");
    let mod_c_zip = fixtures_dir.join("mod_c.zip");
    build_zip(&mod_a_zip, &[("paks/ModA_P.pak", b"pak-a")]);
    build_zip(&mod_b_zip, &[("paks/ModB_P.pak", b"pak-b")]);
    build_zip(&mod_c_zip, &[("paks/ModC_P.pak", b"pak-c")]);

    let sha_a = sha256_file(&mod_a_zip).unwrap();
    let sha_b = sha256_file(&mod_b_zip).unwrap();
    let sha_c = sha256_file(&mod_c_zip).unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("mod-a", "Mod A", 10, 101, 1, sha_a, "paks"),
        nexus_pak_mod("mod-b", "Mod B", 20, 102, 2, sha_b, "paks"),
        nexus_pak_mod("mod-c", "Mod C", 30, 103, 3, sha_c, "paks"),
    ]);

    // Pre-seed UE4SS in the ledger so SyncReport cleanliness reflects the 3 queued mods.
    let mut initial_ledger = DeploymentLedger::default();
    initial_ledger.record_mod("ue4ss", &manifest.ue4ss.version, &manifest.ue4ss.sha256);
    initial_ledger.save_atomic(&layout.ledger_path()).unwrap();

    let events: Arc<Mutex<Vec<DownloadsWatcherEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));

    let events_sink = {
        let events = events.clone();
        Arc::new(move |ev: DownloadsWatcherEvent| {
            events.lock().unwrap().push(ev);
        })
    };
    let progress_sink = {
        let progress_events = progress_events.clone();
        Arc::new(move |p: ModUpdateProgress| {
            progress_events.lock().unwrap().push(p);
        })
    };

    let handle = start_downloads_watcher(DownloadsWatcherParams {
        watch_dir: downloads_dir.clone(),
        manifest: manifest.clone(),
        queued_mod_ids: vec!["mod-a".into(), "mod-b".into(), "mod-c".into()],
        install: install.clone(),
        layout: layout.clone(),
        config: fast_watcher_config(),
        event_sink: events_sink,
        progress_sink,
    })
    .expect("watcher should start on valid directory");

    // Write in-progress browser temp files & an unrelated archive — all must be ignored.
    fs::write(downloads_dir.join("mod_a.zip.crdownload"), b"partial").unwrap();
    fs::write(downloads_dir.join("mod_b.zip.part"), b"partial").unwrap();
    fs::write(downloads_dir.join("mod_c.zip.tmp"), b"partial").unwrap();
    let unrelated_zip = downloads_dir.join("unrelated.zip");
    build_zip(&unrelated_zip, &[("readme.txt", b"not a mod")]);

    // Give the watcher a few polls to observe the ignored files.
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        events.lock().unwrap().is_empty(),
        "temp files and unmatched archives must be silently ignored"
    );

    // Save the 3 archives out of order: C first (via .crdownload -> .zip rename), then A, then B.
    let c_temp = downloads_dir.join("ModC-103-1-0-0.zip.crdownload");
    fs::copy(&mod_c_zip, &c_temp).unwrap();
    fs::rename(&c_temp, downloads_dir.join("ModC-103-1-0-0.zip")).unwrap();

    fs::copy(&mod_a_zip, downloads_dir.join("ModA-101-1-0-0.zip")).unwrap();
    fs::copy(&mod_b_zip, downloads_dir.join("ModB-102-1-0-0.zip")).unwrap();

    let all_ingested = wait_until(Duration::from_secs(5), || {
        let guard = events.lock().unwrap();
        guard
            .iter()
            .filter(|e| matches!(e, DownloadsWatcherEvent::MatchedIngested { .. }))
            .count()
            == 3
    });
    assert!(all_ingested, "expected all 3 queued mods to be ingested; events={:?}", events.lock().unwrap());

    handle.stop();

    // Verify Deployment Ledger and SyncReport are completely clean.
    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(ledger.mods.len(), 4);
    assert!(install.paks_dir.join("ModA_P.pak").is_file());
    assert!(install.paks_dir.join("ModB_P.pak").is_file());
    assert!(install.paks_dir.join("ModC_P.pak").is_file());

    let report = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(report.is_clean, "SyncReport should be clean after queue completes: {report:?}");

    // Verify U1 progress stages were emitted for each ingested mod.
    let progress = progress_events.lock().unwrap();
    for mod_id in ["mod-a", "mod-b", "mod-c"] {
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
}

#[test]
fn watcher_reports_matched_failed_on_deploy_error_and_keeps_watching_next_mod() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Mod A zip is missing the expected `missing_folder` install rule -> deploy fails.
    let bad_mod_zip = fixtures_dir.join("bad_mod.zip");
    build_zip(&bad_mod_zip, &[("other/file.txt", b"hello")]);
    let sha_bad = sha256_file(&bad_mod_zip).unwrap();

    let good_mod_zip = fixtures_dir.join("good_mod.zip");
    build_zip(&good_mod_zip, &[("paks/Good_P.pak", b"good-pak")]);
    let sha_good = sha256_file(&good_mod_zip).unwrap();

    let manifest = test_manifest(vec![
        nexus_pak_mod("bad-mod", "Bad Mod", 10, 201, 1, sha_bad, "missing_folder"),
        nexus_pak_mod("good-mod", "Good Mod", 20, 202, 2, sha_good, "paks"),
    ]);

    let events: Arc<Mutex<Vec<DownloadsWatcherEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = {
        let events = events.clone();
        Arc::new(move |ev: DownloadsWatcherEvent| {
            events.lock().unwrap().push(ev);
        })
    };

    let handle = start_downloads_watcher(DownloadsWatcherParams {
        watch_dir: downloads_dir.clone(),
        manifest,
        queued_mod_ids: vec!["bad-mod".into(), "good-mod".into()],
        install: install.clone(),
        layout,
        config: fast_watcher_config(),
        event_sink: events_sink,
        progress_sink: Arc::new(|_| {}),
    })
    .unwrap();

    fs::copy(&bad_mod_zip, downloads_dir.join("bad_mod.zip")).unwrap();
    fs::copy(&good_mod_zip, downloads_dir.join("good_mod.zip")).unwrap();

    let settled = wait_until(Duration::from_secs(5), || {
        let guard = events.lock().unwrap();
        let has_fail = guard.iter().any(|e| {
            matches!(
                e,
                DownloadsWatcherEvent::MatchedFailed { mod_id, .. } if mod_id == "bad-mod"
            )
        });
        let has_ok = guard.iter().any(|e| {
            matches!(
                e,
                DownloadsWatcherEvent::MatchedIngested { mod_id, .. } if mod_id == "good-mod"
            )
        });
        has_fail && has_ok
    });
    assert!(settled, "expected bad-mod failure and good-mod success; events={:?}", events.lock().unwrap());

    handle.stop();
}

#[test]
fn watcher_errors_cleanly_when_watch_dir_is_missing() {
    let tmp = tempdir().unwrap();
    let missing_dir = tmp.path().join("does-not-exist");
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));
    let manifest = test_manifest(vec![]);

    let err = start_downloads_watcher(DownloadsWatcherParams {
        watch_dir: missing_dir,
        manifest,
        queued_mod_ids: vec![],
        install,
        layout,
        config: fast_watcher_config(),
        event_sink: Arc::new(|_| {}),
        progress_sink: Arc::new(|_| {}),
    })
    .unwrap_err();

    assert!(matches!(err, DownloadsWatcherError::DirectoryUnavailable { .. }));
}

#[test]
fn watcher_stops_cleanly_and_ignores_files_written_after_cancel() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let mod_zip = fixtures_dir.join("after_stop.zip");
    build_zip(&mod_zip, &[("paks/AfterStop_P.pak", b"pak")]);
    let sha = sha256_file(&mod_zip).unwrap();

    let manifest = test_manifest(vec![nexus_pak_mod(
        "after-stop",
        "After Stop",
        10,
        301,
        1,
        sha,
        "paks",
    )]);

    let events: Arc<Mutex<Vec<DownloadsWatcherEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = {
        let events = events.clone();
        Arc::new(move |ev: DownloadsWatcherEvent| {
            events.lock().unwrap().push(ev);
        })
    };

    let handle = start_downloads_watcher(DownloadsWatcherParams {
        watch_dir: downloads_dir.clone(),
        manifest,
        queued_mod_ids: vec!["after-stop".into()],
        install: install.clone(),
        layout,
        config: fast_watcher_config(),
        event_sink: events_sink,
        progress_sink: Arc::new(|_| {}),
    })
    .unwrap();

    // Stop immediately (simulating Cancel Queue).
    handle.stop();

    // Now write a matching archive into Downloads — must NOT be ingested.
    fs::copy(&mod_zip, downloads_dir.join("after_stop.zip")).unwrap();
    std::thread::sleep(Duration::from_millis(120));

    assert!(events.lock().unwrap().is_empty());
    assert!(!install.paks_dir.join("AfterStop_P.pak").exists());
}

#[test]
fn watcher_ignores_archive_after_mod_is_untracked_on_skip() {
    let tmp = tempdir().unwrap();
    let downloads_dir = tmp.path().join("Downloads");
    fs::create_dir_all(&downloads_dir).unwrap();
    let fixtures_dir = tmp.path().join("fixtures");
    fs::create_dir_all(&fixtures_dir).unwrap();

    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let skipped_zip = fixtures_dir.join("skipped.zip");
    build_zip(&skipped_zip, &[("paks/Skipped_P.pak", b"pak")]);
    let sha = sha256_file(&skipped_zip).unwrap();

    let manifest = test_manifest(vec![nexus_pak_mod(
        "skipped-mod",
        "Skipped Mod",
        10,
        401,
        1,
        sha,
        "paks",
    )]);

    let events: Arc<Mutex<Vec<DownloadsWatcherEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = {
        let events = events.clone();
        Arc::new(move |ev: DownloadsWatcherEvent| {
            events.lock().unwrap().push(ev);
        })
    };

    let handle = start_downloads_watcher(DownloadsWatcherParams {
        watch_dir: downloads_dir.clone(),
        manifest,
        queued_mod_ids: vec!["skipped-mod".into()],
        install: install.clone(),
        layout,
        config: fast_watcher_config(),
        event_sink: events_sink,
        progress_sink: Arc::new(|_| {}),
    })
    .unwrap();

    handle.untrack_mod("skipped-mod");
    fs::copy(&skipped_zip, downloads_dir.join("skipped.zip")).unwrap();
    std::thread::sleep(Duration::from_millis(120));

    handle.stop();
    assert!(events.lock().unwrap().is_empty());
    assert!(!install.paks_dir.join("Skipped_P.pak").exists());
}
