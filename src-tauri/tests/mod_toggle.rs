use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use red_river_sync_lib::adopt::adopt_existing_mods;
use red_river_sync_lib::diff::diff_against_game_install;
use red_river_sync_lib::intake::stage_and_deploy_mod;
use red_river_sync_lib::launch::{evaluate_launch_preflight, LaunchWarningKind};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::{reconcile_ledger_with_disk, DeploymentLedger};
use red_river_sync_lib::manifest::{
    ExpectedFile, InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource,
    SquadPackManifest, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::merger::compute_merge_fingerprint_excluding;
use red_river_sync_lib::mod_toggle::{
    cleanup_disabled_mods, set_local_mod_enabled, LocalModToggleStatus, ModToggleError,
};
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn hex_hash(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn build_zip(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> (PathBuf, String) {
    let path = dir.join(name);
    let file = fs::File::create(&path).unwrap();
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (rel, bytes) in entries {
        writer.start_file(*rel, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    let sha = sha256_file(&path).unwrap();
    (path, sha)
}

fn pak_mod(id: &str, name: &str, sha256: String, optional: bool, requires_merge: bool) -> ModEntry {
    ModEntry {
        id: id.to_string(),
        name: name.to_string(),
        author: "Squad".to_string(),
        version: "1.0.0".to_string(),
        enabled: true,
        optional,
        load_order: 10,
        requires_merge,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 101,
            file_id: 501,
        },
        sha256,
        install_rules: vec![InstallRule {
            from: ".".to_string(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

fn lua_mod(id: &str, name: &str, folder: &str, sha256: String, optional: bool) -> ModEntry {
    ModEntry {
        id: id.to_string(),
        name: name.to_string(),
        author: "Squad".to_string(),
        version: "1.0.0".to_string(),
        enabled: true,
        optional,
        load_order: 20,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 102,
            file_id: 502,
        },
        sha256,
        install_rules: vec![InstallRule {
            from: format!("ue4ss/Mods/{folder}"),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

fn test_manifest(mods: Vec<ModEntry>, merger_required: bool) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad Pack".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: "16543210".to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.invalid/ue4ss.zip".to_string(),
            },
            sha256: hex_hash('1'),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: merger_required,
            nexus_mod_id: 160,
            nexus_file_id: 412,
            version: "1.4.0".to_string(),
        },
        mods,
    }
}

fn seed_synced_ue4ss(install: &red_river_sync_lib::platform::GameInstall, ledger: &mut DeploymentLedger) {
    let win64 = install.ue4ss_dir.parent().unwrap();
    fs::create_dir_all(install.ue4ss_dir.join("Mods")).unwrap();
    fs::write(win64.join("dwmapi.dll"), b"proxy").unwrap();
    fs::write(install.ue4ss_dir.join("UE4SS.dll"), b"ue4ss").unwrap();
    ledger.record_mod("ue4ss", "3.0.1", hex_hash('1'));
}

#[test]
fn local_toggle_off_and_on_instantly_restores_pak_mod_from_staging_and_reconciles_cleanly() {
    let temp = TempDir::new().unwrap();
    let mut install = create_mock_game_dir(temp.path()).unwrap();
    install.steam_build_id = Some("16543210".to_string());
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    seed_synced_ue4ss(&install, &mut ledger);

    let (zip_path, zip_sha) = build_zip(
        temp.path(),
        "optics.zip",
        &[("Optics_P.pak", b"optics-pak-payload")],
    );
    let mod_entry = pak_mod("tactical-optics", "Tactical Optics", zip_sha.clone(), false, false);
    let manifest = test_manifest(vec![mod_entry.clone()], false);

    stage_and_deploy_mod(&zip_path, &zip_sha, &mod_entry, &install, &layout, &mut ledger).unwrap();
    let deployed_pak = install.paks_dir.join("Optics_P.pak");
    assert!(deployed_pak.is_file());

    // Delete archive cache to prove re-enable restores directly from staged/!
    fs::remove_dir_all(layout.archives_dir()).unwrap();

    // Toggle OFF
    let off = set_local_mod_enabled(
        &manifest,
        "tactical-optics",
        false,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(off.status, LocalModToggleStatus::Disabled);
    assert!(!off.enabled);
    assert!(!deployed_pak.exists(), "PAK file must be removed from disk");
    assert!(
        ledger.locally_disabled_mods.contains("tactical-optics"),
        "mod must be recorded in locally_disabled_mods"
    );
    assert!(
        !ledger.files.values().any(|f| f.is_owned_by("tactical-optics")),
        "active ledger.files must not retain disabled mod files"
    );
    assert!(
        layout.staged_dir("tactical-optics", "1.0.0").is_dir(),
        "Staging Area must remain intact"
    );

    // R2 reconciliation must NOT treat locally disabled mod as deleted!
    let reconcile = reconcile_ledger_with_disk(&install, Some(&manifest), &mut ledger);
    assert!(!reconcile.changed());

    // Diff & Launch guard: required mod disabled locally -> is_clean=false + RequiredModsDisabled warning
    let report_off = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(!report_off.is_clean);
    assert!(report_off.missing_mods.is_empty());
    assert_eq!(
        report_off.locally_disabled_required_mods,
        vec!["tactical-optics"]
    );
    let preflight_off = evaluate_launch_preflight(Some(&report_off), false);
    assert!(!preflight_off.can_launch_cleanly);
    assert_eq!(preflight_off.warnings.len(), 1);
    assert_eq!(
        preflight_off.warnings[0].kind,
        LaunchWarningKind::RequiredModsDisabled
    );

    // Toggle ON -> instant restore from staging (no archive cache exists)
    let on = set_local_mod_enabled(
        &manifest,
        "tactical-optics",
        true,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(on.status, LocalModToggleStatus::RestoredFromStaging);
    assert!(on.enabled);
    assert!(deployed_pak.is_file());
    assert_eq!(fs::read(&deployed_pak).unwrap(), b"optics-pak-payload");
    assert!(!ledger.locally_disabled_mods.contains("tactical-optics"));
    assert!(ledger.disabled_mod_files.is_empty());

    let report_on = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(report_on.is_clean);
    let preflight_on = evaluate_launch_preflight(Some(&report_on), false);
    assert!(preflight_on.can_launch_cleanly);
}

#[test]
fn local_toggle_off_and_on_updates_ue4ss_mods_txt_and_prunes_empty_dirs() {
    let temp = TempDir::new().unwrap();
    let mut install = create_mock_game_dir(temp.path()).unwrap();
    install.steam_build_id = Some("16543210".to_string());
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    seed_synced_ue4ss(&install, &mut ledger);

    let (zip_path, zip_sha) = build_zip(
        temp.path(),
        "swap_reload.zip",
        &[("ue4ss/Mods/SwapReload/Scripts/main.lua", b"print('hi')")],
    );
    let mod_entry = lua_mod("swap-reload", "Swap Reload", "SwapReload", zip_sha.clone(), true);
    let manifest = test_manifest(vec![mod_entry.clone()], false);

    stage_and_deploy_mod(&zip_path, &zip_sha, &mod_entry, &install, &layout, &mut ledger).unwrap();
    let script_path = install.ue4ss_dir.join("Mods/SwapReload/Scripts/main.lua");
    let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
    assert!(script_path.is_file());
    assert_eq!(
        ModsTxt::load_or_default(&mods_txt_path)
            .unwrap()
            .is_enabled("SwapReload"),
        Some(true)
    );

    // Toggle OFF
    let off =
        set_local_mod_enabled(&manifest, "swap-reload", false, &install, &layout, &mut ledger)
            .unwrap();
    assert_eq!(off.status, LocalModToggleStatus::Disabled);
    assert!(!script_path.exists());
    assert!(
        !install.ue4ss_dir.join("Mods/SwapReload").exists(),
        "empty mod folder should be pruned"
    );
    assert!(
        install.ue4ss_dir.join("Mods").is_dir(),
        "ue4ss/Mods root dir must never be pruned"
    );
    assert!(mods_txt_path.is_file(), "shared mods.txt must never be deleted");
    assert_eq!(
        ModsTxt::load_or_default(&mods_txt_path)
            .unwrap()
            .is_enabled("SwapReload"),
        Some(false),
        "mods.txt entry must be set to : 0 when toggled off"
    );

    // Optional mod disabled locally -> clean sync report & zero launch warnings!
    let report_off = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(report_off.is_clean);
    assert_eq!(
        report_off.locally_disabled_optional_mods,
        vec!["swap-reload"]
    );
    let preflight_off = evaluate_launch_preflight(Some(&report_off), false);
    assert!(preflight_off.can_launch_cleanly);
    assert!(preflight_off.warnings.is_empty());

    // Toggle ON -> restores files and sets SwapReload : 1
    let on =
        set_local_mod_enabled(&manifest, "swap-reload", true, &install, &layout, &mut ledger)
            .unwrap();
    assert_eq!(on.status, LocalModToggleStatus::RestoredFromStaging);
    assert!(script_path.is_file());
    assert_eq!(fs::read(&script_path).unwrap(), b"print('hi')");
    assert_eq!(
        ModsTxt::load_or_default(&mods_txt_path)
            .unwrap()
            .is_enabled("SwapReload"),
        Some(true)
    );
}

#[test]
fn local_toggle_off_and_on_restores_adopted_mod_cleanly() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    let pak_path = install.paks_dir.join("AdoptedMod_P.pak");
    fs::write(&pak_path, b"adopted-bytes").unwrap();
    let pak_sha = sha256_file(&pak_path).unwrap();

    let mut mod_entry = pak_mod("adopted-mod", "Adopted Mod", hex_hash('a'), false, false);
    mod_entry.expected_files = vec![ExpectedFile {
        rel_path: "Content/Paks/AdoptedMod_P.pak".to_string(),
        sha256: pak_sha,
    }];
    let manifest = test_manifest(vec![mod_entry], false);

    adopt_existing_mods(
        &manifest,
        &["adopted-mod".to_string()],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();

    set_local_mod_enabled(&manifest, "adopted-mod", false, &install, &layout, &mut ledger).unwrap();
    assert!(!pak_path.exists());

    let on = set_local_mod_enabled(&manifest, "adopted-mod", true, &install, &layout, &mut ledger)
        .unwrap();
    assert_eq!(on.status, LocalModToggleStatus::RestoredFromStaging);
    assert!(pak_path.is_file());
    assert_eq!(fs::read(&pak_path).unwrap(), b"adopted-bytes");
}

#[test]
fn local_toggle_on_falls_back_to_cached_archive_or_missing_when_never_staged() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    // Case 1: Never staged and no cached archive -> NeedsInstall (Missing in diff)
    let never_staged = pak_mod("never-staged", "Never Staged", hex_hash('9'), true, false);
    let manifest_missing = test_manifest(vec![never_staged], false);

    set_local_mod_enabled(
        &manifest_missing,
        "never-staged",
        false,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    let on_missing = set_local_mod_enabled(
        &manifest_missing,
        "never-staged",
        true,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(on_missing.status, LocalModToggleStatus::NeedsInstall);
    let report = diff_against_game_install(&manifest_missing, &ledger, &install, None).unwrap();
    assert_eq!(report.missing_mods.len(), 1);
    assert_eq!(report.missing_mods[0].mod_id, "never-staged");

    // Case 2: Cached archive exists even though staging was wiped -> RestoredFromArchive
    let (zip_path, zip_sha) = build_zip(
        temp.path(),
        "cached.zip",
        &[("Cached_P.pak", b"cached-pak-bytes")],
    );
    fs::create_dir_all(layout.archives_dir()).unwrap();
    fs::copy(&zip_path, layout.archives_dir().join(&zip_sha)).unwrap();

    let cached_mod = pak_mod("cached-mod", "Cached Mod", zip_sha, true, false);
    let manifest_cached = test_manifest(vec![cached_mod], false);
    ledger.locally_disabled_mods.insert("cached-mod".to_string());

    let on_cached = set_local_mod_enabled(
        &manifest_cached,
        "cached-mod",
        true,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(on_cached.status, LocalModToggleStatus::RestoredFromArchive);
    assert_eq!(
        fs::read(install.paks_dir.join("Cached_P.pak")).unwrap(),
        b"cached-pak-bytes"
    );
}

#[test]
fn local_toggle_on_merge_input_clears_merge_fingerprint() {
    let temp = TempDir::new().unwrap();
    let mut install = create_mock_game_dir(temp.path()).unwrap();
    install.steam_build_id = Some("16543210".to_string());
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    seed_synced_ue4ss(&install, &mut ledger);

    let (zip_a, sha_a) = build_zip(temp.path(), "a.zip", &[("ModA_P.pak", b"pak-a")]);
    let (zip_b, sha_b) = build_zip(temp.path(), "b.zip", &[("ModB_P.pak", b"pak-b")]);
    let mod_a = pak_mod("mod-a", "Mod A", sha_a.clone(), false, true);
    let mod_b = pak_mod("mod-b", "Mod B", sha_b.clone(), true, true);
    let manifest = test_manifest(vec![mod_a.clone(), mod_b.clone()], false);

    stage_and_deploy_mod(&zip_a, &sha_a, &mod_a, &install, &layout, &mut ledger).unwrap();
    stage_and_deploy_mod(&zip_b, &sha_b, &mod_b, &install, &layout, &mut ledger).unwrap();
    let initial_fp = compute_merge_fingerprint_excluding(&manifest, &BTreeSet::new()).unwrap();
    ledger.merge_fingerprint = Some(initial_fp.clone());

    // Toggle merge input OFF -> clears merge_fingerprint
    let off =
        set_local_mod_enabled(&manifest, "mod-b", false, &install, &layout, &mut ledger).unwrap();
    assert!(off.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);

    // Re-merge with only mod-a active
    let fp_without_b =
        compute_merge_fingerprint_excluding(&manifest, &ledger.locally_disabled_mods).unwrap();
    assert_ne!(fp_without_b, initial_fp);
    ledger.merge_fingerprint = Some(fp_without_b.clone());
    let report =
        diff_against_game_install(&manifest, &ledger, &install, Some(&fp_without_b)).unwrap();
    assert!(report.is_clean);

    // Toggle merge input back ON -> clears merge_fingerprint again
    let on =
        set_local_mod_enabled(&manifest, "mod-b", true, &install, &layout, &mut ledger).unwrap();
    assert!(on.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);
}

#[test]
fn local_toggle_and_cleanup_refuse_in_vanilla_mode() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    ledger.vanilla_mode = true;

    let mut disabled_mod = pak_mod("mod-a", "Mod A", hex_hash('a'), false, false);
    disabled_mod.enabled = false;
    let manifest = test_manifest(
        vec![pak_mod("mod-b", "Mod B", hex_hash('b'), false, false), disabled_mod],
        false,
    );

    assert!(matches!(
        set_local_mod_enabled(&manifest, "mod-b", false, &install, &layout, &mut ledger),
        Err(ModToggleError::VanillaModeActive)
    ));
    assert!(matches!(
        cleanup_disabled_mods(&manifest, &install, &mut ledger),
        Err(ModToggleError::VanillaModeActive)
    ));
}

#[test]
fn curator_disabled_mod_cleanup_removes_stale_files_and_clears_ledger_and_merge_fingerprint() {
    let temp = TempDir::new().unwrap();
    let mut install = create_mock_game_dir(temp.path()).unwrap();
    install.steam_build_id = Some("16543210".to_string());
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    seed_synced_ue4ss(&install, &mut ledger);

    let (pak_zip, pak_sha) = build_zip(temp.path(), "pak.zip", &[("Stale_P.pak", b"stale")]);
    let (lua_zip, lua_sha) = build_zip(
        temp.path(),
        "lua.zip",
        &[("ue4ss/Mods/StaleLua/Scripts/main.lua", b"print('old')")],
    );

    let mut mod_pak = pak_mod("stale-pak", "Stale PAK", pak_sha.clone(), false, true);
    let mut mod_lua = lua_mod("stale-lua", "Stale Lua", "StaleLua", lua_sha.clone(), false);

    stage_and_deploy_mod(&pak_zip, &pak_sha, &mod_pak, &install, &layout, &mut ledger).unwrap();
    stage_and_deploy_mod(&lua_zip, &lua_sha, &mod_lua, &install, &layout, &mut ledger).unwrap();
    ledger.merge_fingerprint = Some("old-fp".to_string());

    // Curator disables both mods in the Squad Pack
    mod_pak.enabled = false;
    mod_lua.enabled = false;
    let manifest = test_manifest(vec![mod_pak, mod_lua], false);

    let before = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(!before.is_clean);
    assert_eq!(before.disabled_mods_to_clean, vec!["stale-pak", "stale-lua"]);

    let cleanup = cleanup_disabled_mods(&manifest, &install, &mut ledger).unwrap();
    assert_eq!(cleanup.cleaned_mod_ids, vec!["stale-pak", "stale-lua"]);
    assert!(cleanup.cleared_merge_fingerprint);
    assert_eq!(ledger.merge_fingerprint, None);
    assert!(!install.paks_dir.join("Stale_P.pak").exists());
    assert!(!install.ue4ss_dir.join("Mods/StaleLua").exists());
    assert!(!ledger.mods.contains_key("stale-pak"));
    assert!(!ledger.mods.contains_key("stale-lua"));
    assert!(!ledger.files.values().any(|f| f.is_owned_by("stale-pak")));
    assert!(!ledger.files.values().any(|f| f.is_owned_by("stale-lua")));
    let mods_txt = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods_txt.is_enabled("StaleLua"), None);

    let after = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(after.disabled_mods_to_clean.is_empty());
    assert!(after.is_clean);
}

#[test]
fn reinstalling_a_locally_disabled_mod_clears_local_disable_state() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    let (zip_path, zip_sha) = build_zip(temp.path(), "mod.zip", &[("Reinstall_P.pak", b"bytes")]);
    let mod_entry = pak_mod("reinstall-mod", "Reinstall Mod", zip_sha.clone(), true, false);
    let manifest = test_manifest(vec![mod_entry.clone()], false);

    stage_and_deploy_mod(&zip_path, &zip_sha, &mod_entry, &install, &layout, &mut ledger).unwrap();
    set_local_mod_enabled(
        &manifest,
        "reinstall-mod",
        false,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert!(ledger.locally_disabled_mods.contains("reinstall-mod"));
    assert!(ledger.disabled_mod_files.contains_key("reinstall-mod"));

    stage_and_deploy_mod(&zip_path, &zip_sha, &mod_entry, &install, &layout, &mut ledger).unwrap();
    assert!(!ledger.locally_disabled_mods.contains("reinstall-mod"));
    assert!(!ledger.disabled_mod_files.contains_key("reinstall-mod"));
    assert!(install.paks_dir.join("Reinstall_P.pak").is_file());
}

#[test]
fn local_toggle_adopted_ue4ss_mod_with_flat_rule_does_not_write_phantom_mods_txt_entry() {
    let temp = TempDir::new().unwrap();
    let install = create_mock_game_dir(temp.path()).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();
    seed_synced_ue4ss(&install, &mut ledger);

    let script_path = install.ue4ss_dir.join("Mods/RealFolderName/Scripts/main.lua");
    fs::create_dir_all(script_path.parent().unwrap()).unwrap();
    fs::write(&script_path, b"print('adopted lua')").unwrap();
    let script_sha = sha256_file(&script_path).unwrap();

    let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
    let mut initial_mods_txt = ModsTxt::default();
    initial_mods_txt.set_mod("RealFolderName", true);
    initial_mods_txt.save(&mods_txt_path).unwrap();

    let mut mod_entry = lua_mod("my-adopted-lua", "My Adopted Lua", ".", hex_hash('e'), true);
    mod_entry.install_rules = vec![InstallRule {
        from: ".".to_string(),
        to: InstallTarget::Ue4ssMods,
        enable_in_mods_txt: Some(true),
    }];
    mod_entry.expected_files = vec![ExpectedFile {
        rel_path: "Binaries/Win64/ue4ss/Mods/RealFolderName/Scripts/main.lua".to_string(),
        sha256: script_sha,
    }];
    let manifest = test_manifest(vec![mod_entry], false);

    adopt_existing_mods(
        &manifest,
        &["my-adopted-lua".to_string()],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();

    // Toggle OFF -> disables RealFolderName without creating phantom "my-adopted-lua : 0"
    let off = set_local_mod_enabled(
        &manifest,
        "my-adopted-lua",
        false,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(off.status, LocalModToggleStatus::Disabled);
    assert!(!script_path.exists());
    let mods_txt_off = ModsTxt::load_or_default(&mods_txt_path).unwrap();
    assert_eq!(mods_txt_off.is_enabled("RealFolderName"), Some(false));
    assert_eq!(
        mods_txt_off.is_enabled("my-adopted-lua"),
        None,
        "must not write phantom mod_id entry to mods.txt on toggle off"
    );

    // Toggle ON -> re-enables RealFolderName without creating phantom "my-adopted-lua : 1"
    let on = set_local_mod_enabled(
        &manifest,
        "my-adopted-lua",
        true,
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(on.status, LocalModToggleStatus::RestoredFromStaging);
    assert!(script_path.is_file());
    assert_eq!(fs::read(&script_path).unwrap(), b"print('adopted lua')");
    let mods_txt_on = ModsTxt::load_or_default(&mods_txt_path).unwrap();
    assert_eq!(mods_txt_on.is_enabled("RealFolderName"), Some(true));
    assert_eq!(
        mods_txt_on.is_enabled("my-adopted-lua"),
        None,
        "must not write phantom mod_id entry to mods.txt on toggle on"
    );
}
