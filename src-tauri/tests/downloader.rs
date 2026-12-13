use std::collections::VecDeque;
use std::fs::{self, File};
use std::future::Future;
use std::io::Write;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::downloader::{
    download_to_archives_with_transport, ByteChunkStream, DownloadError, DownloadStreamResponse,
    DownloadTransport, ModUpdateProgress, ModUpdateStage, ReqwestDownloadTransport,
};
use red_river_sync_lib::intake::{
    download_and_deploy_mod, ingest_dropped_archive_with_progress,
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

struct StubChunkStream {
    chunks: VecDeque<Result<Vec<u8>, DownloadError>>,
}

impl StubChunkStream {
    fn from_results(chunks: Vec<Result<Vec<u8>, DownloadError>>) -> Self {
        Self {
            chunks: chunks.into_iter().collect(),
        }
    }
}

impl ByteChunkStream for StubChunkStream {
    fn next_chunk<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DownloadError>> + Send + 'a>> {
        let next = self.chunks.pop_front();
        Box::pin(async move {
            match next {
                Some(Ok(bytes)) => Ok(Some(bytes)),
                Some(Err(err)) => Err(err),
                None => Ok(None),
            }
        })
    }
}

struct StubDownloadTransport {
    status: u16,
    content_length: Option<u64>,
    chunks: Mutex<Vec<Result<Vec<u8>, DownloadError>>>,
}

impl StubDownloadTransport {
    fn ok_chunks(chunks: Vec<Vec<u8>>, content_length: Option<u64>) -> Self {
        Self {
            status: 200,
            content_length,
            chunks: Mutex::new(chunks.into_iter().map(Ok).collect()),
        }
    }

    fn with_results(
        status: u16,
        content_length: Option<u64>,
        chunks: Vec<Result<Vec<u8>, DownloadError>>,
    ) -> Self {
        Self {
            status,
            content_length,
            chunks: Mutex::new(chunks),
        }
    }
}

impl DownloadTransport for StubDownloadTransport {
    fn get_stream<'a>(
        &'a self,
        _url: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<DownloadStreamResponse, DownloadError>> + Send + 'a>>
    {
        let status = self.status;
        let content_length = self.content_length;
        let chunks = std::mem::take(&mut *self.chunks.lock().unwrap());
        Box::pin(async move {
            Ok(DownloadStreamResponse {
                status,
                content_length,
                stream: Box::new(StubChunkStream::from_results(chunks)),
            })
        })
    }
}

#[tokio::test]
async fn chunked_download_writes_exact_bytes_and_emits_downloading_then_verifying() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let chunk1 = b"red-river-".to_vec();
    let chunk2 = b"streaming-".to_vec();
    let chunk3 = b"mod-archive-bytes".to_vec();
    let expected_bytes = [chunk1.as_slice(), chunk2.as_slice(), chunk3.as_slice()].concat();

    // Precompute expected SHA-256 via a reference file.
    let ref_file = tmp.path().join("ref.bin");
    fs::write(&ref_file, &expected_bytes).unwrap();
    let expected_sha = sha256_file(&ref_file).unwrap();

    let transport = StubDownloadTransport::ok_chunks(
        vec![chunk1, chunk2, chunk3],
        Some(expected_bytes.len() as u64),
    );
    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let downloaded = download_to_archives_with_transport(
        "https://cdn.example.invalid/mod.zip",
        Some(&expected_sha),
        "tactical-optics",
        &layout,
        &transport,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .await
    .expect("chunked download should succeed");

    assert_eq!(downloaded.sha256, expected_sha);
    assert_eq!(downloaded.bytes_written, expected_bytes.len() as u64);
    assert_eq!(downloaded.total_bytes, Some(expected_bytes.len() as u64));
    assert_eq!(downloaded.path, layout.archives_dir().join(&expected_sha));
    assert_eq!(fs::read(&downloaded.path).unwrap(), expected_bytes);

    // No leftover temp files in archives/
    let entries: Vec<_> = fs::read_dir(layout.archives_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec![expected_sha.clone()]);

    let recorded = events.lock().unwrap().clone();
    assert!(!recorded.is_empty());
    assert!(recorded.iter().all(|e| e.mod_id == "tactical-optics"));
    assert_eq!(recorded.first().unwrap().stage, ModUpdateStage::Downloading);
    assert_eq!(recorded.last().unwrap().stage, ModUpdateStage::Verifying);
    assert_eq!(
        recorded.last().unwrap().downloaded_bytes,
        expected_bytes.len() as u64
    );
}

