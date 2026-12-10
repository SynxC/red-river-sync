use std::fs::{self, File};
use std::future::Future;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use reqwest::header::USER_AGENT;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::layout::AppDataLayout;
use crate::staging::{sha256_file, StagingError};

pub const MOD_UPDATE_PROGRESS_EVENT: &str = "mod-update-progress";

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const DEFAULT_USER_AGENT: &str = "red-river-sync/0.1";
const PROGRESS_THROTTLE_INTERVAL: Duration = Duration::from_millis(250);
static DOWNLOAD_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModUpdateStage {
    Downloading,
    Verifying,
    Extracting,
    Deploying,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModUpdateProgress {
    pub mod_id: String,
    pub stage: ModUpdateStage,
    pub downloaded_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl ModUpdateProgress {
    pub fn new(
        mod_id: impl Into<String>,
        stage: ModUpdateStage,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        message: Option<String>,
    ) -> Self {
        Self {
            mod_id: mod_id.into(),
            stage,
            downloaded_bytes,
            total_bytes,
            message,
        }
    }
}

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("failed to initialize HTTP client: {0}")]
    ClientInit(String),
    #[error("download request failed: {0}")]
    Network(String),
    #[error("download failed with HTTP status {status}")]
    HttpStatus { status: u16 },
    #[error("download stream interrupted: {0}")]
    Stream(String),
    #[error(
        "downloaded archive for '{mod_id}' did not match the pinned Squad Pack version (expected SHA-256 {expected}, got {actual})"
    )]
    HashMismatch {
        mod_id: String,
        expected: String,
        actual: String,
    },
    #[error("failed to hash downloaded archive: {0}")]
    Hashing(#[from] StagingError),
    #[error("I/O error while saving download: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedArchive {
    pub path: PathBuf,
    pub sha256: String,
    pub bytes_written: u64,
    pub total_bytes: Option<u64>,
}

pub trait ByteChunkStream: Send {
    fn next_chunk<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DownloadError>> + Send + 'a>>;
}

pub struct DownloadStreamResponse {
    pub status: u16,
    pub content_length: Option<u64>,
    pub stream: Box<dyn ByteChunkStream>,
}

pub trait DownloadTransport: Send + Sync {
    fn get_stream<'a>(
        &'a self,
        url: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<DownloadStreamResponse, DownloadError>> + Send + 'a>>;
}

struct ReqwestChunkStream(Response);

impl ByteChunkStream for ReqwestChunkStream {
    fn next_chunk<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DownloadError>> + Send + 'a>> {
        Box::pin(async move {
            match self.0.chunk().await {
                Ok(Some(bytes)) => Ok(Some(bytes.to_vec())),
                Ok(None) => Ok(None),
                Err(err) => Err(DownloadError::Stream(err.to_string())),
            }
        })
    }
}

#[derive(Debug, Clone)]
pub struct ReqwestDownloadTransport {
    client: Client,
}

impl ReqwestDownloadTransport {
    pub fn new() -> Result<Self, DownloadError> {
        let client = Client::builder()
            .timeout(DOWNLOAD_TIMEOUT)
            .build()
            .map_err(|err| DownloadError::ClientInit(err.to_string()))?;
        Ok(Self { client })
    }
}

impl DownloadTransport for ReqwestDownloadTransport {
    fn get_stream<'a>(
        &'a self,
        url: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<DownloadStreamResponse, DownloadError>> + Send + 'a>>
    {
        Box::pin(async move {
            let response = self
                .client
                .get(url)
                .header(USER_AGENT, DEFAULT_USER_AGENT)
                .send()
                .await
                .map_err(|err| DownloadError::Network(err.to_string()))?;
            let status = response.status().as_u16();
            let content_length = response.content_length();
            Ok(DownloadStreamResponse {
                status,
                content_length,
                stream: Box::new(ReqwestChunkStream(response)),
            })
        })
    }
}

pub trait ProgressSink: Send + Sync {
    fn emit(&self, progress: ModUpdateProgress);
}

impl ProgressSink for tauri::AppHandle {
    fn emit(&self, progress: ModUpdateProgress) {
        let _ = tauri::Emitter::emit(self, MOD_UPDATE_PROGRESS_EVENT, progress);
    }
}

impl<F> ProgressSink for F
where
    F: Fn(ModUpdateProgress) + Send + Sync,
{
    fn emit(&self, progress: ModUpdateProgress) {
        self(progress);
    }
}

/// Removes a temporary download file on drop unless disarmed after atomic promotion.
struct TempFileGuard {
    path: Option<PathBuf>,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn path(&self) -> &Path {
        self.path
            .as_deref()
            .expect("temp file guard path accessed after disarm")
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

struct ProgressReporter<'a> {
    sink: &'a dyn ProgressSink,
    mod_id: &'a str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    last_emit_at: Instant,
    last_emit_bytes: u64,
    last_emit_percent: u64,
}

impl<'a> ProgressReporter<'a> {
    fn new(sink: &'a dyn ProgressSink, mod_id: &'a str) -> Self {
        Self {
            sink,
            mod_id,
            downloaded_bytes: 0,
            total_bytes: None,
            last_emit_at: Instant::now(),
            last_emit_bytes: 0,
            last_emit_percent: 0,
        }
    }

    fn start_download(&mut self, total_bytes: Option<u64>) {
        self.total_bytes = total_bytes;
        self.emit_stage(ModUpdateStage::Downloading, None);
        self.last_emit_at = Instant::now();
        self.last_emit_bytes = 0;
        self.last_emit_percent = 0;
    }

