use std::fs;
use std::future::Future;
use std::io::Write;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use red_river_sync_lib::deploy::{deploy_lua_mod, LuaModSpec, UE4SS_MOD_ID};
use red_river_sync_lib::diff::{diff_against_game_install, Ue4ssStatus};
use red_river_sync_lib::downloader::{
    ByteChunkStream, DownloadError, DownloadStreamResponse, DownloadTransport, ModUpdateProgress,
    ModUpdateStage,
};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{DeploymentLedger, SHARED_MOD_ID};
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::{create_mock_game_dir, DEFAULT_MOCK_BUILD_ID};
use red_river_sync_lib::staging::sha256_file;
use red_river_sync_lib::ue4ss_sync::{sync_ue4ss, Ue4ssSyncError};
use red_river_sync_lib::vanilla::{disable_vanilla_mode, enable_vanilla_mode};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn build_zip_bytes(entries: &[(&str, &[u8])]) -> (Vec<u8>, String) {
    let temp = TempDir::new().unwrap();
    let zip_path = temp.path().join("ue4ss.zip");
    {
        let file = fs::File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    let sha = sha256_file(&zip_path).unwrap();
    let bytes = fs::read(&zip_path).unwrap();
    (bytes, sha)
}

struct MockChunkStream {
    chunks: Vec<Vec<u8>>,
    index: usize,
}

impl ByteChunkStream for MockChunkStream {
    fn next_chunk<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DownloadError>> + Send + 'a>> {
        Box::pin(async move {
            if self.index < self.chunks.len() {
                let chunk = self.chunks[self.index].clone();
                self.index += 1;
                Ok(Some(chunk))
            } else {
                Ok(None)
            }
        })
    }
}

struct MockDownloadTransport {
    payload: Vec<u8>,
    calls: AtomicUsize,
}