#[tokio::test]
async fn sha256_mismatch_deletes_temp_file_errors_and_emits_failed() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let payload = b"wrong-archive-version-bytes".to_vec();
    let expected_sha = "0".repeat(64);
    let transport = StubDownloadTransport::ok_chunks(vec![payload.clone()], Some(payload.len() as u64));

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let err = download_to_archives_with_transport(
        "https://cdn.example.invalid/wrong.zip",
        Some(&expected_sha),
        "armor-plates",
        &layout,
        &transport,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .await
    .expect_err("mismatched SHA-256 should fail");

    assert!(
        matches!(err, DownloadError::HashMismatch { ref mod_id, .. } if mod_id == "armor-plates"),
        "expected HashMismatch, got: {err:?}"
    );
    assert!(
        err.to_string().contains("pinned Squad Pack version"),
        "error message should explain pinned version mismatch: {err}"
    );

    // archives/ must contain no temp files or unverified archive
    let remaining: Vec<_> = fs::read_dir(layout.archives_dir())
        .unwrap()
        .collect();
    assert!(
        remaining.is_empty(),
        "archives/ should be empty after SHA-256 mismatch, found {remaining:?}"
    );

    let stages: Vec<ModUpdateStage> = events.lock().unwrap().iter().map(|e| e.stage).collect();
    assert_eq!(stages.first(), Some(&ModUpdateStage::Downloading));
    assert!(stages.contains(&ModUpdateStage::Verifying));
    assert_eq!(stages.last(), Some(&ModUpdateStage::Failed));
    assert!(events.lock().unwrap().last().unwrap().message.is_some());
}

#[tokio::test]
async fn mid_stream_failure_deletes_temp_file_and_emits_failed() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let transport = StubDownloadTransport::with_results(
        200,
        Some(1024),
        vec![
            Ok(b"partial-chunk-1".to_vec()),
            Ok(b"partial-chunk-2".to_vec()),
            Err(DownloadError::Stream("connection reset by peer".into())),
        ],
    );

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let err = download_to_archives_with_transport(
        "https://cdn.example.invalid/flaky.zip",
        None,
        "flaky-mod",
        &layout,
        &transport,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .await
    .expect_err("mid-stream error should fail");

    assert!(matches!(err, DownloadError::Stream(_)));

    let remaining: Vec<_> = fs::read_dir(layout.archives_dir())
        .unwrap()
        .collect();
    assert!(
        remaining.is_empty(),
        "no temp file should remain after mid-stream failure, found {remaining:?}"
    );

    let recorded = events.lock().unwrap().clone();
    assert_eq!(recorded.first().unwrap().stage, ModUpdateStage::Downloading);
    assert_eq!(recorded.last().unwrap().stage, ModUpdateStage::Failed);
    assert_eq!(
        recorded.last().unwrap().downloaded_bytes,
        (b"partial-chunk-1".len() + b"partial-chunk-2".len()) as u64
    );
}

#[tokio::test]
async fn http_error_status_fails_without_leaving_temp_files() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let transport = StubDownloadTransport::with_results(410, None, vec![]);
    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let err = download_to_archives_with_transport(
        "https://cdn.example.invalid/expired.zip",
        None,
        "expired-mod",
        &layout,
        &transport,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .await
    .expect_err("HTTP 410 should fail");

    assert!(matches!(err, DownloadError::HttpStatus { status: 410 }));
    assert!(!layout.archives_dir().exists());
    let recorded = events.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].stage, ModUpdateStage::Failed);
}