    fn record_chunk(&mut self, len: u64) {
        self.downloaded_bytes += len;
        let percent_advanced = self
            .total_bytes
            .filter(|&total| total > 0)
            .map(|total| (self.downloaded_bytes * 100 / total) >= self.last_emit_percent + 1)
            .unwrap_or(false);
        let time_elapsed = self.last_emit_at.elapsed() >= PROGRESS_THROTTLE_INTERVAL;

        if percent_advanced || time_elapsed {
            self.emit_stage(ModUpdateStage::Downloading, None);
            self.last_emit_at = Instant::now();
            self.last_emit_bytes = self.downloaded_bytes;
            if let Some(total) = self.total_bytes.filter(|&t| t > 0) {
                self.last_emit_percent = self.downloaded_bytes * 100 / total;
            }
        }
    }

    fn finish_download(&mut self) {
        if self.downloaded_bytes > self.last_emit_bytes {
            self.emit_stage(ModUpdateStage::Downloading, None);
            self.last_emit_bytes = self.downloaded_bytes;
        }
    }

    fn emit_stage(&self, stage: ModUpdateStage, message: Option<String>) {
        self.sink.emit(ModUpdateProgress::new(
            self.mod_id,
            stage,
            self.downloaded_bytes,
            self.total_bytes,
            message,
        ));
    }
}

/// Streams a mod archive from `url` into the `archives/` directory in chunks,
/// optionally verifies its SHA-256 hash against the pinned **Mod Entry** before
/// promoting it to `archives/<sha256>`, and emits throttled `mod-update-progress`
/// events. Temporary files are always deleted on failure, mismatch, or cancellation.
pub async fn download_to_archives(
    url: &str,
    expected_sha256: Option<&str>,
    mod_id: &str,
    layout: &AppDataLayout,
    app: &tauri::AppHandle,
) -> Result<DownloadedArchive, DownloadError> {
    let transport = ReqwestDownloadTransport::new()?;
    download_to_archives_with_transport(url, expected_sha256, mod_id, layout, &transport, app).await
}

pub async fn download_to_archives_with_transport(
    url: &str,
    expected_sha256: Option<&str>,
    mod_id: &str,
    layout: &AppDataLayout,
    transport: &dyn DownloadTransport,
    sink: &dyn ProgressSink,
) -> Result<DownloadedArchive, DownloadError> {
    let mut reporter = ProgressReporter::new(sink, mod_id);
    let result = download_inner(url, expected_sha256, layout, transport, &mut reporter).await;

    if let Err(ref err) = result {
        reporter.emit_stage(ModUpdateStage::Failed, Some(err.to_string()));
    }

    result
}

async fn download_inner(
    url: &str,
    expected_sha256: Option<&str>,
    layout: &AppDataLayout,
    transport: &dyn DownloadTransport,
    reporter: &mut ProgressReporter<'_>,
) -> Result<DownloadedArchive, DownloadError> {
    let mut response = transport.get_stream(url).await?;
    if !(200..300).contains(&response.status) {
        return Err(DownloadError::HttpStatus {
            status: response.status,
        });
    }

    let archives_dir = layout.archives_dir();
    fs::create_dir_all(&archives_dir)?;

    let counter = DOWNLOAD_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = archives_dir.join(format!(
        ".download-{}-{counter}.tmp",
        std::process::id()
    ));
    let mut guard = TempFileGuard::new(temp_path);

    reporter.start_download(response.content_length);

    {
        let file = File::create(guard.path())?;
        let mut writer = BufWriter::new(file);

        while let Some(chunk) = response.stream.next_chunk().await? {
            if chunk.is_empty() {
                continue;
            }
            writer.write_all(&chunk)?;
            reporter.record_chunk(chunk.len() as u64);
        }

        writer.flush()?;
    }

    reporter.finish_download();
    reporter.emit_stage(ModUpdateStage::Verifying, None);

    let hash_path = guard.path().to_path_buf();
    let actual_sha256 = tokio::task::spawn_blocking(move || sha256_file(&hash_path))
        .await
        .map_err(|err| DownloadError::Io(io::Error::other(format!("hash task failed: {err}"))))??;

    if let Some(expected) = expected_sha256 {
        let expected_normalized = expected.trim().to_ascii_lowercase();
        if actual_sha256 != expected_normalized {
            return Err(DownloadError::HashMismatch {
                mod_id: reporter.mod_id.to_string(),
                expected: expected_normalized,
                actual: actual_sha256,
            });
        }
    }

    let final_path = archives_dir.join(&actual_sha256);
    if final_path.is_file() {
        let check_path = final_path.clone();
        let expected_existing = actual_sha256.clone();
        let existing_matches = tokio::task::spawn_blocking(move || {
            sha256_file(&check_path)
                .map(|existing| existing == expected_existing)
                .unwrap_or(false)
        })
        .await
        .map_err(|err| DownloadError::Io(io::Error::other(format!("hash task failed: {err}"))))?;

        if existing_matches {
            // Existing archive in archives/ already matches; let TempFileGuard delete the temp file.
            return Ok(DownloadedArchive {
                path: final_path,
                sha256: actual_sha256,
                bytes_written: reporter.downloaded_bytes,
                total_bytes: reporter.total_bytes,
            });
        }
        fs::remove_file(&final_path)?;
    }

    fs::rename(guard.path(), &final_path)?;
    guard.disarm();

    Ok(DownloadedArchive {
        path: final_path,
        sha256: actual_sha256,
        bytes_written: reporter.downloaded_bytes,
        total_bytes: reporter.total_bytes,
    })
}
