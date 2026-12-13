use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Duration;

use red_river_sync_lib::curator::{
    evaluate_mod_update, export_squad_pack_with_ledger, select_candidate_files,
    ExportSquadPackRequest, ModUpdateStatus,
};
use red_river_sync_lib::curator_apply::{
    add_mod_to_curator_draft, apply_curator_mod_update, inspect_mod_archive,
    list_recent_downloads_in_dir, remove_added_mod_from_curator_draft, CuratorApplyError,
};
use red_river_sync_lib::curator_draft::CuratorDraft;
use red_river_sync_lib::intake::stage_and_deploy_mod;
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::nexus::NexusModFile;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn build_zip(path: &Path, entries: &[(&str, &[u8])]) -> String {
    let file = File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, bytes) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    sha256_file(path).unwrap()
}

fn nexus_file(
    file_id: u64,
    name: &str,
    version: &str,
    category: Option<&str>,
    uploaded_timestamp: u64,
) -> NexusModFile {
    NexusModFile {
        file_id,
        name: name.to_string(),
        file_name: format!("{name}.zip"),
        version: version.to_string(),
        category_name: category.map(str::to_string),
        uploaded_timestamp,
        size_kb: 512,
    }
}

fn sample_manifest(mod_entry: ModEntry) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad".to_string(),
        pack_version: "1.0.0".to_string(),
        tested_steam_build_id: "16500000".to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: "b".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 1,
            version: "1.0.0".to_string(),
        },
        mods: vec![mod_entry],
    }
}