#[tokio::test]
async fn downloading_progress_events_are_throttled_for_many_tiny_chunks() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // 500 chunks of 1 byte each out of 100_000 bytes -> each chunk is 0.001%,
    // total is 0.5% (< 1%), and completes in < 250ms, so intermediate chunks
    // must be throttled down to just the initial 0-byte and final 500-byte events.
    let chunks: Vec<Vec<u8>> = (0..500).map(|_| vec![b'x']).collect();
    let transport = StubDownloadTransport::ok_chunks(chunks, Some(100_000));

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let downloaded = download_to_archives_with_transport(
        "https://cdn.example.invalid/many-chunks.bin",
        None,
        "throttled-mod",
        &layout,
        &transport,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .await
    .expect("download should succeed");

    assert_eq!(downloaded.bytes_written, 500);

    let recorded = events.lock().unwrap().clone();
    let downloading_events: Vec<_> = recorded
        .iter()
        .filter(|e| e.stage == ModUpdateStage::Downloading)
        .collect();
    assert!(
        downloading_events.len() <= 3,
        "expected throttled downloading events, got {}",
        downloading_events.len()
    );
    assert_eq!(downloading_events.first().unwrap().downloaded_bytes, 0);
    assert_eq!(downloading_events.last().unwrap().downloaded_bytes, 500);
    assert_eq!(recorded.last().unwrap().stage, ModUpdateStage::Verifying);
}

