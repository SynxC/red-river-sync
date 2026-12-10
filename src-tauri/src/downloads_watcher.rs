use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::downloader::ProgressSink;
use crate::intake::{ingest_dropped_archive_with_progress, IntakeError, IntakeResult};
use crate::layout::AppDataLayout;
use crate::ledger::with_locked_ledger;
use crate::manifest::SquadPackManifest;
use crate::platform::GameInstall;
use crate::staging::sha256_file;

pub const DOWNLOADS_WATCHER_EVENT: &str = "downloads-watcher-event";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DownloadsWatcherEvent {
    MatchedFound {
        mod_id: String,
        archive_path: String,
    },
    MatchedIngested {
        mod_id: String,
        archive_path: String,
        result: IntakeResult,
    },
    MatchedFailed {
        mod_id: String,
        archive_path: String,
        error: String,
    },
    WatchDirUnavailable {
        path: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadsWatcherStatus {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watched_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Error)]
pub enum DownloadsWatcherError {
    #[error("Downloads directory '{path}' is unavailable: {reason}")]
    DirectoryUnavailable { path: String, reason: String },
    #[error("failed to spawn Downloads watcher thread: {0}")]
    SpawnFailed(String),
}

pub trait DownloadsWatcherSink: Send + Sync {
    fn emit(&self, event: DownloadsWatcherEvent);
}

impl DownloadsWatcherSink for tauri::AppHandle {
    fn emit(&self, event: DownloadsWatcherEvent) {
        let _ = tauri::Emitter::emit(self, DOWNLOADS_WATCHER_EVENT, event);
    }
}

impl<F> DownloadsWatcherSink for F
where
    F: Fn(DownloadsWatcherEvent) + Send + Sync,
{
    fn emit(&self, event: DownloadsWatcherEvent) {
        self(event);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WatcherConfig {
    pub poll_interval: Duration,
    pub stability_window: Duration,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(400),
            stability_window: Duration::from_millis(500),
        }
    }
}

/// Configuration bundle for starting a `Downloads` folder watcher session.
pub struct DownloadsWatcherParams {
    pub watch_dir: PathBuf,
    pub manifest: SquadPackManifest,
    pub queued_mod_ids: Vec<String>,
    pub install: GameInstall,
    pub layout: AppDataLayout,
    pub config: WatcherConfig,
    pub event_sink: Arc<dyn DownloadsWatcherSink>,
    pub progress_sink: Arc<dyn ProgressSink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileSignature {
    len: u64,
    modified: Option<SystemTime>,
}

struct PendingCandidate {
    signature: FileSignature,
    stable_since: Instant,
}

/// Resolves the Downloads folder to watch during an **Update Queue** session,
/// preferring a non-empty user override from `AppSettings` over the OS default.
pub fn resolve_downloads_dir(
    override_path: Option<&str>,
    os_default: Option<PathBuf>,
) -> Option<PathBuf> {
    override_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or(os_default)
}

/// Returns `true` only for completed `.zip`, `.7z`, or `.rar` archive paths,
/// explicitly rejecting in-progress browser temp files (`.crdownload`, `.part`, `.tmp`).
pub fn is_supported_archive_path(path: &Path) -> bool {
    let ext = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ext.to_ascii_lowercase(),
        None => return false,
    };

    if matches!(ext.as_str(), "crdownload" | "part" | "tmp") {
        return false;
    }

    matches!(ext.as_str(), "zip" | "7z" | "rar")
}

/// Handle to a running `Downloads` folder watcher thread.
/// Calling [`stop`](Self::stop) or dropping the handle signals the watcher to exit cleanly.
pub struct DownloadsWatcherHandle {
    stop_tx: Option<mpsc::Sender<()>>,
    join_handle: Option<JoinHandle<()>>,
    watched_dir: PathBuf,
    target_hashes: Arc<Mutex<HashMap<String, String>>>,
}

impl std::fmt::Debug for DownloadsWatcherHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadsWatcherHandle")
            .field("watched_dir", &self.watched_dir)
            .field("running", &self.join_handle.is_some())
            .finish()
    }
}

impl DownloadsWatcherHandle {
    /// Removes a **Mod Entry** from the active watcher target set (e.g. when skipped
    /// or completed via drag-and-drop / `nxm://`) so a subsequent download is ignored.
    pub fn untrack_mod(&self, mod_id: &str) {
        let mut hashes = self.target_hashes.lock().unwrap_or_else(|e| e.into_inner());
        hashes.retain(|_, id| id != mod_id);
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DownloadsWatcherHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn snapshot_directory(dir: &Path) -> Result<HashMap<PathBuf, FileSignature>, String> {
    let entries = fs::read_dir(dir).map_err(|err| err.to_string())?;
    let mut map = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_supported_archive_path(&path) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                map.insert(
                    path,
                    FileSignature {
                        len: meta.len(),
                        modified: meta.modified().ok(),
                    },
                );
            }
        }
    }
    Ok(map)
}

fn is_file_readable(path: &Path) -> bool {
    File::open(path).is_ok()
}