fn pak_mod_entry(sha256: &str, version: &str, file_id: u64, from: &str) -> ModEntry {
    ModEntry {
        id: "drugs-plus".to_string(),
        name: "Drugs Plus".to_string(),
        author: "Modder".to_string(),
        version: version.to_string(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 77,
            file_id,
        },
        sha256: sha256.to_string(),
        install_rules: vec![InstallRule {
            from: from.to_string(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

#[test]
fn candidate_files_filtering_and_default_selection_table() {
    let files = vec![
        nexus_file(700, "Old pinned", "1.0", Some("MAIN"), 100),
        nexus_file(769, "Current pinned", "3.0", Some("MAIN"), 200),
        nexus_file(780, "Archived variant", "3.1", Some("ARCHIVED"), 250),
        nexus_file(790, "Old version", "3.2", Some("OLD_VERSION"), 260),
        nexus_file(795, "Deleted file", "3.3", Some("DELETED"), 270),
        nexus_file(805, "Optional patch", "3.4-opt", Some("OPTIONAL"), 280),
        nexus_file(810, "Main v4", "4.0", Some("MAIN"), 300),
        nexus_file(821, "Alt variant v1", "1.0-alt", Some("UPDATE"), 350),
    ];

    let candidates = select_candidate_files(&files, 769);
    let ids: Vec<u64> = candidates.iter().map(|f| f.file_id).collect();
    assert_eq!(ids, vec![821, 810, 805]);

    let mod_entry = pak_mod_entry(&"a".repeat(64), "3.0", 769, ".");
    let eval = evaluate_mod_update(&mod_entry, &files);
    assert_eq!(eval.status, ModUpdateStatus::UpdateAvailable);
    // Default selection is still select_latest_main_file (810), NOT blindly 821 (UPDATE).
    assert_eq!(eval.latest_file_id, Some(810));
    assert_eq!(eval.latest_version.as_deref(), Some("4.0"));
    assert_eq!(
        eval.candidate_files
            .iter()
            .map(|f| f.file_id)
            .collect::<Vec<_>>(),
        vec![821, 810, 805]
    );

    // Even when no MAIN file exists, newer non-archived candidates are still exposed
    let non_main_only = vec![
        nexus_file(780, "Archived", "3.1", Some("ARCHIVED"), 250),
        nexus_file(805, "Optional patch", "3.4-opt", Some("OPTIONAL"), 280),
        nexus_file(821, "Update hotfix", "3.5", Some("UPDATE"), 350),
    ];
    let eval_no_main = evaluate_mod_update(&mod_entry, &non_main_only);
    assert_eq!(eval_no_main.status, ModUpdateStatus::Error);
    assert_eq!(
        eval_no_main
            .candidate_files
            .iter()
            .map(|f| f.file_id)
            .collect::<Vec<_>>(),
        vec![821, 805]
    );
}

#[test]
fn recent_downloads_lists_archives_newest_first_and_skips_temp_files() {
    let dir = tempdir().unwrap();

    fs::write(dir.path().join("first.zip"), b"a").unwrap();
    fs::write(dir.path().join("ignore.txt"), b"txt").unwrap();
    fs::write(dir.path().join("downloading.zip.crdownload"), b"tmp").unwrap();
    fs::write(dir.path().join("partial.7z.part"), b"tmp").unwrap();
    fs::write(dir.path().join("inprogress.rar.tmp"), b"tmp").unwrap();

    // Ensure distinct mtime on coarse filesystems
    thread::sleep(Duration::from_millis(25));
    fs::write(dir.path().join("second.7z"), b"bb").unwrap();

    let listed = list_recent_downloads_in_dir(dir.path(), 10).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].name, "second.7z");
    assert_eq!(listed[0].size_bytes, 2);
    assert_eq!(listed[1].name, "first.zip");
    assert_eq!(listed[1].size_bytes, 1);

    let limited = list_recent_downloads_in_dir(dir.path(), 1).unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].name, "second.7z");
}

#[test]
fn apply_curator_mod_update_succeeds_cleans_old_files_and_persists_draft() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    // Deploy initial v1.0.0 with an old pak file
    let v1_zip = temp.path().join("drugs-v1.zip");
    let v1_sha = build_zip(&v1_zip, &[("paks/DrugsOld_P.pak", b"old-pak-bytes")]);
    let v1_entry = pak_mod_entry(&v1_sha, "1.0.0", 769, "paks");
    stage_and_deploy_mod(&v1_zip, &v1_sha, &v1_entry, &install, &layout, &mut ledger).unwrap();

    assert!(install.paks_dir.join("DrugsOld_P.pak").is_file());

    let manifest = sample_manifest(v1_entry);
    let draft = CuratorDraft::from_remote(&manifest);

    // Apply v2.0.0 archive with a new pak file name
    let v2_zip = temp.path().join("drugs-v2.zip");
    let v2_sha = build_zip(&v2_zip, &[("paks/DrugsNew_P.pak", b"new-pak-bytes")]);

    let updated_draft = apply_curator_mod_update(
        &draft,
        "drugs-plus",
        810,
        "2.0.0",
        &v2_zip,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap();

    // Old file removed, new file deployed
    assert!(!install.paks_dir.join("DrugsOld_P.pak").exists());
    assert!(install.paks_dir.join("DrugsNew_P.pak").is_file());

    // Archive cached under archives/<sha256>
    assert!(layout.archives_dir().join(&v2_sha).is_file());

    // Ledger updated
    let installed = ledger.mods.get("drugs-plus").expect("ledger mod recorded");
    assert_eq!(installed.version, "2.0.0");
    assert_eq!(installed.sha256, v2_sha);

    // Draft updated and saved to disk
    assert_eq!(updated_draft.updated_mod_ids, vec!["drugs-plus"]);
    let updated_mod = &updated_draft.manifest.mods[0];
    assert_eq!(updated_mod.version, "2.0.0");
    assert_eq!(updated_mod.sha256, v2_sha);
    assert!(updated_mod.expected_files.is_empty());
    assert_eq!(
        updated_mod.source,
        ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 77,
            file_id: 810,
        }
    );

    let reloaded = CuratorDraft::load(&layout.curator_draft_path())
        .unwrap()
        .expect("draft persisted");
    assert_eq!(reloaded, updated_draft);
}

#[test]
fn apply_curator_mod_update_rejects_layout_mismatch_without_mutating_state() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    let v1_zip = temp.path().join("drugs-v1.zip");
    let v1_sha = build_zip(&v1_zip, &[("paks/DrugsOld_P.pak", b"old-pak-bytes")]);
    let v1_entry = pak_mod_entry(&v1_sha, "1.0.0", 769, "paks");
    stage_and_deploy_mod(&v1_zip, &v1_sha, &v1_entry, &install, &layout, &mut ledger).unwrap();

    let ledger_before = ledger.clone();
    let draft = CuratorDraft::from_remote(&sample_manifest(v1_entry));

    // Archive has `wrong_folder/Something.pak` instead of `paks/`
    let bad_zip = temp.path().join("bad-layout.zip");
    build_zip(
        &bad_zip,
        &[
            ("wrong_folder/Something_P.pak", b"wrong"),
            ("README.txt", b"hi"),
        ],
    );

    let err = apply_curator_mod_update(
        &draft,
        "drugs-plus",
        810,
        "2.0.0",
        &bad_zip,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap_err();

    match err {
        CuratorApplyError::InstallRuleMismatch(mismatch) => {
            assert_eq!(mismatch.missing_from, vec!["paks"]);
            assert_eq!(
                mismatch.archive_top_level,
                vec!["README.txt", "wrong_folder/"]
            );
        }
        other => panic!("expected InstallRuleMismatch, got {other:?}"),
    }

    // Game dir, ledger, and draft file untouched
    assert!(install.paks_dir.join("DrugsOld_P.pak").is_file());
    assert!(!install.paks_dir.join("Something_P.pak").exists());
    assert_eq!(ledger, ledger_before);
    assert!(!layout.curator_draft_path().exists());
}

