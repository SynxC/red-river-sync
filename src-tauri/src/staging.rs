use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use thiserror::Error;
use zip::ZipArchive;

pub use crate::layout::AppDataLayout;

static STAGING_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveFormat {
    Zip,
    SevenZ,
    Rar,
}

#[derive(Debug, Error)]
pub enum StagingError {
    #[error("SHA-256 mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("unsupported archive format: {0}")]
    UnsupportedArchiveFormat(PathBuf),
    #[error("unsafe path segment: {0}")]
    UnsafePathSegment(String),
    #[error("unsafe archive entry path: {0}")]
    UnsafeArchivePath(String),
    #[error("zip extraction error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("7z extraction error: {0}")]
    SevenZ(#[from] sevenz_rust::Error),
    #[error("rar extraction error: {0}")]
    Rar(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

pub fn sha256_file(path: &Path) -> Result<String, StagingError> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let bytes_read = reader.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

pub(crate) fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Extracts a `.zip`, `.7z`, or `.rar` archive into `target_dir` without
/// verifying a pre-known SHA-256 hash. Used by Curator archive inspection and
/// layout validation before staging.
pub fn extract_archive_to_dir(
    archive_path: &Path,
    target_dir: &Path,
) -> Result<(), StagingError> {
    let format = detect_archive_format(archive_path)?;
    match format {
        ArchiveFormat::Zip => extract_zip(archive_path, target_dir),
        ArchiveFormat::SevenZ => extract_7z(archive_path, target_dir),
        ArchiveFormat::Rar => extract_rar(archive_path, target_dir),
    }
}

pub fn stage_archive(
    layout: &AppDataLayout,
    archive_path: &Path,
    expected_sha256: &str,
    mod_id: &str,
    version: &str,
) -> Result<PathBuf, StagingError> {
    validate_single_segment(mod_id)?;
    validate_single_segment(version)?;

    let actual_sha256 = sha256_file(archive_path)?;
    let expected_normalized = expected_sha256.trim().to_ascii_lowercase();
    if actual_sha256 != expected_normalized {
        return Err(StagingError::HashMismatch {
            expected: expected_normalized,
            actual: actual_sha256,
        });
    }

    // Validate archive format before creating any staged directory.
    let _ = detect_archive_format(archive_path)?;

    let target_dir = layout.staged_dir(mod_id, version);
    let parent_dir = target_dir
        .parent()
        .ok_or_else(|| StagingError::UnsafePathSegment(target_dir.display().to_string()))?;
    fs::create_dir_all(parent_dir)?;

    let temp_id = STAGING_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_dir = parent_dir.join(format!(
        ".{version}.staging-{}-{temp_id}",
        std::process::id()
    ));
    if temp_dir.exists() {
        fs::remove_dir_all(&temp_dir)?;
    }

    let extract_result = extract_archive_to_dir(archive_path, &temp_dir);

    if let Err(err) = extract_result {
        let _ = fs::remove_dir_all(&temp_dir);
        return Err(err);
    }

    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)?;
    }
    fs::rename(&temp_dir, &target_dir)?;

    Ok(target_dir)
}

fn validate_single_segment(segment: &str) -> Result<(), StagingError> {
    if segment.is_empty() || segment.contains('/') || segment.contains('\\') {
        return Err(StagingError::UnsafePathSegment(segment.to_string()));
    }
    let mut components = Path::new(segment).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(StagingError::UnsafePathSegment(segment.to_string())),
    }
}