impl MockDownloadTransport {
    fn new(payload: Vec<u8>) -> Self {
        Self {
            payload,
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl DownloadTransport for MockDownloadTransport {
    fn get_stream<'a>(
        &'a self,
        _url: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<DownloadStreamResponse, DownloadError>> + Send + 'a>>
    {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let total = self.payload.len() as u64;
        let chunks: Vec<Vec<u8>> = self.payload.chunks(128).map(|c| c.to_vec()).collect();
        Box::pin(async move {
            Ok(DownloadStreamResponse {
                status: 200,
                content_length: Some(total),
                stream: Box::new(MockChunkStream { chunks, index: 0 }),
            })
        })
    }
}

fn manifest_with_ue4ss(
    version: &str,
    sha256: &str,
    settings_override: Option<&str>,
    mods: Vec<ModEntry>,
) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: DEFAULT_MOCK_BUILD_ID.to_string(),
        ue4ss: Ue4ssSpec {
            version: version.to_string(),
            source: ModSource::Direct {
                url: format!("https://example.com/UE4SS_v{version}.zip"),
            },
            sha256: sha256.to_string(),
            settings_override: settings_override.map(str::to_string),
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

#[tokio::test]
async fn fresh_ue4ss_install_downloads_verifies_stages_deploys_records_ledger_and_emits_progress() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let (zip_bytes, sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-3.0.1"),
        ("ue4ss/UE4SS.dll", b"core-3.0.1"),
        ("ue4ss/UE4SS-settings.ini", b"[General]\nConsoleEnabled = 0\n"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);

    let manifest = manifest_with_ue4ss("3.0.1", &sha, None, vec![]);
    let transport = MockDownloadTransport::new(zip_bytes);
    let progress_log: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let progress_log = progress_log.clone();
        Arc::new(move |p: ModUpdateProgress| {
            progress_log.lock().unwrap().push(p);
        })
    };

    let result = sync_ue4ss(&manifest, &install, &layout, &transport, None, sink)
        .await
        .expect("fresh UE4SS install should succeed");

    assert_eq!(result.version, "3.0.1");
    assert_eq!(result.sha256, sha);
    assert_eq!(transport.call_count(), 1);

    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-3.0.1");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"core-3.0.1"
    );

    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(ledger.mods[UE4SS_MOD_ID].version, "3.0.1");
    assert_eq!(ledger.mods[UE4SS_MOD_ID].sha256, sha);
    assert!(ledger.files["Binaries/Win64/ue4ss/Mods/mods.txt"].shared);
    assert_eq!(
        ledger.files["Binaries/Win64/ue4ss/Mods/mods.txt"].mod_id,
        SHARED_MOD_ID
    );

    let report = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(report.is_clean, "SyncReport should be clean after install: {report:?}");
    assert_eq!(
        report.ue4ss_status,
        Ue4ssStatus::Synced {
            version: "3.0.1".to_string(),
            sha256: sha,
        }
    );

    let stages: Vec<ModUpdateStage> = progress_log
        .lock()
        .unwrap()
        .iter()
        .map(|p| {
            assert_eq!(p.mod_id, UE4SS_MOD_ID);
            p.stage
        })
        .collect();
    let mut deduped = stages.clone();
    deduped.dedup();
    assert_eq!(
        deduped,
        vec![
            ModUpdateStage::Downloading,
            ModUpdateStage::Verifying,
            ModUpdateStage::Extracting,
            ModUpdateStage::Deploying,
            ModUpdateStage::Done,
        ]
    );
}

#[tokio::test]
async fn v1_to_v2_ue4ss_update_cleans_stale_files_preserves_settings_and_round_trips_vanilla_mode() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    // 1. Fresh install UE4SS v1 (2.5.2)
    let (v1_bytes, v1_sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-v1"),
        ("ue4ss/UE4SS.dll", b"core-v1"),
        ("ue4ss/v1_only_runtime.dll", b"stale-v1"),
        ("ue4ss/UE4SS-settings.ini", b"[General]\nConsoleEnabled = 0\n"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);
    let manifest_v1 = manifest_with_ue4ss("2.5.2", &v1_sha, None, vec![]);
    let transport_v1 = MockDownloadTransport::new(v1_bytes);
    sync_ue4ss(
        &manifest_v1,
        &install,
        &layout,
        &transport_v1,
        None,
        Arc::new(|_| {}),
    )
    .await
    .unwrap();

    // 2. Customize UE4SS-settings.ini and deploy a Lua mod
    let custom_settings = b"[General]\nConsoleEnabled = 1\nCustomUserSetting = true\n";
    fs::write(install.ue4ss_dir.join("UE4SS-settings.ini"), custom_settings).unwrap();

    let staged_lua = layout.staged_dir("tactical-hud", "1.0.0");
    fs::create_dir_all(staged_lua.join("TacticalHud/scripts")).unwrap();
    fs::write(staged_lua.join("TacticalHud/scripts/main.lua"), b"-- hud").unwrap();
    {
        let mut ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
        deploy_lua_mod(
            &install,
            &layout,
            &LuaModSpec {
                staged_dir: &staged_lua,
                from: Path::new("TacticalHud"),
                mod_folder_name: "TacticalHud",
                mod_id: "tactical-hud",
                enable_in_mods_txt: true,
            },
            &mut ledger,
        )
        .unwrap();
        ledger.save_atomic(&layout.ledger_path()).unwrap();
    }

    // 3. Update to UE4SS v2 (3.0.1)
    let (v2_bytes, v2_sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-v2"),
        ("ue4ss/UE4SS.dll", b"core-v2"),
        ("ue4ss/v2_only_runtime.dll", b"fresh-v2"),
        ("ue4ss/UE4SS-settings.ini", b"[General]\nConsoleEnabled = 0\n"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);
    let manifest_v2 = manifest_with_ue4ss("3.0.1", &v2_sha, None, vec![]);
    let transport_v2 = MockDownloadTransport::new(v2_bytes);
    sync_ue4ss(
        &manifest_v2,
        &install,
        &layout,
        &transport_v2,
        None,
        Arc::new(|_| {}),
    )
    .await
    .unwrap();

    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-v2");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"core-v2"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("v2_only_runtime.dll")).unwrap(),
        b"fresh-v2"
    );
    assert!(!install.ue4ss_dir.join("v1_only_runtime.dll").exists());
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        custom_settings
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"-- hud"
    );
    let mods_before_vanilla =
        ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods_before_vanilla.is_enabled("TacticalHud"), Some(true));