#[test]
fn apply_curator_mod_update_refuses_vanilla_mode_and_direct_mods() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));

    let archive = temp.path().join("mod.zip");
    let sha = build_zip(&archive, &[("Mod_P.pak", b"pak")]);
    let nexus_entry = pak_mod_entry(&sha, "1.0.0", 769, ".");
    let draft = CuratorDraft::from_remote(&sample_manifest(nexus_entry));

    let mut vanilla_ledger = DeploymentLedger {
        vanilla_mode: true,
        ..Default::default()
    };
    let err = apply_curator_mod_update(
        &draft,
        "drugs-plus",
        810,
        "2.0.0",
        &archive,
        &install,
        &layout,
        &mut vanilla_ledger,
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(err, CuratorApplyError::VanillaModeActive));

    // Direct source refusal
    let mut direct_entry = pak_mod_entry(&sha, "1.0.0", 769, ".");
    direct_entry.source = ModSource::Direct {
        url: "https://example.com/mod.zip".to_string(),
    };
    let direct_draft = CuratorDraft::from_remote(&sample_manifest(direct_entry));
    let mut normal_ledger = DeploymentLedger::default();
    let err = apply_curator_mod_update(
        &direct_draft,
        "drugs-plus",
        810,
        "2.0.0",
        &archive,
        &install,
        &layout,
        &mut normal_ledger,
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(err, CuratorApplyError::NonNexusMod(_)));
}

