use std::fs;

use red_river_sync_lib::adopt::{
    adopt_existing_mods, scan_existing_mods, AdoptError, DetectionConfidence,
};
use red_river_sync_lib::curator::{export_squad_pack_with_ledger, ExportSquadPackRequest};
use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::diff::diff_against_game_install;
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::ledger::DeploymentLedger;
use red_river_sync_lib::manifest::{
    ExpectedFile, InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource,
    SquadPackManifest, SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::mods_txt::ModsTxt;
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::quarantine::quarantine_selected_unmanaged_files;
use red_river_sync_lib::staging::sha256_file;
use red_river_sync_lib::vanilla::{disable_vanilla_mode, enable_vanilla_mode};
use tempfile::tempdir;

fn dummy_sha(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn build_manifest(mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "IRR Co-op Pack".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "15432100".into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".into(),
            },
            sha256: dummy_sha('a'),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 412,
            version: "1.4.0".into(),
        },
        mods,
    }
}

fn mod_entry(
    id: &str,
    name: &str,
    version: &str,
    hash_ch: char,
    rules: Vec<InstallRule>,
    configs: Vec<SyncedConfig>,
) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: name.into(),
        author: "s10th24b".into(),
        version: version.into(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 100,
            file_id: 200,
        },
        sha256: dummy_sha(hash_ch),
        install_rules: rules,
        configs,
        expected_files: vec![],
        ue4ss_requirement: None,
    }
}

