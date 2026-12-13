use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::deploy::ConfigPolicy;
use crate::ledger::{normalize_rel_path, DeployedFile, DeploymentLedger};
use crate::manifest::{ModEntry, SquadPackManifest};
use crate::platform::GameInstall;
use crate::staging::{sha256_file, StagingError};

pub const IRR_MOD_MERGER_MOD_ID: &str = "irr-mod-merger";
pub const MERGED_PAK_BASENAME: &str = "pakchunk999-irrmm_P";

const MERGE_FINGERPRINT_DOMAIN: &str = "red-river-sync:merge-fingerprint:v1";
const MERGED_PAK_EXTENSIONS: &[&str] = &["pak", "ucas", "utoc"];

#[derive(Debug, Error)]
pub enum MergerError {
    #[error("cannot run IRR Mod Merger while Vanilla Mode is active")]
    VanillaModeActive,
    #[error("required .NET 8.0 Runtime is not installed")]
    DotnetRuntimeMissing,
    #[error("IRR Mod Merger executable not found: {0}")]
    MergerExecutableNotFound(PathBuf),
    #[error("IRR Mod Merger exited with non-zero status ({exit_code:?})")]
    NonZeroExit { exit_code: Option<i32> },
    #[error("expected merged archive was not created: {0}")]
    OutputMissing(PathBuf),
    #[error("merged archive was not updated during this run: {0}")]
    OutputNotUpdated(PathBuf),
    #[error("merged output is outside game project directory: {0}")]
    OutsideProjectDir(PathBuf),
    #[error("failed to hash merged output: {0}")]
    Hash(#[from] StagingError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DotnetDetectionSource {
    DotnetCli,
    RuntimeDir,
    Windows,
    Mock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotnetRuntimeStatus {
    pub installed: bool,
    pub detected_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<DotnetDetectionSource>,
}

pub trait DotnetDetector: Send + Sync {
    fn detect_dotnet_8(&self) -> Result<DotnetRuntimeStatus, MergerError>;
}

#[derive(Debug, Clone)]
pub struct MockDotnetDetector {
    status: DotnetRuntimeStatus,
}

impl MockDotnetDetector {
    pub fn new(status: DotnetRuntimeStatus) -> Self {
        Self { status }
    }

    pub fn installed(version: impl Into<String>) -> Self {
        Self {
            status: DotnetRuntimeStatus {
                installed: true,
                detected_versions: vec![version.into()],
                source: Some(DotnetDetectionSource::Mock),
            },
        }
    }

    pub fn missing() -> Self {
        Self {
            status: DotnetRuntimeStatus {
                installed: false,
                detected_versions: Vec::new(),
                source: Some(DotnetDetectionSource::Mock),
            },
        }
    }
}

impl DotnetDetector for MockDotnetDetector {
    fn detect_dotnet_8(&self) -> Result<DotnetRuntimeStatus, MergerError> {
        Ok(self.status.clone())
    }
}

#[cfg(windows)]
pub struct WindowsDotnetDetector;

#[cfg(windows)]
impl DotnetDetector for WindowsDotnetDetector {
    fn detect_dotnet_8(&self) -> Result<DotnetRuntimeStatus, MergerError> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        if let Ok(output) = Command::new("dotnet")
            .arg("--list-runtimes")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let parsed = parse_dotnet_list_runtimes(&stdout);
                if parsed.installed {
                    return Ok(parsed);
                }
            }
        }

        let mut versions = BTreeSet::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(base) = std::env::var(env_key) {
                let dir = PathBuf::from(base)
                    .join("dotnet")
                    .join("shared")
                    .join("Microsoft.NETCore.App");
                let dir_status = detect_dotnet_8_in_dir(&dir);
                for ver in dir_status.detected_versions {
                    versions.insert(ver);
                }
            }
        }

        if !versions.is_empty() {
            return Ok(DotnetRuntimeStatus {
                installed: true,
                detected_versions: versions.into_iter().collect(),
                source: Some(DotnetDetectionSource::RuntimeDir),
            });
        }

        Ok(DotnetRuntimeStatus {
            installed: false,
            detected_versions: Vec::new(),
            source: Some(DotnetDetectionSource::Windows),
        })
    }
}

#[cfg(windows)]
pub fn default_dotnet_detector() -> Box<dyn DotnetDetector> {
    Box::new(WindowsDotnetDetector)
}