#[test]
fn inspect_mod_archive_infers_pak_ue4ss_logicmods_and_hybrid_layouts() {
    let temp = tempdir().unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));

    // 1. PAK-only at root
    let pak_zip = temp.path().join("pak-only.zip");
    let pak_sha = build_zip(&pak_zip, &[("MyMod_P.pak", b"pak"), ("MyMod_P.ucas", b"u")]);
    let pak_info = inspect_mod_archive(&pak_zip, &layout).unwrap();
    assert_eq!(pak_info.sha256, pak_sha);
    assert_eq!(
        pak_info.suggested_install_rules,
        vec![InstallRule {
            from: ".".to_string(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }]
    );
    assert_eq!(pak_info.suggested_ue4ss_requirement, None);

    // 2. ue4ss/Mods/ShowMeTheKeys/
    let ue4ss_nested_zip = temp.path().join("ue4ss-nested.zip");
    build_zip(
        &ue4ss_nested_zip,
        &[("ue4ss/Mods/ShowMeTheKeys/Scripts/main.lua", b"print('hi')")],
    );
    let info2 = inspect_mod_archive(&ue4ss_nested_zip, &layout).unwrap();
    assert_eq!(
        info2.suggested_install_rules,
        vec![InstallRule {
            from: "ue4ss/Mods/ShowMeTheKeys".to_string(),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }]
    );
    assert_eq!(
        info2.suggested_ue4ss_requirement.as_deref(),
        Some(">=3.0.0")
    );

    // 3. ShowMeTheKeys/Scripts/main.lua + enabled.txt
    let ue4ss_direct_zip = temp.path().join("ue4ss-direct.zip");
    build_zip(
        &ue4ss_direct_zip,
        &[
            ("ShowMeTheKeys/Scripts/main.lua", b"print('hi')"),
            ("ShowMeTheKeys/enabled.txt", b""),
        ],
    );
    let info3 = inspect_mod_archive(&ue4ss_direct_zip, &layout).unwrap();
    assert_eq!(
        info3.suggested_install_rules,
        vec![InstallRule {
            from: "ShowMeTheKeys".to_string(),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }]
    );
    assert_eq!(
        info3.suggested_ue4ss_requirement.as_deref(),
        Some(">=3.0.0")
    );

    // 4. LogicMods/
    let logic_zip = temp.path().join("logic.zip");
    build_zip(&logic_zip, &[("LogicMods/ShowKeysLogic_P.pak", b"logic")]);
    let info4 = inspect_mod_archive(&logic_zip, &layout).unwrap();
    assert_eq!(
        info4.suggested_install_rules,
        vec![InstallRule {
            from: "LogicMods".to_string(),
            to: InstallTarget::LogicMods,
            enable_in_mods_txt: None,
        }]
    );
    assert_eq!(
        info4.suggested_ue4ss_requirement.as_deref(),
        Some(">=3.0.0")
    );

    // 5. Hybrid archive (PAK + LogicMods + UE4SS Lua mod)
    let hybrid_zip = temp.path().join("hybrid.zip");
    build_zip(
        &hybrid_zip,
        &[
            ("~mods/Base_P.pak", b"pak"),
            ("LogicMods/Helper_P.pak", b"logic"),
            ("ShowMeTheKeys/Scripts/main.lua", b"lua"),
        ],
    );
    let info5 = inspect_mod_archive(&hybrid_zip, &layout).unwrap();
    assert_eq!(info5.suggested_install_rules.len(), 3);
    assert!(info5.suggested_install_rules.contains(&InstallRule {
        from: "~mods".to_string(),
        to: InstallTarget::PaksMods,
        enable_in_mods_txt: None,
    }));
    assert!(info5.suggested_install_rules.contains(&InstallRule {
        from: "LogicMods".to_string(),
        to: InstallTarget::LogicMods,
        enable_in_mods_txt: None,
    }));
    assert!(info5.suggested_install_rules.contains(&InstallRule {
        from: "ShowMeTheKeys".to_string(),
        to: InstallTarget::Ue4ssMods,
        enable_in_mods_txt: Some(true),
    }));
    assert_eq!(
        info5.suggested_ue4ss_requirement.as_deref(),
        Some(">=3.0.0")
    );

    // 6. Wrapped hybrid archive (UE4SS folder also containing LogicMods + .pak)
    let wrapped_hybrid_zip = temp.path().join("wrapped-hybrid.zip");
    build_zip(
        &wrapped_hybrid_zip,
        &[
            ("WrappedMod/Scripts/main.lua", b"lua"),
            ("WrappedMod/LogicMods/LogicHelper_P.pak", b"logic"),
            ("WrappedMod/Extra_P.pak", b"pak"),
        ],
    );
    let info6 = inspect_mod_archive(&wrapped_hybrid_zip, &layout).unwrap();
    assert!(info6.suggested_install_rules.contains(&InstallRule {
        from: "WrappedMod".to_string(),
        to: InstallTarget::Ue4ssMods,
        enable_in_mods_txt: Some(true),
    }));
    assert!(info6.suggested_install_rules.contains(&InstallRule {
        from: "WrappedMod/LogicMods".to_string(),
        to: InstallTarget::LogicMods,
        enable_in_mods_txt: None,
    }));
    assert!(info6.suggested_install_rules.contains(&InstallRule {
        from: "WrappedMod".to_string(),
        to: InstallTarget::PaksMods,
        enable_in_mods_txt: None,
    }));
}

#[test]
fn inspect_mod_archive_blocks_flat_ue4ss_archives() {
    let temp = tempdir().unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));

    let flat_scripts = temp.path().join("flat-scripts.zip");
    build_zip(&flat_scripts, &[("Scripts/main.lua", b"print('flat')")]);
    let err = inspect_mod_archive(&flat_scripts, &layout).unwrap_err();
    assert!(
        matches!(err, CuratorApplyError::FlatUe4ssArchive),
        "expected FlatUe4ssArchive, got {err:?}"
    );

    let flat_dlls = temp.path().join("flat-dlls.zip");
    build_zip(&flat_dlls, &[("dlls/main.dll", b"MZ")]);
    let err = inspect_mod_archive(&flat_dlls, &layout).unwrap_err();
    assert!(matches!(err, CuratorApplyError::FlatUe4ssArchive));
}

#[test]
fn add_mod_rejects_duplicate_id_and_dot_ue4ss_rule_folder() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    let archive = temp.path().join("mod.zip");
    let sha = build_zip(&archive, &[("Mod_P.pak", b"pak")]);
    let existing = pak_mod_entry(&sha, "1.0.0", 769, ".");
    let draft = CuratorDraft::from_remote(&sample_manifest(existing.clone()));

    // Duplicate ID rejected
    let dup_err = add_mod_to_curator_draft(
        &draft,
        existing,
        &archive,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(dup_err, CuratorApplyError::DuplicateModId(_)));

    // ue4ss_mods rule with from: "." rejected by folder-name guardrail
    let mut bad_ue4ss = pak_mod_entry(&sha, "1.0.0", 900, ".");
    bad_ue4ss.id = "bad-ue4ss".to_string();
    bad_ue4ss.install_rules = vec![InstallRule {
        from: ".".to_string(),
        to: InstallTarget::Ue4ssMods,
        enable_in_mods_txt: Some(true),
    }];
    let guardrail_err = add_mod_to_curator_draft(
        &draft,
        bad_ue4ss,
        &archive,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(
        guardrail_err,
        CuratorApplyError::InvalidUe4ssRuleFolder(_)
    ));
}