fn build_test_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (name, content) in entries {
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(content).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

#[tokio::test]
async fn full_download_and_deploy_emits_progress_stages_in_order() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let source_zip = tmp.path().join("optics.zip");
    build_test_zip(&source_zip, &[("paks/Optics_P.pak", b"optics-pak-data")]);
    let zip_bytes = fs::read(&source_zip).unwrap();
    let expected_sha = sha256_file(&source_zip).unwrap();

    let mid = zip_bytes.len() / 2;
    let transport = StubDownloadTransport::ok_chunks(
        vec![zip_bytes[..mid].to_vec(), zip_bytes[mid..].to_vec()],
        Some(zip_bytes.len() as u64),
    );

    let mod_entry = ModEntry {
        id: "tactical-optics".into(),
        name: "Tactical Optics".into(),
        author: "Modder".into(),
        version: "1.2.0".into(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 101,
            file_id: 202,
        },
        sha256: expected_sha.clone(),
        install_rules: vec![InstallRule {
            from: "paks".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    };

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let result = download_and_deploy_mod(
        "https://cdn.example.invalid/optics.zip",
        mod_entry,
        install.clone(),
        layout.clone(),
        &transport,
        Arc::new(move |event: ModUpdateProgress| {
            events_sink.lock().unwrap().push(event);
        }),
    )
    .await
    .expect("download and deploy should succeed");

    assert_eq!(result.mod_id, "tactical-optics");
    assert_eq!(result.sha256, expected_sha);
    assert_eq!(
        fs::read(install.paks_dir.join("Optics_P.pak")).unwrap(),
        b"optics-pak-data"
    );

    let ledger = DeploymentLedger::load(&layout.ledger_path()).unwrap();
    assert_eq!(ledger.mods["tactical-optics"].version, "1.2.0");

    // Deduplicate consecutive stages to verify exact stage ordering.
    let mut distinct_stages: Vec<ModUpdateStage> = Vec::new();
    for event in events.lock().unwrap().iter() {
        assert_eq!(event.mod_id, "tactical-optics");
        if distinct_stages.last() != Some(&event.stage) {
            distinct_stages.push(event.stage);
        }
    }
    assert_eq!(
        distinct_stages,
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
async fn deploy_failure_after_download_emits_failed_stage_with_message() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Valid SHA-256, but not a valid archive format -> fails during Extracting.
    let bad_payload = b"not-a-real-zip-or-7z-archive".to_vec();
    let ref_file = tmp.path().join("bad.bin");
    fs::write(&ref_file, &bad_payload).unwrap();
    let expected_sha = sha256_file(&ref_file).unwrap();

    let transport =
        StubDownloadTransport::ok_chunks(vec![bad_payload.clone()], Some(bad_payload.len() as u64));

    let mod_entry = ModEntry {
        id: "corrupt-mod".into(),
        name: "Corrupt Mod".into(),
        author: "Modder".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 102,
            file_id: 203,
        },
        sha256: expected_sha,
        install_rules: vec![InstallRule {
            from: "paks".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    };

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let err = download_and_deploy_mod(
        "https://cdn.example.invalid/corrupt.zip",
        mod_entry,
        install,
        layout,
        &transport,
        Arc::new(move |event: ModUpdateProgress| {
            events_sink.lock().unwrap().push(event);
        }),
    )
    .await
    .expect_err("corrupt archive should fail during extraction");

    assert!(err.to_string().contains("staging failed"));

    let mut distinct_stages: Vec<ModUpdateStage> = Vec::new();
    for event in events.lock().unwrap().iter() {
        if distinct_stages.last() != Some(&event.stage) {
            distinct_stages.push(event.stage);
        }
    }
    assert_eq!(
        distinct_stages,
        vec![
            ModUpdateStage::Downloading,
            ModUpdateStage::Verifying,
            ModUpdateStage::Extracting,
            ModUpdateStage::Failed,
        ]
    );
    assert!(events.lock().unwrap().last().unwrap().message.is_some());
}

struct HangingAfterFirstChunkStream {
    sent_first: bool,
    first_chunk_written: Arc<tokio::sync::Notify>,
}

impl ByteChunkStream for HangingAfterFirstChunkStream {
    fn next_chunk<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DownloadError>> + Send + 'a>> {
        if !self.sent_first {
            self.sent_first = true;
            let notify = self.first_chunk_written.clone();
            Box::pin(async move {
                notify.notify_one();
                Ok(Some(b"partial-bytes-before-cancel".to_vec()))
            })
        } else {
            Box::pin(std::future::pending())
        }
    }
}

struct HangingTransport {
    first_chunk_written: Arc<tokio::sync::Notify>,
}

impl DownloadTransport for HangingTransport {
    fn get_stream<'a>(
        &'a self,
        _url: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<DownloadStreamResponse, DownloadError>> + Send + 'a>>
    {
        let notify = self.first_chunk_written.clone();
        Box::pin(async move {
            Ok(DownloadStreamResponse {
                status: 200,
                content_length: Some(4096),
                stream: Box::new(HangingAfterFirstChunkStream {
                    sent_first: false,
                    first_chunk_written: notify,
                }),
            })
        })
    }
}

#[tokio::test]
async fn cancelling_in_flight_download_deletes_temp_file() {
    let tmp = tempdir().unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));
    let first_chunk_written = Arc::new(tokio::sync::Notify::new());
    let transport = Arc::new(HangingTransport {
        first_chunk_written: first_chunk_written.clone(),
    });

    let layout_clone = layout.clone();
    let handle = tokio::spawn(async move {
        let _ = download_to_archives_with_transport(
            "https://cdn.example.invalid/slow.zip",
            None,
            "cancelled-mod",
            &layout_clone,
            transport.as_ref(),
            &|_| {},
        )
        .await;
    });

    first_chunk_written.notified().await;
    // Yield once so the spawned task writes the chunk and awaits the next chunk.
    tokio::task::yield_now().await;
    handle.abort();
    let _ = handle.await;

    let remaining: Vec<_> = fs::read_dir(layout.archives_dir())
        .unwrap()
        .collect();
    assert!(
        remaining.is_empty(),
        "temp file must be deleted when download task is cancelled, found {remaining:?}"
    );
}

#[tokio::test]
async fn real_reqwest_transport_streams_large_archive_over_local_http_without_blocking_runtime() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Build a 4 MiB uncompressed zip (like real UE4 .pak archives) so reqwest receives many TCP chunks.
    let large_pak: Vec<u8> = (0..(4 * 1024 * 1024))
        .map(|i| ((i * 31 + 17) % 251) as u8)
        .collect();
    let source_zip = tmp.path().join("large_mod.zip");
    {
        let file = File::create(&source_zip).expect("create zip");
        let mut writer = ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("paks/LargeMod_P.pak", options)
            .expect("start zip entry");
        writer.write_all(&large_pak).expect("write zip entry");
        writer.finish().expect("finish zip");
    }
    let zip_bytes = fs::read(&source_zip).unwrap();
    let expected_sha = sha256_file(&source_zip).unwrap();
    let total_len = zip_bytes.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_bytes = zip_bytes.clone();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req_buf = [0u8; 1024];
        let _ = socket.read(&mut req_buf).await.unwrap();

        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n",
            server_bytes.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();

        // Stream in 128 KiB chunks with tiny yields to simulate real network arrival.
        for chunk in server_bytes.chunks(128 * 1024) {
            socket.write_all(chunk).await.unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let _ = socket.shutdown().await;
    });

    // Concurrently tick a task on the same runtime to prove the async loop isn't starved.
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_bg = ticks.clone();
    let ticker = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            ticks_bg.fetch_add(1, Ordering::Relaxed);
        }
    });

    let mod_entry = ModEntry {
        id: "large-mod".into(),
        name: "Large Mod".into(),
        author: "Tester".into(),
        version: "1.0.0".into(),
        enabled: true,
        optional: false,
        load_order: 1,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 999,
            file_id: 1001,
        },
        sha256: expected_sha.clone(),
        install_rules: vec![InstallRule {
            from: "paks".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    };

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();

    let transport = ReqwestDownloadTransport::new().unwrap();
    let url = format!("http://{addr}/large_mod.zip");
    let result = download_and_deploy_mod(
        &url,
        mod_entry,
        install.clone(),
        layout.clone(),
        &transport,
        Arc::new(move |event: ModUpdateProgress| {
            events_sink.lock().unwrap().push(event);
        }),
    )
    .await
    .expect("local HTTP streaming download & deploy should succeed");

    ticker.abort();
    server.await.unwrap();

    assert_eq!(result.sha256, expected_sha);
    assert_eq!(
        fs::read(install.paks_dir.join("LargeMod_P.pak")).unwrap(),
        large_pak
    );
    assert!(
        ticks.load(Ordering::Relaxed) > 0,
        "runtime should remain responsive while streaming & verifying"
    );

    let recorded = events.lock().unwrap().clone();
    let downloading_events: Vec<_> = recorded
        .iter()
        .filter(|e| e.stage == ModUpdateStage::Downloading)
        .collect();
    assert!(
        downloading_events.len() >= 5,
        "expected multiple live downloading progress events, got {}",
        downloading_events.len()
    );
    assert_eq!(downloading_events.first().unwrap().downloaded_bytes, 0);
    assert_eq!(
        downloading_events.last().unwrap().downloaded_bytes,
        total_len as u64
    );
    assert_eq!(
        downloading_events.last().unwrap().total_bytes,
        Some(total_len as u64)
    );

    let mut distinct_stages: Vec<ModUpdateStage> = Vec::new();
    for event in &recorded {
        if distinct_stages.last() != Some(&event.stage) {
            distinct_stages.push(event.stage);
        }
    }
    assert_eq!(
        distinct_stages,
        vec![
            ModUpdateStage::Downloading,
            ModUpdateStage::Verifying,
            ModUpdateStage::Extracting,
            ModUpdateStage::Deploying,
            ModUpdateStage::Done,
        ]
    );
}