fn detect_archive_format(archive_path: &Path) -> Result<ArchiveFormat, StagingError> {
    let mut header = [0u8; 8];
    let mut file = File::open(archive_path)?;
    let bytes_read = file.read(&mut header)?;

    if bytes_read >= 4
        && (header[..4] == [0x50, 0x4B, 0x03, 0x04] || header[..4] == [0x50, 0x4B, 0x05, 0x06])
    {
        return Ok(ArchiveFormat::Zip);
    }
    if bytes_read >= 6 && header[..6] == [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
        return Ok(ArchiveFormat::SevenZ);
    }
    // RAR4: 52 61 72 21 1A 07 00
    // RAR5: 52 61 72 21 1A 07 01 00
    if (bytes_read >= 7 && header[..7] == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00])
        || (bytes_read >= 8 && header[..8] == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00])
    {
        return Ok(ArchiveFormat::Rar);
    }

    Err(StagingError::UnsupportedArchiveFormat(
        archive_path.to_path_buf(),
    ))
}

fn sanitize_archive_rel_path(raw: &str) -> Result<PathBuf, StagingError> {
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    let mut clean = PathBuf::new();

    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(StagingError::UnsafeArchivePath(raw.to_string()));
            }
        }
    }

    Ok(clean)
}

fn write_archive_entry<R: Read + ?Sized>(
    target_dir: &Path,
    rel_path: &Path,
    is_dir: bool,
    reader: &mut R,
) -> io::Result<()> {
    if rel_path.as_os_str().is_empty() {
        return Ok(());
    }

    let out_path = target_dir.join(rel_path);
    if is_dir {
        fs::create_dir_all(&out_path)?;
    } else {
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file = File::create(&out_path)?;
        io::copy(reader, &mut out_file)?;
    }
    Ok(())
}

fn extract_zip(archive_path: &Path, target_dir: &Path) -> Result<(), StagingError> {
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(file)?;

    fs::create_dir_all(target_dir)?;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let rel_path = sanitize_archive_rel_path(entry.name())?;
        let is_dir = entry.is_dir();
        write_archive_entry(target_dir, &rel_path, is_dir, &mut entry)?;
    }

    Ok(())
}

fn extract_7z(archive_path: &Path, target_dir: &Path) -> Result<(), StagingError> {
    fs::create_dir_all(target_dir)?;
    let mut unsafe_path: Option<String> = None;

    let result = sevenz_rust::decompress_file_with_extract_fn(
        archive_path,
        target_dir,
        |entry, reader, _dest| {
            let rel_path = match sanitize_archive_rel_path(entry.name()) {
                Ok(path) => path,
                Err(_) => {
                    unsafe_path = Some(entry.name().to_string());
                    return Ok(false);
                }
            };
            write_archive_entry(target_dir, &rel_path, entry.is_directory(), reader)?;
            Ok(true)
        },
    );

    if let Some(bad) = unsafe_path {
        return Err(StagingError::UnsafeArchivePath(bad));
    }
    result?;
    Ok(())
}

fn extract_rar(archive_path: &Path, target_dir: &Path) -> Result<(), StagingError> {
    fs::create_dir_all(target_dir)?;

    let mut archive = unrar::Archive::new(archive_path)
        .open_for_processing()
        .map_err(|err| StagingError::Rar(err.to_string()))?;

    while let Some(header) = archive
        .read_header()
        .map_err(|err| StagingError::Rar(err.to_string()))?
    {
        let raw_name = header.entry().filename.to_string_lossy().into_owned();
        let rel_path = sanitize_archive_rel_path(&raw_name)?;

        if rel_path.as_os_str().is_empty() {
            archive = header
                .skip()
                .map_err(|err| StagingError::Rar(err.to_string()))?;
            continue;
        }

        let out_path = target_dir.join(&rel_path);
        if header.entry().is_directory() {
            fs::create_dir_all(&out_path)?;
            archive = header
                .skip()
                .map_err(|err| StagingError::Rar(err.to_string()))?;
        } else if header.entry().is_file() {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            archive = header
                .extract_to(&out_path)
                .map_err(|err| StagingError::Rar(err.to_string()))?;
        } else {
            archive = header
                .skip()
                .map_err(|err| StagingError::Rar(err.to_string()))?;
        }
    }

    Ok(())
}