    // 4. Vanilla Mode enable -> disable round-trip after update
    let mut ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(ledger.mods[UE4SS_MOD_ID].version, "3.0.1");

    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(ledger.vanilla_mode);
    assert!(!win64_dir.join("dwmapi.dll").exists());
    assert!(!install.ue4ss_dir.join("UE4SS.dll").exists());
    assert!(!install.ue4ss_dir.join("UE4SS-settings.ini").exists());
    assert!(!install.ue4ss_dir.join("Mods/mods.txt").exists());
    assert!(!install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua").exists());

    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!ledger.vanilla_mode);
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-v2");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"core-v2"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("v2_only_runtime.dll")).unwrap(),
        b"fresh-v2"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        custom_settings
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"-- hud"
    );
    let mods_after_vanilla =
        ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods_after_vanilla.is_enabled("TacticalHud"), Some(true));
}

#[tokio::test]
async fn ue4ss_sync_applies_settings_override_when_configured() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let (zip_bytes, sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-3.0.1"),
        ("ue4ss/UE4SS.dll", b"core-3.0.1"),
        ("ue4ss/UE4SS-settings.ini", b"[General]\nConsoleEnabled = 0\n"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);
    let manifest = manifest_with_ue4ss("3.0.1", &sha, Some("configs/UE4SS-settings.ini"), vec![]);
    let transport = MockDownloadTransport::new(zip_bytes);
    let override_bytes = b"[General]\nConsoleEnabled = 1\nCuratorTuned = 1\n";

    let result = sync_ue4ss(
        &manifest,
        &install,
        &layout,
        &transport,
        Some(override_bytes.as_slice()),
        Arc::new(|_| {}),
    )
    .await
    .unwrap();

    assert!(result.settings_override_applied);
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        override_bytes
    );
}

#[tokio::test]
async fn incompatible_manifest_blocks_sync_ue4ss_listing_conflicting_mods() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let (zip_bytes, sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy"),
        ("ue4ss/UE4SS.dll", b"core"),
    ]);
    let manifest = manifest_with_ue4ss(
        "2.5.2",
        &sha,
        None,
        vec![ModEntry {
            id: "swap-reload".to_string(),
            name: "Swap Reload".to_string(),
            author: "Modder".to_string(),
            version: "1.0.0".to_string(),
            enabled: true,
            optional: false,
            load_order: 10,
            requires_merge: false,
            source: ModSource::Direct {
                url: "https://example.com/swap.zip".to_string(),
            },
            sha256: "b".repeat(64),
            install_rules: vec![InstallRule {
                from: "SwapReload".to_string(),
                to: InstallTarget::Ue4ssMods,
                enable_in_mods_txt: Some(true),
            }],
            configs: vec![],
            expected_files: vec![],
            ue4ss_requirement: Some(">=3.0.0".to_string()),
        }],
    );

    let transport = MockDownloadTransport::new(zip_bytes);
    let err = sync_ue4ss(
        &manifest,
        &install,
        &layout,
        &transport,
        None,
        Arc::new(|_| {}),
    )
    .await
    .unwrap_err();

    assert!(matches!(err, Ue4ssSyncError::IncompatibleMods { .. }));
    let msg = err.to_string();
    assert!(
        msg.contains("Swap Reload"),
        "error should list conflicting mod name, got: {msg}"
    );
    assert_eq!(
        transport.call_count(),
        0,
        "must not download when manifest has incompatible mods"
    );
}

#[tokio::test]
async fn vanilla_mode_active_refuses_sync_ue4ss() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let mut ledger = DeploymentLedger::default();
    ledger.vanilla_mode = true;
    ledger.save_atomic(&layout.ledger_path()).unwrap();

    let (zip_bytes, sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy"),
        ("ue4ss/UE4SS.dll", b"core"),
    ]);
    let manifest = manifest_with_ue4ss("3.0.1", &sha, None, vec![]);
    let transport = MockDownloadTransport::new(zip_bytes);

    let err = sync_ue4ss(
        &manifest,
        &install,
        &layout,
        &transport,
        None,
        Arc::new(|_| {}),
    )
    .await
    .unwrap_err();

    assert!(matches!(err, Ue4ssSyncError::VanillaModeActive));
    assert_eq!(transport.call_count(), 0);
}

