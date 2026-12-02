use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::staging::{sha256_file, stage_archive, StagingError};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn write_zip_fixture(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn computes_lowercase_sha256_hex_for_file() {
    let temp = TempDir::new().unwrap();
    let file_path = temp.path().join("sample.txt");
    fs::write(&file_path, b"hello world").unwrap();

    // Independent known-good SHA-256 for "hello world"
    let digest = sha256_file(&file_path).unwrap();
    assert_eq!(
        digest,
        "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
    );
}

#[test]
fn stages_verified_zip_archive_into_staged_mod_version_dir() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let archive_path = temp.path().join("tactical-ai.zip");

    write_zip_fixture(
        &archive_path,
        &[
            ("~mods/TacticalAI_P.pak", b"pak-payload"),
            ("ue4ss/Mods/TacticalAI/scripts/main.lua", b"print('hi')"),
        ],
    );

    let expected_sha256 = sha256_file(&archive_path).unwrap().to_uppercase();
    let staged_dir =
        stage_archive(&layout, &archive_path, &expected_sha256, "tactical-ai", "1.2.0").unwrap();

    assert_eq!(staged_dir, layout.staged_dir("tactical-ai", "1.2.0"));
    assert_eq!(
        fs::read(staged_dir.join("~mods/TacticalAI_P.pak")).unwrap(),
        b"pak-payload"
    );
    assert_eq!(
        fs::read(staged_dir.join("ue4ss/Mods/TacticalAI/scripts/main.lua")).unwrap(),
        b"print('hi')"
    );
}

#[test]
fn rejects_archive_with_sha256_mismatch_without_creating_staged_dir() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let archive_path = temp.path().join("corrupt.zip");
    write_zip_fixture(&archive_path, &[("mod.pak", b"actual")]);

    let wrong_hash = "0000000000000000000000000000000000000000000000000000000000000000";
    let err = stage_archive(&layout, &archive_path, wrong_hash, "bad-mod", "1.0.0").unwrap_err();

    assert!(matches!(err, StagingError::HashMismatch { .. }));
    assert!(!layout.staged_dir("bad-mod", "1.0.0").exists());
}

#[test]
fn stages_verified_7z_archive_into_staged_mod_version_dir() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let src_dir = temp.path().join("sevenz-src");
    fs::create_dir_all(src_dir.join("~mods")).unwrap();
    fs::write(src_dir.join("~mods/Realism_P.pak"), b"7z-pak-payload").unwrap();

    let archive_path = temp.path().join("realism.7z");
    sevenz_rust::compress_to_path(&src_dir, &archive_path).unwrap();

    let expected_sha256 = sha256_file(&archive_path).unwrap();
    let staged_dir =
        stage_archive(&layout, &archive_path, &expected_sha256, "realism", "2.0.1").unwrap();

    assert_eq!(staged_dir, layout.staged_dir("realism", "2.0.1"));
    assert_eq!(
        fs::read(staged_dir.join("~mods/Realism_P.pak")).unwrap(),
        b"7z-pak-payload"
    );
}

#[test]
fn rejects_zip_slip_path_traversal_and_leaves_no_staged_files() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let archive_path = temp.path().join("malicious.zip");
    write_zip_fixture(
        &archive_path,
        &[
            ("benign.pak", b"ok"),
            ("../escaped.txt", b"pwned"),
        ],
    );

    let sha = sha256_file(&archive_path).unwrap();
    let err = stage_archive(&layout, &archive_path, &sha, "evil-mod", "1.0.0").unwrap_err();

    assert!(matches!(err, StagingError::UnsafeArchivePath(_)));
    assert!(!layout.staged_dir("evil-mod", "1.0.0").exists());
    assert!(!layout.staged_root().join("evil-mod/escaped.txt").exists());
}

#[test]
fn restaging_same_version_replaces_stale_files_cleanly() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));

    let first_zip = temp.path().join("first.zip");
    write_zip_fixture(&first_zip, &[("old.pak", b"v1-old")]);
    let first_sha = sha256_file(&first_zip).unwrap();
    stage_archive(&layout, &first_zip, &first_sha, "tactical-ai", "1.0.0").unwrap();

    let second_zip = temp.path().join("second.zip");
    write_zip_fixture(&second_zip, &[("new.pak", b"v1-new")]);
    let second_sha = sha256_file(&second_zip).unwrap();
    let staged_dir =
        stage_archive(&layout, &second_zip, &second_sha, "tactical-ai", "1.0.0").unwrap();

    assert!(!staged_dir.join("old.pak").exists());
    assert_eq!(fs::read(staged_dir.join("new.pak")).unwrap(), b"v1-new");
}

#[test]
fn rejects_unsupported_archive_extension() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let rar_path = temp.path().join("mod.rar");
    fs::write(&rar_path, b"not-a-zip-or-7z").unwrap();

    let sha = sha256_file(&rar_path).unwrap();
    let err = stage_archive(&layout, &rar_path, &sha, "some-mod", "1.0.0").unwrap_err();

    assert!(matches!(err, StagingError::UnsupportedArchiveFormat(_)));
    assert!(!layout.staged_root().join("some-mod").exists());
}

#[test]
fn rejects_unsafe_mod_id_or_version_path_segments() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let zip_path = temp.path().join("mod.zip");
    write_zip_fixture(&zip_path, &[("mod.pak", b"ok")]);
    let sha = sha256_file(&zip_path).unwrap();

    let bad_mod = stage_archive(&layout, &zip_path, &sha, "../escape", "1.0.0").unwrap_err();
    assert!(matches!(bad_mod, StagingError::UnsafePathSegment(_)));

    let bad_ver = stage_archive(&layout, &zip_path, &sha, "valid-mod", "1.0/../../bad").unwrap_err();
    assert!(matches!(bad_ver, StagingError::UnsafePathSegment(_)));
}

#[test]
fn stages_extensionless_sha256_cached_zip_archive_by_magic_bytes() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path().join("RedRiverSync"));
    let raw_zip = temp.path().join("download.zip");
    write_zip_fixture(&raw_zip, &[("Cached_P.pak", b"cached-payload")]);

    let sha = sha256_file(&raw_zip).unwrap();
    let cached_path = layout.archives_dir().join(&sha);
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&raw_zip, &cached_path).unwrap();

    let staged_dir = stage_archive(&layout, &cached_path, &sha, "cached-mod", "1.0.0").unwrap();
    assert_eq!(
        fs::read(staged_dir.join("Cached_P.pak")).unwrap(),
        b"cached-payload"
    );
}