#[test]
fn heuristic_detects_and_adopts_pak_ue4ss_and_hybrid_mods_with_vanilla_round_trip() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Pre-existing PAK trio for "Secure Containers"
    fs::write(install.mods_dir.join("SecureContainers_P.pak"), b"sc-pak").unwrap();
    fs::write(install.mods_dir.join("SecureContainers_P.ucas"), b"sc-ucas").unwrap();
    fs::write(install.mods_dir.join("SecureContainers_P.utoc"), b"sc-utoc").unwrap();

    // Pre-existing hybrid PAK + UE4SS mod for "Safehouse Overhaul"
    fs::write(install.mods_dir.join("SafehouseOverhaul_P.pak"), b"so-pak").unwrap();
    let so_lua = install
        .ue4ss_dir
        .join("Mods/SafehouseOverhaul/Scripts/main.lua");
    fs::create_dir_all(so_lua.parent().unwrap()).unwrap();
    fs::write(&so_lua, b"print('safehouse')").unwrap();

    // Pre-existing PAK mod with stop-word ("Hunger and Thirst" -> "HungerThirst_P.pak")
    fs::write(install.mods_dir.join("HungerThirst_P.pak"), b"ht-pak").unwrap();

    // Pre-existing merger output + unrelated unknown mod + UE4SS core folder (must NOT be claimed)
    fs::write(install.mods_dir.join("pakchunk999-irrmm_P.pak"), b"merged").unwrap();
    fs::write(install.mods_dir.join("RandomUnrelated_P.pak"), b"random").unwrap();
    let core_mod = install.ue4ss_dir.join("Mods/BPModLoaderMod/Scripts/main.lua");
    fs::create_dir_all(core_mod.parent().unwrap()).unwrap();
    fs::write(&core_mod, b"-- core").unwrap();

    let manifest = build_manifest(vec![
        mod_entry(
            "secure-containers",
            "Secure Containers",
            "1.1.10",
            '1',
            vec![InstallRule {
                from: ".".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            vec![],
        ),
        mod_entry(
            "safehouse-overhaul",
            "Safehouse Overhaul",
            "1.3.5",
            '2',
            vec![
                InstallRule {
                    from: "Paks".into(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                },
                InstallRule {
                    from: "ue4ss/Mods/SafehouseOverhaul".into(),
                    to: InstallTarget::Ue4ssMods,
                    enable_in_mods_txt: Some(true),
                },
            ],
            vec![],
        ),
        mod_entry(
            "hunger-and-thirst",
            "Hunger and Thirst",
            "1.3.1",
            '3',
            vec![InstallRule {
                from: ".".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            vec![],
        ),
    ]);

    let mut ledger = DeploymentLedger::default();
    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();

    assert_eq!(scan.detected_mods.len(), 3);
    assert_eq!(scan.detected_mods[0].mod_id, "secure-containers");
    assert_eq!(scan.detected_mods[0].confidence, DetectionConfidence::Heuristic);
    assert_eq!(scan.detected_mods[0].matched_files.len(), 3);

    assert_eq!(scan.detected_mods[1].mod_id, "safehouse-overhaul");
    assert_eq!(scan.detected_mods[1].confidence, DetectionConfidence::Heuristic);
    assert_eq!(scan.detected_mods[1].matched_files.len(), 2);

    assert_eq!(scan.detected_mods[2].mod_id, "hunger-and-thirst");
    assert_eq!(scan.detected_mods[2].matched_files.len(), 1);

    // Remaining unmanaged files should keep merger output, random pak, and UE4SS core
    assert!(scan
        .remaining_unmanaged_files
        .iter()
        .any(|f| f.ends_with("RandomUnrelated_P.pak")));
    assert!(scan
        .remaining_unmanaged_files
        .iter()
        .any(|f| f.ends_with("pakchunk999-irrmm_P.pak")));

    // Adopt all 3 detected mods
    let adopt_report = adopt_existing_mods(
        &manifest,
        &[
            "secure-containers".into(),
            "safehouse-overhaul".into(),
            "hunger-and-thirst".into(),
        ],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();

    assert_eq!(adopt_report.adopted_mods.len(), 3);
    assert_eq!(adopt_report.total_files_adopted, 6);

    // Diff engine now considers all 3 mods synced!
    let diff = diff_against_game_install(&manifest, &ledger, &install, None).unwrap();
    assert!(diff.missing_mods.is_empty());
    assert!(diff.outdated_mods.is_empty());
    assert_eq!(diff.synced_mod_ids.len(), 3);

    // UE4SS mods.txt enabled SafehouseOverhaul
    let mods_txt = ModsTxt::load_or_default(&install.ue4ss_dir.join("Mods/mods.txt")).unwrap();
    assert_eq!(mods_txt.is_enabled("SafehouseOverhaul"), Some(true));

    // Vanilla Mode round-trip removes and cleanly restores all adopted files from Staging Area
    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!install.mods_dir.join("SecureContainers_P.pak").exists());
    assert!(!so_lua.exists());

    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert_eq!(
        fs::read(install.mods_dir.join("SecureContainers_P.pak")).unwrap(),
        b"sc-pak"
    );
    assert_eq!(fs::read(&so_lua).unwrap(), b"print('safehouse')");
}

#[test]
fn curator_export_fingerprints_adopted_mods_and_enables_verified_and_mismatch_detection() {
    let tmp = tempdir().unwrap();
    let curator_install = create_mock_game_dir(&tmp.path().join("curator_game")).unwrap();
    let curator_layout = AppDataLayout::new(tmp.path().join("curator_appdata"));

    // Curator has Secure Containers + a Synced Config
    let pak_path = curator_install.mods_dir.join("SecureContainers_P.pak");
    fs::write(&pak_path, b"exact-v1.1.10-bytes").unwrap();
    let cfg_rel = "Binaries/Win64/ue4ss/Mods/SecureContainers/config.ini";
    let cfg_path = curator_install.project_dir.join(cfg_rel);
    fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
    fs::write(&cfg_path, b"[Settings]\nSlots=6\n").unwrap();
    let cfg_sha = sha256_file(&cfg_path).unwrap();

    let manifest = build_manifest(vec![mod_entry(
        "secure-containers",
        "Secure Containers",
        "1.1.10",
        '1',
        vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        vec![SyncedConfig {
            repo_path: "configs/secure-containers/config.ini".into(),
            target_rel_path: cfg_rel.into(),
            policy: ConfigPolicy::AlwaysSync,
            sha256: cfg_sha,
        }],
    )]);

    // Curator adopts existing mod, then exports Squad Pack with ledger
    let mut curator_ledger = DeploymentLedger::default();
    adopt_existing_mods(
        &manifest,
        &["secure-containers".into()],
        &curator_install,
        &curator_layout,
        &mut curator_ledger,
    )
    .unwrap();

    let export_dir = tmp.path().join("exported-pack");
    let export_report = export_squad_pack_with_ledger(
        &manifest,
        &curator_install,
        Some(&curator_ledger),
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.0.1".into(),
            tested_steam_build_id: "15432100".into(),
        },
    )
    .unwrap();

    assert_eq!(export_report.fingerprinted_mods, 1);

    let exported_json = fs::read_to_string(export_dir.join("manifest.json")).unwrap();
    let exported_manifest = SquadPackManifest::parse_and_validate(&exported_json).unwrap();
    assert_eq!(exported_manifest.mods[0].expected_files.len(), 1);
    assert_eq!(
        exported_manifest.mods[0].expected_files[0].rel_path,
        "Content/Paks/~mods/SecureContainers_P.pak"
    );

    // Squad Member A has the EXACT same file -> Verified!
    let member_a_install = create_mock_game_dir(&tmp.path().join("member_a_game")).unwrap();
    let member_a_layout = AppDataLayout::new(tmp.path().join("member_a_appdata"));
    fs::write(
        member_a_install.mods_dir.join("SecureContainers_P.pak"),
        b"exact-v1.1.10-bytes",
    )
    .unwrap();

    let mut member_a_ledger = DeploymentLedger::default();
    let scan_a = scan_existing_mods(&exported_manifest, &member_a_install, &member_a_ledger).unwrap();
    assert_eq!(scan_a.detected_mods.len(), 1);
    assert_eq!(scan_a.detected_mods[0].confidence, DetectionConfidence::Verified);

    let adopted_a = adopt_existing_mods(
        &exported_manifest,
        &["secure-containers".into()],
        &member_a_install,
        &member_a_layout,
        &mut member_a_ledger,
    )
    .unwrap();
    assert_eq!(adopted_a.adopted_mods[0].confidence, DetectionConfidence::Verified);

    // Squad Member B has an OLDER version of the pak -> VersionMismatch & adoption blocked!
    let member_b_install = create_mock_game_dir(&tmp.path().join("member_b_game")).unwrap();
    let member_b_layout = AppDataLayout::new(tmp.path().join("member_b_appdata"));
    fs::write(
        member_b_install.mods_dir.join("SecureContainers_P.pak"),
        b"older-v1.1.8-bytes",
    )
    .unwrap();

    let mut member_b_ledger = DeploymentLedger::default();
    let scan_b = scan_existing_mods(&exported_manifest, &member_b_install, &member_b_ledger).unwrap();
    assert_eq!(scan_b.detected_mods.len(), 1);
    assert_eq!(
        scan_b.detected_mods[0].confidence,
        DetectionConfidence::VersionMismatch
    );
    assert_eq!(scan_b.detected_mods[0].mismatched_files.len(), 1);

    let err = adopt_existing_mods(
        &exported_manifest,
        &["secure-containers".into()],
        &member_b_install,
        &member_b_layout,
        &mut member_b_ledger,
    )
    .unwrap_err();
    assert!(matches!(err, AdoptError::VersionMismatch(_)));
}

#[test]
fn adopt_rejects_when_vanilla_mode_is_active() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    let manifest = build_manifest(vec![]);
    let mut ledger = DeploymentLedger {
        vanilla_mode: true,
        ..DeploymentLedger::default()
    };

    let err = adopt_existing_mods(&manifest, &[], &install, &layout, &mut ledger).unwrap_err();
    assert!(matches!(err, AdoptError::VanillaModeActive));
}

#[test]
fn review_regressions_quarantine_selective_mods_txt_configs_validation_and_version_guard() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // 1. Unsafe expected_files path is rejected by manifest validation
    let mut bad_mod = mod_entry("bad", "Bad Mod", "1.0.0", '9', vec![], vec![]);
    bad_mod.expected_files.push(ExpectedFile {
        rel_path: "../escape.pak".into(),
        sha256: dummy_sha('e'),
    });
    let bad_manifest = build_manifest(vec![bad_mod]);
    let ledger = DeploymentLedger::default();
    let err = scan_existing_mods(&bad_manifest, &install, &ledger).unwrap_err();
    assert!(matches!(err, AdoptError::Manifest(_)));

    // 2. UE4SS mod with pre-enabled mods.txt + SyncedConfig inside mod folder + unrelated file
    let lua_script = install.ue4ss_dir.join("Mods/SwapReload/Scripts/main.lua");
    let cfg_rel = "Binaries/Win64/ue4ss/Mods/SwapReload/config.ini";
    let cfg_path = install.project_dir.join(cfg_rel);
    fs::create_dir_all(lua_script.parent().unwrap()).unwrap();
    fs::write(&lua_script, b"-- swap reload").unwrap();
    fs::write(&cfg_path, b"[SwapReload]\nEnabled=1\n").unwrap();
    let cfg_sha = sha256_file(&cfg_path).unwrap();

    // Pre-populate mods.txt with SwapReload already enabled
    let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
    fs::write(&mods_txt_path, "SwapReload : 1\n").unwrap();

    // Unrelated extra pak to quarantine selectively
    fs::write(install.mods_dir.join("ExtraUnrelated_P.pak"), b"extra").unwrap();

    let manifest = build_manifest(vec![mod_entry(
        "swap-reload",
        "Swap Reload",
        "1.0.1",
        '4',
        vec![InstallRule {
            from: "ue4ss/Mods/SwapReload".into(),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }],
        vec![SyncedConfig {
            repo_path: "configs/swap-reload/config.ini".into(),
            target_rel_path: cfg_rel.into(),
            policy: ConfigPolicy::AlwaysSync,
            sha256: cfg_sha,
        }],
    )]);

    let mut ledger = DeploymentLedger::default();
    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();
    assert_eq!(scan.detected_mods.len(), 1);
    // SyncedConfig file must NOT be swept into the mod's payload files
    assert_eq!(
        scan.detected_mods[0].matched_files,
        vec!["Binaries/Win64/ue4ss/Mods/SwapReload/Scripts/main.lua"]
    );

    // Selective quarantine of remaining_unmanaged_files must NOT touch SwapReload
    let q_report = quarantine_selected_unmanaged_files(
        &install,
        &ledger,
        &["Content/Paks/~mods/ExtraUnrelated_P.pak".into()],
        &layout.pre_existing_backup_dir(),
    )
    .unwrap();
    assert_eq!(q_report.quarantined_files.len(), 1);
    assert!(!install.mods_dir.join("ExtraUnrelated_P.pak").exists());
    assert!(lua_script.is_file());

    // Adopting SwapReload must still record mods.txt in ledger.files even though already enabled
    adopt_existing_mods(&manifest, &["swap-reload".into()], &install, &layout, &mut ledger)
        .unwrap();
    assert!(ledger.contains_rel_path("Binaries/Win64/ue4ss/Mods/mods.txt"));

    // 3. Curator export must NOT stamp expected_files when manifest version was bumped ahead of ledger
    let mut bumped_manifest = manifest.clone();
    bumped_manifest.mods[0].version = "1.0.2".into();
    let export_dir = tmp.path().join("export-bumped");
    let export_report = export_squad_pack_with_ledger(
        &bumped_manifest,
        &install,
        Some(&ledger),
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.0.2".into(),
            tested_steam_build_id: "15432100".into(),
        },
    )
    .unwrap();
    assert_eq!(export_report.fingerprinted_mods, 0);
}