#[tokio::test]
async fn deploy_failure_during_v1_to_v2_update_rolls_back_to_v1_with_ledger_unchanged() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    // 1. Install v1 (2.5.2) cleanly
    let (v1_bytes, v1_sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-v1"),
        ("ue4ss/UE4SS.dll", b"core-v1"),
        ("ue4ss/v1_only.dll", b"only-v1"),
        ("ue4ss/UE4SS-settings.ini", b"[General]\nConsoleEnabled = 0\n"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);
    let manifest_v1 = manifest_with_ue4ss("2.5.2", &v1_sha, None, vec![]);
    sync_ue4ss(
        &manifest_v1,
        &install,
        &layout,
        &MockDownloadTransport::new(v1_bytes),
        None,
        Arc::new(|_| {}),
    )
    .await
    .unwrap();

    // Customize settings & deploy Lua mod
    let custom_settings = b"[General]\nConsoleEnabled = 1\n";
    fs::write(install.ue4ss_dir.join("UE4SS-settings.ini"), custom_settings).unwrap();

    let staged_lua = layout.staged_dir("tactical-hud", "1.0.0");
    fs::create_dir_all(staged_lua.join("TacticalHud/scripts")).unwrap();
    fs::write(staged_lua.join("TacticalHud/scripts/main.lua"), b"-- hud").unwrap();
    {
        let mut ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
        deploy_lua_mod(
            &install,
            &layout,
            &LuaModSpec {
                staged_dir: &staged_lua,
                from: Path::new("TacticalHud"),
                mod_folder_name: "TacticalHud",
                mod_id: "tactical-hud",
                enable_in_mods_txt: true,
            },
            &mut ledger,
        )
        .unwrap();
        ledger.save_atomic(&layout.ledger_path()).unwrap();
    }

    let ledger_before = DeploymentLedger::load(&layout.ledger_path()).unwrap();

    // 2. Place a regular file at ue4ss/blocker so deploying ue4ss/blocker/fail.dll fails
    //    AFTER dwmapi.dll and ue4ss/a_v2_only.dll have already been written!
    fs::write(install.ue4ss_dir.join("blocker"), b"not-a-directory").unwrap();

    let (v2_bytes, v2_sha) = build_zip_bytes(&[
        ("dwmapi.dll", b"proxy-v2-partial"),
        ("ue4ss/a_v2_only.dll", b"v2-partial"),
        ("ue4ss/blocker/fail.dll", b"cannot-create-parent-dir"),
        ("ue4ss/UE4SS.dll", b"core-v2"),
        ("ue4ss/Mods/mods.txt", b"BPModLoaderMod : 1\nKeybinds : 1\n"),
    ]);
    let manifest_v2 = manifest_with_ue4ss("3.0.1", &v2_sha, None, vec![]);
    let progress_log: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let progress_log = progress_log.clone();
        Arc::new(move |p: ModUpdateProgress| {
            progress_log.lock().unwrap().push(p);
        })
    };

    let err = sync_ue4ss(
        &manifest_v2,
        &install,
        &layout,
        &MockDownloadTransport::new(v2_bytes),
        None,
        sink,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(err, Ue4ssSyncError::Deploy(_)),
        "expected Deploy error, got: {err:?}"
    );

    // Verify exact rollback to v1
    let win64_dir = install.ue4ss_dir.parent().unwrap();
    assert_eq!(fs::read(win64_dir.join("dwmapi.dll")).unwrap(), b"proxy-v1");
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS.dll")).unwrap(),
        b"core-v1"
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("v1_only.dll")).unwrap(),
        b"only-v1"
    );
    assert!(
        !install.ue4ss_dir.join("a_v2_only.dll").exists(),
        "partially written v2-only file must be removed on rollback"
    );

    // Custom settings, Lua mod, and mods.txt preserved
    assert_eq!(
        fs::read(install.ue4ss_dir.join("UE4SS-settings.ini")).unwrap(),
        custom_settings
    );
    assert_eq!(
        fs::read(install.ue4ss_dir.join("Mods/TacticalHud/scripts/main.lua")).unwrap(),
        b"-- hud"
    );
    let mods = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods.is_enabled("TacticalHud"), Some(true));

    // Deployment Ledger on disk is completely unchanged
    let ledger_after = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(ledger_after, ledger_before);

    // Failed progress event was emitted
    assert!(
        progress_log
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.mod_id == UE4SS_MOD_ID && p.stage == ModUpdateStage::Failed),
        "expected Failed progress event on deploy failure"
    );
}