#[test]
fn add_and_remove_ue4ss_mod_round_trip_restores_game_dir_mods_txt_and_ledger() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    let base_entry = pak_mod_entry(&"a".repeat(64), "1.0.0", 769, ".");
    let draft = CuratorDraft::from_remote(&sample_manifest(base_entry));

    // Seed mods.txt with existing entries
    let mods_txt_path = install.ue4ss_dir.join("Mods").join("mods.txt");
    fs::create_dir_all(mods_txt_path.parent().unwrap()).unwrap();
    fs::write(&mods_txt_path, "BPModLoaderMod : 1\nKeybinds : 1\n").unwrap();

    // Build ShowMeTheKeys archive
    let keys_zip = temp.path().join("show-me-the-keys.zip");
    let keys_sha = build_zip(
        &keys_zip,
        &[
            ("ShowMeTheKeys/Scripts/main.lua", b"print('keys')"),
            ("ShowMeTheKeys/enabled.txt", b""),
        ],
    );

    let new_entry = ModEntry {
        id: "show-me-the-keys".to_string(),
        name: "ShowMeTheKeys".to_string(),
        author: "KeyAuthor".to_string(),
        version: "1.2.0".to_string(),
        enabled: true,
        optional: false,
        load_order: 20,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 250,
            file_id: 999,
        },
        sha256: keys_sha.clone(),
        install_rules: vec![InstallRule {
            from: "ShowMeTheKeys".to_string(),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: Some(">=3.0.0".to_string()),
    };

    let after_add = add_mod_to_curator_draft(
        &draft,
        new_entry,
        &keys_zip,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap();

    // Deployed, enabled in mods.txt, tracked in ledger, recorded in added_mod_ids
    let deployed_lua = install
        .ue4ss_dir
        .join("Mods")
        .join("ShowMeTheKeys")
        .join("Scripts")
        .join("main.lua");
    assert!(deployed_lua.is_file());
    assert_eq!(after_add.added_mod_ids, vec!["show-me-the-keys"]);
    assert_eq!(after_add.manifest.mods.len(), 2);
    assert!(ledger.mods.contains_key("show-me-the-keys"));
    let mods_txt_after_add = ModsTxt::load_or_default(&mods_txt_path).unwrap();
    assert_eq!(mods_txt_after_add.is_enabled("ShowMeTheKeys"), Some(true));

    // Removing a non-added mod (drugs-plus) is refused
    let refuse_err = remove_added_mod_from_curator_draft(
        &after_add,
        "drugs-plus",
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(
        refuse_err,
        CuratorApplyError::ModNotAddedInDraft(_)
    ));

    // Removing the added mod cleans up files, empty dirs, mods.txt entry, ledger, and draft
    let after_remove = remove_added_mod_from_curator_draft(
        &after_add,
        "show-me-the-keys",
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();

    assert!(!deployed_lua.exists());
    assert!(!install.ue4ss_dir.join("Mods").join("ShowMeTheKeys").exists());
    assert!(install.ue4ss_dir.join("Mods").is_dir());
    assert!(!ledger.mods.contains_key("show-me-the-keys"));
    assert!(ledger
        .files
        .values()
        .all(|f| !f.is_owned_by("show-me-the-keys")));
    assert!(after_remove.added_mod_ids.is_empty());
    assert_eq!(after_remove.manifest.mods.len(), 1);

    let mods_txt_after_remove = ModsTxt::load_or_default(&mods_txt_path).unwrap();
    assert_eq!(mods_txt_after_remove.is_enabled("ShowMeTheKeys"), None);
    assert_eq!(mods_txt_after_remove.is_enabled("BPModLoaderMod"), Some(true));
    assert_eq!(mods_txt_after_remove.is_enabled("Keybinds"), Some(true));
}

#[test]
fn end_to_end_c2_update_c3_add_and_c4_export_round_trips_with_expected_files() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(temp.path().join("appdata"));
    let mut ledger = DeploymentLedger::default();

    // Initial v1.0.0 mod deployed
    let v1_zip = temp.path().join("drugs-v1.zip");
    let v1_sha = build_zip(&v1_zip, &[("paks/DrugsV1_P.pak", b"v1-bytes")]);
    let v1_entry = pak_mod_entry(&v1_sha, "1.0.0", 769, "paks");
    stage_and_deploy_mod(&v1_zip, &v1_sha, &v1_entry, &install, &layout, &mut ledger).unwrap();

    let draft = CuratorDraft::from_remote(&sample_manifest(v1_entry));

    // Step 1 (C2): Apply v2.0.0 archive to drugs-plus
    let v2_zip = temp.path().join("drugs-v2.zip");
    let v2_sha = build_zip(&v2_zip, &[("paks/DrugsV2_P.pak", b"v2-bytes-updated")]);
    let draft = apply_curator_mod_update(
        &draft,
        "drugs-plus",
        810,
        "2.0.0",
        &v2_zip,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap();

    // Step 2 (C3): Inspect and add UE4SS mod ShowMeTheKeys
    let keys_zip = temp.path().join("show-me-the-keys.zip");
    let keys_sha = build_zip(
        &keys_zip,
        &[("ShowMeTheKeys/Scripts/main.lua", b"print('show keys')")],
    );
    let inspection = inspect_mod_archive(&keys_zip, &layout).unwrap();
    assert_eq!(inspection.sha256, keys_sha);

    let added_entry = ModEntry {
        id: "show-me-the-keys".to_string(),
        name: "ShowMeTheKeys".to_string(),
        author: "KeyAuthor".to_string(),
        version: "1.2.0".to_string(),
        enabled: true,
        optional: false,
        load_order: 20,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 250,
            file_id: 999,
        },
        sha256: inspection.sha256,
        install_rules: inspection.suggested_install_rules,
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: inspection.suggested_ue4ss_requirement,
    };

    let draft = add_mod_to_curator_draft(
        &draft,
        added_entry,
        &keys_zip,
        &install,
        &layout,
        &mut ledger,
        &|_| {},
    )
    .unwrap();

    // Step 3 (C4): Export draft manifest with ledger fingerprinting
    let export_dir = temp.path().join("export-repo");
    let report = export_squad_pack_with_ledger(
        &draft.manifest,
        &install,
        Some(&ledger),
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.1.0".to_string(),
            tested_steam_build_id: "16500000".to_string(),
        },
    )
    .unwrap();

    assert_eq!(report.pack_version, "1.1.0");
    assert_eq!(report.fingerprinted_mods, 2);

    // Re-parse written manifest.json through SquadPackManifest::parse_and_validate
    let raw_manifest = fs::read_to_string(&report.manifest_path).unwrap();
    let parsed = SquadPackManifest::parse_and_validate(&raw_manifest).unwrap();
    assert_eq!(parsed.schema_version, MANIFEST_SCHEMA_VERSION);
    assert_eq!(parsed.pack_version, "1.1.0");
    assert_eq!(parsed.mods.len(), 2);

    // Verify updated mod
    let exported_drugs = parsed
        .mods
        .iter()
        .find(|m| m.id == "drugs-plus")
        .expect("drugs-plus exported");
    assert_eq!(exported_drugs.version, "2.0.0");
    assert_eq!(exported_drugs.sha256, v2_sha);
    assert_eq!(
        exported_drugs.source,
        ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 77,
            file_id: 810,
        }
    );
    assert_eq!(exported_drugs.expected_files.len(), 1);
    let expected_pak = &exported_drugs.expected_files[0];
    assert_eq!(
        sha256_file(&install.project_dir.join(&expected_pak.rel_path)).unwrap(),
        expected_pak.sha256
    );

    // Verify added UE4SS mod
    let exported_keys = parsed
        .mods
        .iter()
        .find(|m| m.id == "show-me-the-keys")
        .expect("show-me-the-keys exported");
    assert_eq!(exported_keys.version, "1.2.0");
    assert_eq!(exported_keys.sha256, keys_sha);
    assert_eq!(exported_keys.ue4ss_requirement.as_deref(), Some(">=3.0.0"));
    assert_eq!(exported_keys.expected_files.len(), 1);
    let expected_lua = &exported_keys.expected_files[0];
    assert_eq!(
        sha256_file(&install.project_dir.join(&expected_lua.rel_path)).unwrap(),
        expected_lua.sha256
    );
}