#[test]
fn dropped_archive_intake_emits_verifying_extracting_deploying_done_progress() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("steam")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let dropped_zip = tmp.path().join("manual_mod.zip");
    build_test_zip(&dropped_zip, &[("paks/Manual_P.pak", b"manual-pak-data")]);
    let expected_sha = sha256_file(&dropped_zip).unwrap();

    let manifest = SquadPackManifest {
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
        mods: vec![ModEntry {
            id: "manual-mod".into(),
            name: "Manual Mod".into(),
            author: "Modder".into(),
            version: "1.0.0".into(),
            enabled: true,
            optional: false,
            load_order: 10,
            requires_merge: false,
            source: ModSource::Nexus {
                game_domain: "incursionredriver".into(),
                mod_id: 555,
                file_id: 666,
            },
            sha256: expected_sha,
            install_rules: vec![InstallRule {
                from: "paks".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            configs: vec![],
            expected_files: vec![],
            ue4ss_requirement: None,
        }],
    };

    let events: Arc<Mutex<Vec<ModUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let mut ledger = DeploymentLedger::default();

    let result = ingest_dropped_archive_with_progress(
        &dropped_zip,
        &manifest,
        &install,
        &layout,
        &mut ledger,
        &move |event| {
            events_sink.lock().unwrap().push(event);
        },
    )
    .expect("dropped archive should ingest cleanly");

    assert_eq!(result.mod_id, "manual-mod");
    let stages: Vec<ModUpdateStage> = events.lock().unwrap().iter().map(|e| e.stage).collect();
    assert_eq!(
        stages,
        vec![
            ModUpdateStage::Verifying,
            ModUpdateStage::Extracting,
            ModUpdateStage::Deploying,
            ModUpdateStage::Done,
        ]
    );
}