#[cfg(not(windows))]
pub fn default_dotnet_detector() -> Box<dyn DotnetDetector> {
    Box::new(MockDotnetDetector::installed("8.0.10"))
}

/// Parses stdout from `dotnet --list-runtimes` and detects installed `.NET 8.x`
/// (`Microsoft.NETCore.App 8.*`) runtimes.
pub fn parse_dotnet_list_runtimes(output: &str) -> DotnetRuntimeStatus {
    let mut versions = BTreeSet::new();

    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(runtime_name) = parts.next() else {
            continue;
        };
        let Some(version) = parts.next() else {
            continue;
        };
        if runtime_name == "Microsoft.NETCore.App" && is_dotnet_8_version(version) {
            versions.insert(version.to_string());
        }
    }

    DotnetRuntimeStatus {
        installed: !versions.is_empty(),
        detected_versions: versions.into_iter().collect(),
        source: Some(DotnetDetectionSource::DotnetCli),
    }
}

/// Scans a `shared/Microsoft.NETCore.App` directory for `8.*` runtime version subdirectories.
pub fn detect_dotnet_8_in_dir(shared_netcore_dir: &Path) -> DotnetRuntimeStatus {
    let mut versions = BTreeSet::new();

    if let Ok(entries) = fs::read_dir(shared_netcore_dir) {
        for entry in entries.flatten() {
            if let Ok(file_type) = entry.file_type() {
                if !file_type.is_dir() {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str() {
                    if is_dotnet_8_version(name) {
                        versions.insert(name.to_string());
                    }
                }
            }
        }
    }

    DotnetRuntimeStatus {
        installed: !versions.is_empty(),
        detected_versions: versions.into_iter().collect(),
        source: Some(DotnetDetectionSource::RuntimeDir),
    }
}

fn is_dotnet_8_version(version: &str) -> bool {
    let Some(rest) = version.strip_prefix("8.") else {
        return false;
    };
    rest.bytes().next().is_some_and(|b| b.is_ascii_digit())
}

/// Computes the deterministic SHA-256 **Merge Fingerprint** for a **Squad Pack**.
///
/// Includes all active **Merge Inputs** (`mod.enabled && mod.requires_merge`) sorted by `mod.id`,
/// their pinned version, archive SHA-256, and sorted **Synced Config** metadata and hashes.
///
/// Returns `None` when there are no active Merge Inputs and `manifest.irr_mod_merger.required` is
/// `false`.
pub fn compute_merge_fingerprint(manifest: &SquadPackManifest) -> Option<String> {
    compute_merge_fingerprint_excluding(manifest, &BTreeSet::new())
}

/// Computes the deterministic SHA-256 **Merge Fingerprint** for a **Squad Pack**,
/// excluding any **Mod Entries** present in `locally_disabled_mods`.
pub fn compute_merge_fingerprint_excluding(
    manifest: &SquadPackManifest,
    locally_disabled_mods: &BTreeSet<String>,
) -> Option<String> {
    let mut active_merge_inputs: Vec<&ModEntry> = manifest
        .mods
        .iter()
        .filter(|m| m.enabled && m.requires_merge && !locally_disabled_mods.contains(&m.id))
        .collect();

    if active_merge_inputs.is_empty() && !manifest.irr_mod_merger.required {
        return None;
    }

    active_merge_inputs.sort_by(|a, b| a.id.cmp(&b.id));

    let mut hasher = Sha256::new();
    hash_field(&mut hasher, MERGE_FINGERPRINT_DOMAIN);
    hash_u64(&mut hasher, active_merge_inputs.len() as u64);

    for mod_entry in active_merge_inputs {
        hash_field(&mut hasher, &mod_entry.id);
        hash_field(&mut hasher, &mod_entry.version);
        hash_field(&mut hasher, &mod_entry.sha256.trim().to_ascii_lowercase());

        let mut sorted_configs: Vec<(String, String, &'static str, String)> = mod_entry
            .configs
            .iter()
            .map(|cfg| {
                let target = normalize_rel_path(&cfg.target_rel_path);
                let repo = normalize_rel_path(&cfg.repo_path);
                let policy = match cfg.policy {
                    ConfigPolicy::AlwaysSync => "always_sync",
                    ConfigPolicy::SeedOnce => "seed_once",
                };
                let sha = cfg.sha256.trim().to_ascii_lowercase();
                (target, repo, policy, sha)
            })
            .collect();
        sorted_configs.sort();

        hash_u64(&mut hasher, sorted_configs.len() as u64);
        for (target, repo, policy, sha) in sorted_configs {
            hash_field(&mut hasher, &target);
            hash_field(&mut hasher, &repo);
            hash_field(&mut hasher, policy);
            hash_field(&mut hasher, &sha);
        }
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Some(hex)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergerRunRequest {
    pub merger_exe: PathBuf,
    pub paks_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergerProcessExit {
    pub exit_code: Option<i32>,
    pub success: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRunReport {
    pub output_files: Vec<String>,
    pub merge_fingerprint: Option<String>,
    pub exit_code: Option<i32>,
}

pub trait MergerProcessRunner: Send + Sync {
    fn run(&self, request: &MergerRunRequest) -> Result<MergerProcessExit, MergerError>;
}

/// Realistic mock runner for macOS development and automated tests.
/// Writes `pakchunk999-irrmm_P.pak` (and optionally `.ucas` / `.utoc`) into `GameInstall.paks_dir`.
#[derive(Debug, Clone, Default)]
pub struct MockMergerRunner {
    pub create_ucas_utoc: bool,
}

impl MockMergerRunner {
    pub fn with_ucas_utoc(create_ucas_utoc: bool) -> Self {
        Self { create_ucas_utoc }
    }
}

impl MergerProcessRunner for MockMergerRunner {
    fn run(&self, request: &MergerRunRequest) -> Result<MergerProcessExit, MergerError> {
        fs::create_dir_all(&request.paks_dir)?;
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();

        let pak_path = request.paks_dir.join(format!("{MERGED_PAK_BASENAME}.pak"));
        fs::write(&pak_path, format!("mock-irrmm-pak-{stamp}"))?;

        if self.create_ucas_utoc {
            let ucas_path = request.paks_dir.join(format!("{MERGED_PAK_BASENAME}.ucas"));
            let utoc_path = request.paks_dir.join(format!("{MERGED_PAK_BASENAME}.utoc"));
            fs::write(&ucas_path, format!("mock-irrmm-ucas-{stamp}"))?;
            fs::write(&utoc_path, format!("mock-irrmm-utoc-{stamp}"))?;
        }

        Ok(MergerProcessExit {
            exit_code: Some(0),
            success: true,
        })
    }
}

#[cfg(windows)]
pub struct WindowsMergerRunner;

#[cfg(windows)]
impl MergerProcessRunner for WindowsMergerRunner {
    fn run(&self, request: &MergerRunRequest) -> Result<MergerProcessExit, MergerError> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

        if !request.merger_exe.is_file() {
            return Err(MergerError::MergerExecutableNotFound(
                request.merger_exe.clone(),
            ));
        }

        let mut cmd = Command::new(&request.merger_exe);
        if let Some(parent) = request.merger_exe.parent() {
            if !parent.as_os_str().is_empty() {
                cmd.current_dir(parent);
            }
        }

        let status = cmd.creation_flags(CREATE_NEW_CONSOLE).status()?;
        Ok(MergerProcessExit {
            exit_code: status.code(),
            success: status.success(),
        })
    }
}

#[cfg(windows)]
pub fn default_merger_runner() -> Box<dyn MergerProcessRunner> {
    Box::new(WindowsMergerRunner)
}

#[cfg(not(windows))]
pub fn default_merger_runner() -> Box<dyn MergerProcessRunner> {
    Box::new(MockMergerRunner::with_ucas_utoc(false))
}

#[cfg(windows)]
pub fn default_merger_exe_fallback() -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn default_merger_exe_fallback() -> Option<PathBuf> {
    Some(PathBuf::from("irr-mod-merger.exe"))
}

/// Runs **IRR Mod Merger** via `runner` after verifying Vanilla Mode is inactive and `.NET 8.0`
/// is installed, checks that `pakchunk999-irrmm_P.pak` exists and was created or updated during
/// the run, records all freshly created/updated `pakchunk999-irrmm_P.*` output files in the
/// **Deployment Ledger**, and updates `ledger.merge_fingerprint`.
pub fn run_irr_mod_merger(
    install: &GameInstall,
    manifest: &SquadPackManifest,
    merger_exe: &Path,
    dotnet_detector: &dyn DotnetDetector,
    runner: &dyn MergerProcessRunner,
    ledger: &mut DeploymentLedger,
) -> Result<MergeRunReport, MergerError> {
    if ledger.vanilla_mode {
        return Err(MergerError::VanillaModeActive);
    }

    if !dotnet_detector.detect_dotnet_8()?.installed {
        return Err(MergerError::DotnetRuntimeMissing);
    }

    let before_outputs = snapshot_merged_outputs(&install.paks_dir)?;

    let request = MergerRunRequest {
        merger_exe: merger_exe.to_path_buf(),
        paks_dir: install.paks_dir.clone(),
    };
    let exit = runner.run(&request)?;
    if !exit.success {
        return Err(MergerError::NonZeroExit {
            exit_code: exit.exit_code,
        });
    }

    let after_outputs = snapshot_merged_outputs(&install.paks_dir)?;
    let (pak_path, pak_after) = after_outputs
        .iter()
        .find(|(path, _)| is_pak_file(path))
        .ok_or_else(|| {
            MergerError::OutputMissing(install.paks_dir.join(format!("{MERGED_PAK_BASENAME}.pak")))
        })?;

    if let Some(pak_before) = before_outputs.get(pak_path) {
        if !was_file_updated(pak_before, pak_after) {
            return Err(MergerError::OutputNotUpdated(pak_path.clone()));
        }
    }

    let mut recorded: Vec<(String, DeployedFile)> = Vec::with_capacity(after_outputs.len());
    for (output_path, after_snap) in &after_outputs {
        // Only record sidecars (.ucas/.utoc) if they were created or updated during this run.
        if !is_pak_file(output_path) {
            if let Some(before_snap) = before_outputs.get(output_path) {
                if !was_file_updated(before_snap, after_snap) {
                    continue;
                }
            }
        }

        let rel = output_path
            .strip_prefix(&install.project_dir)
            .map_err(|_| MergerError::OutsideProjectDir(output_path.clone()))?;
        let rel_str = normalize_rel_path(rel);
        recorded.push((
            rel_str,
            DeployedFile::new(IRR_MOD_MERGER_MOD_ID, after_snap.sha256.clone()),
        ));
    }
    recorded.sort_by(|a, b| a.0.cmp(&b.0));

    ledger.remove_files_for_mod(IRR_MOD_MERGER_MOD_ID);

    let mut output_files = Vec::with_capacity(recorded.len());
    for (rel_str, entry) in recorded {
        ledger.record_file(&rel_str, entry);
        output_files.push(rel_str);
    }

    let merge_fingerprint =
        compute_merge_fingerprint_excluding(manifest, &ledger.locally_disabled_mods);
    ledger.merge_fingerprint = merge_fingerprint.clone();

    Ok(MergeRunReport {
        output_files,
        merge_fingerprint,
        exit_code: exit.exit_code,
    })
}

struct FileSnapshot {
    mtime: SystemTime,
    sha256: String,
}

fn was_file_updated(before: &FileSnapshot, after: &FileSnapshot) -> bool {
    after.mtime > before.mtime || after.sha256 != before.sha256
}

fn is_pak_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pak"))
}

fn snapshot_merged_outputs(paks_dir: &Path) -> Result<BTreeMap<PathBuf, FileSnapshot>, MergerError> {
    let mut snapshots = BTreeMap::new();
    for path in discover_merged_outputs(paks_dir)? {
        let mtime = fs::metadata(&path)?.modified()?;
        let sha256 = sha256_file(&path)?;
        snapshots.insert(path, FileSnapshot { mtime, sha256 });
    }
    Ok(snapshots)
}

fn discover_merged_outputs(paks_dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !paks_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut found = Vec::new();
    for entry in fs::read_dir(paks_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() {
            continue;
        }
        let stem_matches = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case(MERGED_PAK_BASENAME));
        let ext_matches = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                MERGED_PAK_EXTENSIONS
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            });
        if stem_matches && ext_matches {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

fn hash_u64(hasher: &mut Sha256, value: u64) {
    hasher.update(value.to_le_bytes());
}

fn hash_field(hasher: &mut Sha256, value: &str) {
    hash_u64(hasher, value.len() as u64);
    hasher.update(value.as_bytes());
}