/// Starts watching `params.watch_dir` for newly completed `.zip`/`.7z`/`.rar` archives
/// whose SHA-256 matches any queued **Mod Entry** in `params.manifest`.
pub fn start_downloads_watcher(
    params: DownloadsWatcherParams,
) -> Result<DownloadsWatcherHandle, DownloadsWatcherError> {
    if !params.watch_dir.is_dir() {
        return Err(DownloadsWatcherError::DirectoryUnavailable {
            path: params.watch_dir.to_string_lossy().into_owned(),
            reason: "directory does not exist or is not a folder".to_string(),
        });
    }

    let initial_snapshot = snapshot_directory(&params.watch_dir).map_err(|reason| {
        DownloadsWatcherError::DirectoryUnavailable {
            path: params.watch_dir.to_string_lossy().into_owned(),
            reason,
        }
    })?;

    let queued_set: HashSet<String> = params.queued_mod_ids.iter().cloned().collect();
    let mut hashes = HashMap::new();
    for entry in &params.manifest.mods {
        if queued_set.contains(&entry.id) {
            hashes.insert(entry.sha256.trim().to_ascii_lowercase(), entry.id.clone());
        }
    }
    let target_hashes = Arc::new(Mutex::new(hashes));
    let thread_hashes = target_hashes.clone();

    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let watched_dir = params.watch_dir.clone();

    let join_handle = thread::Builder::new()
        .name("downloads-watcher".to_string())
        .spawn(move || {
            run_watcher_loop(params, thread_hashes, initial_snapshot, stop_rx);
        })
        .map_err(|err| DownloadsWatcherError::SpawnFailed(err.to_string()))?;

    Ok(DownloadsWatcherHandle {
        stop_tx: Some(stop_tx),
        join_handle: Some(join_handle),
        watched_dir,
        target_hashes,
    })
}

fn run_watcher_loop(
    params: DownloadsWatcherParams,
    target_hashes: Arc<Mutex<HashMap<String, String>>>,
    mut processed: HashMap<PathBuf, FileSignature>,
    stop_rx: mpsc::Receiver<()>,
) {
    let mut candidates: HashMap<PathBuf, PendingCandidate> = HashMap::new();

    loop {
        match stop_rx.recv_timeout(params.config.poll_interval) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        if target_hashes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            continue;
        }

        let current_files = match snapshot_directory(&params.watch_dir) {
            Ok(map) => map,
            Err(reason) => {
                params
                    .event_sink
                    .emit(DownloadsWatcherEvent::WatchDirUnavailable {
                        path: params.watch_dir.to_string_lossy().into_owned(),
                        reason,
                    });
                break;
            }
        };

        // Prune candidates that vanished (e.g. deleted or renamed away).
        candidates.retain(|path, _| current_files.contains_key(path));

        let now = Instant::now();
        let mut ready_paths: Vec<(PathBuf, FileSignature)> = Vec::new();

        for (path, sig) in current_files {
            if sig.len == 0 {
                continue;
            }
            if processed.get(&path) == Some(&sig) {
                continue;
            }

            match candidates.get_mut(&path) {
                Some(pending) => {
                    if pending.signature != sig {
                        pending.signature = sig;
                        pending.stable_since = now;
                    } else if now.duration_since(pending.stable_since)
                        >= params.config.stability_window
                        && is_file_readable(&path)
                    {
                        ready_paths.push((path.clone(), sig));
                    }
                }
                None => {
                    candidates.insert(
                        path,
                        PendingCandidate {
                            signature: sig,
                            stable_since: now,
                        },
                    );
                }
            }
        }

        for (path, sig) in ready_paths {
            if stop_rx.try_recv().is_ok() {
                return;
            }

            candidates.remove(&path);

            let actual_sha = match sha256_file(&path) {
                Ok(hash) => hash,
                Err(_) => continue,
            };

            processed.insert(path.clone(), sig);

            let matched_mod_id = {
                let hashes = target_hashes.lock().unwrap_or_else(|e| e.into_inner());
                hashes.get(&actual_sha).cloned()
            };

            let Some(matched_mod_id) = matched_mod_id else {
                continue;
            };

            let archive_path_str = path.to_string_lossy().into_owned();
            params
                .event_sink
                .emit(DownloadsWatcherEvent::MatchedFound {
                    mod_id: matched_mod_id.clone(),
                    archive_path: archive_path_str.clone(),
                });

            let ingest_outcome: Result<IntakeResult, String> =
                with_locked_ledger(&params.layout.ledger_path(), |ledger| {
                    ingest_dropped_archive_with_progress(
                        &path,
                        &params.manifest,
                        &params.install,
                        &params.layout,
                        ledger,
                        params.progress_sink.as_ref(),
                    )
                })
                .map_err(|err: IntakeError| err.to_string());

            match ingest_outcome {
                Ok(result) => {
                    target_hashes
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&actual_sha);
                    params
                        .event_sink
                        .emit(DownloadsWatcherEvent::MatchedIngested {
                            mod_id: matched_mod_id,
                            archive_path: archive_path_str,
                            result,
                        });
                }
                Err(error) => {
                    params
                        .event_sink
                        .emit(DownloadsWatcherEvent::MatchedFailed {
                            mod_id: matched_mod_id,
                            archive_path: archive_path_str,
                            error,
                        });
                }
            }
        }
    }
}