#[test]
fn heuristic_detects_singular_and_loose_content_paks_while_ignoring_vanilla_paks() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Real-world manual installs placed directly in Content/Paks/
    fs::write(
        install.paks_dir.join("pakchunk958-SecureContainer_P.pak"),
        b"secure-container-bytes",
    )
    .unwrap();
    fs::write(
        install.paks_dir.join("pakchunk64-DrugsPlus.pak"),
        b"drugs-plus-bytes",
    )
    .unwrap();

    // Vanilla game paks & merger output in Content/Paks/ (must NEVER be matched or unmanaged)
    fs::write(install.paks_dir.join("pakchunk0-Windows.pak"), b"vanilla").unwrap();
    fs::write(install.paks_dir.join("Test_C-Windows.pak"), b"vanilla2").unwrap();
    fs::write(install.paks_dir.join("global.ucas"), b"global").unwrap();
    fs::write(install.paks_dir.join("pakchunk999-irrmm_P.pak"), b"merged").unwrap();

    let manifest = build_manifest(vec![
        mod_entry(
            "secure-containers",
            "Secure Containers",
            "1.1.10",
            '1',
            vec![InstallRule {
                from: ".".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            vec![],
        ),
        mod_entry(
            "drugs-plus",
            "Drugs Plus",
            "3",
            '2',
            vec![InstallRule {
                from: ".".into(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            vec![],
        ),
    ]);

    let mut ledger = DeploymentLedger::default();
    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();

    assert_eq!(scan.detected_mods.len(), 2);
    assert_eq!(scan.detected_mods[0].mod_id, "secure-containers");
    assert_eq!(
        scan.detected_mods[0].matched_files,
        vec!["Content/Paks/pakchunk958-SecureContainer_P.pak"]
    );
    assert_eq!(scan.detected_mods[1].mod_id, "drugs-plus");
    assert_eq!(
        scan.detected_mods[1].matched_files,
        vec!["Content/Paks/pakchunk64-DrugsPlus.pak"]
    );
    // Vanilla paks in Content/Paks/ must never show up in remaining_unmanaged_files
    assert!(scan.remaining_unmanaged_files.is_empty());

    // Adopting both tracks them and supports Vanilla Mode round-trip
    let adopted = adopt_existing_mods(
        &manifest,
        &["secure-containers".into(), "drugs-plus".into()],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(adopted.total_files_adopted, 2);

    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!install.paks_dir.join("pakchunk64-DrugsPlus.pak").exists());
    // Vanilla game pak must remain untouched!
    assert!(install.paks_dir.join("pakchunk0-Windows.pak").is_file());

    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert_eq!(
        fs::read(install.paks_dir.join("pakchunk64-DrugsPlus.pak")).unwrap(),
        b"drugs-plus-bytes"
    );
}

#[test]
fn detects_ue4ss_enabled_txt_mod_with_stop_word_prefixed_manifest_name() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(tmp.path()).unwrap();

    let smtk_dir = install.ue4ss_dir.join("Mods").join("ShowMeTheKeys");
    fs::create_dir_all(smtk_dir.join("Scripts")).unwrap();
    fs::write(smtk_dir.join("Scripts").join("main.lua"), b"-- lua").unwrap();
    fs::write(smtk_dir.join("enabled.txt"), b"").unwrap();

    // Manifest name has a stop-word prefix ("IRR ShowMeTheKeys") and root `.` install rule
    let manifest = build_manifest(vec![mod_entry(
        "irr-showmethekeys",
        "IRR ShowMeTheKeys",
        "1.0.0",
        'a',
        vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::Ue4ssMods,
            enable_in_mods_txt: Some(true),
        }],
        vec![],
    )]);

    let ledger = DeploymentLedger::default();
    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();

    assert_eq!(scan.detected_mods.len(), 1);
    assert_eq!(scan.detected_mods[0].mod_id, "irr-showmethekeys");
    assert_eq!(scan.detected_mods[0].confidence, DetectionConfidence::Heuristic);
    assert_eq!(
        scan.detected_mods[0].matched_files,
        vec![
            "Binaries/Win64/ue4ss/Mods/ShowMeTheKeys/Scripts/main.lua",
            "Binaries/Win64/ue4ss/Mods/ShowMeTheKeys/enabled.txt",
        ]
    );
    assert!(scan.remaining_unmanaged_files.is_empty());
}

#[test]
fn tier1_expected_files_falls_back_from_legacy_mods_dir_to_content_paks_with_sha256_verification() {
    let tmp = tempdir().unwrap();
    let install = create_mock_game_dir(&tmp.path().join("game")).unwrap();
    let layout = AppDataLayout::new(tmp.path().join("appdata"));

    // Files live directly in Content/Paks/ (not Content/Paks/~mods/)
    let sc_pak = install.paks_dir.join("SecureContainers_P.pak");
    let sc_ucas = install.paks_dir.join("SecureContainers_P.ucas");
    fs::write(&sc_pak, b"exact-v1-pak").unwrap();
    fs::write(&sc_ucas, b"exact-v1-ucas").unwrap();

    let ap_pak = install.paks_dir.join("ArmorPlates_P.pak");
    fs::write(&ap_pak, b"older-version-bytes").unwrap();

    // Older manifest whose expected_files still point to Content/Paks/~mods/<file>
    let mut sc_mod = mod_entry(
        "secure-containers",
        "Secure Containers",
        "1.1.10",
        '1',
        vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        vec![],
    );
    sc_mod.expected_files = vec![
        ExpectedFile {
            rel_path: "Content/Paks/~mods/SecureContainers_P.pak".into(),
            sha256: sha256_file(&sc_pak).unwrap(),
        },
        ExpectedFile {
            rel_path: "Content/Paks/~mods/SecureContainers_P.ucas".into(),
            sha256: sha256_file(&sc_ucas).unwrap(),
        },
    ];

    let mut ap_mod = mod_entry(
        "armor-plates",
        "Armor Plates",
        "1.1.5",
        '2',
        vec![InstallRule {
            from: ".".into(),
            to: InstallTarget::PaksMods,
            enable_in_mods_txt: None,
        }],
        vec![],
    );
    ap_mod.expected_files = vec![ExpectedFile {
        rel_path: "Content/Paks/~mods/ArmorPlates_P.pak".into(),
        sha256: dummy_sha('f'),
    }];

    let manifest = build_manifest(vec![sc_mod, ap_mod]);
    let mut ledger = DeploymentLedger::default();

    let scan = scan_existing_mods(&manifest, &install, &ledger).unwrap();
    assert_eq!(scan.detected_mods.len(), 2);

    let sc_detected = scan
        .detected_mods
        .iter()
        .find(|d| d.mod_id == "secure-containers")
        .expect("secure-containers should be detected via Content/Paks fallback");
    assert_eq!(sc_detected.confidence, DetectionConfidence::Verified);
    assert_eq!(
        sc_detected.matched_files,
        vec![
            "Content/Paks/SecureContainers_P.pak",
            "Content/Paks/SecureContainers_P.ucas",
        ]
    );
    assert!(sc_detected.mismatched_files.is_empty());

    let ap_detected = scan
        .detected_mods
        .iter()
        .find(|d| d.mod_id == "armor-plates")
        .expect("armor-plates should be detected via Content/Paks fallback");
    assert_eq!(ap_detected.confidence, DetectionConfidence::VersionMismatch);
    assert_eq!(
        ap_detected.matched_files,
        vec!["Content/Paks/ArmorPlates_P.pak"]
    );
    assert_eq!(
        ap_detected.mismatched_files,
        vec!["Content/Paks/ArmorPlates_P.pak"]
    );

    // Adopting Verified mod tracks Content/Paks/<file> and round-trips Vanilla Mode
    let adopted = adopt_existing_mods(
        &manifest,
        &["secure-containers".into()],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(adopted.total_files_adopted, 2);
    assert!(ledger.contains_rel_path("Content/Paks/SecureContainers_P.pak"));
    assert!(ledger.contains_rel_path("Content/Paks/SecureContainers_P.ucas"));

    enable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert!(!sc_pak.exists());
    disable_vanilla_mode(&install, &layout, &mut ledger).unwrap();
    assert_eq!(fs::read(&sc_pak).unwrap(), b"exact-v1-pak");

    // VersionMismatch mod is still blocked from adoption
    let err = adopt_existing_mods(
        &manifest,
        &["armor-plates".into()],
        &install,
        &layout,
        &mut ledger,
    )
    .unwrap_err();
    assert!(matches!(err, AdoptError::VersionMismatch(_)));
}
