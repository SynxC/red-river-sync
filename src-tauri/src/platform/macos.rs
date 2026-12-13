use std::fs;
use std::path::{Path, PathBuf};

use crate::deploy::{is_vanilla_or_merged_pak_stem, ConfigPolicy};
use crate::layout::AppDataLayout;
use crate::ledger::{normalize_rel_path, DeployedFile, DeploymentLedger};
use crate::manifest::{
    ExpectedFile, InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource,
    SquadPackManifest, SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use crate::platform::steam::detect_game_install_in_libraries;
use crate::platform::{GameInstall, GamePlatform, PlatformError, INCURSION_RED_RIVER_APP_ID};
use crate::staging::sha256_file;

pub const DEFAULT_MOCK_BUILD_ID: &str = "16500000";
pub const DEV_SANDBOX_PACK_URL: &str = "sandbox://demo-pack";

const MOCK_INSTALL_DIR: &str = "Incursion Red River";
const MOCK_PROJECT_SUBFOLDER: &str = "Test_C";

pub fn create_mock_game_dir(sandbox_root: &Path) -> Result<GameInstall, PlatformError> {
    let steamapps = sandbox_root.join("steamapps");
    let game_root = steamapps.join("common").join(MOCK_INSTALL_DIR);
    let project_dir = game_root.join(MOCK_PROJECT_SUBFOLDER);

    fs::create_dir_all(project_dir.join("Content/Paks/~mods"))?;
    fs::create_dir_all(project_dir.join("Content/Paks/LogicMods"))?;
    fs::create_dir_all(project_dir.join("Binaries/Win64/ue4ss/Mods"))?;

    let manifest_path = steamapps.join(format!("appmanifest_{INCURSION_RED_RIVER_APP_ID}.acf"));
    if !manifest_path.is_file() {
        let acf = format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{INCURSION_RED_RIVER_APP_ID}\"\n\t\"name\"\t\t\"{MOCK_INSTALL_DIR}\"\n\t\"installdir\"\t\t\"{MOCK_INSTALL_DIR}\"\n\t\"buildid\"\t\t\"{DEFAULT_MOCK_BUILD_ID}\"\n}}\n"
        );
        fs::write(&manifest_path, acf)?;
    }

    detect_game_install_in_libraries(&[sandbox_root.to_path_buf()], INCURSION_RED_RIVER_APP_ID)
}

pub struct MacOsPlatform {
    sandbox_root: PathBuf,
}

impl MacOsPlatform {
    pub fn new(sandbox_root: PathBuf) -> Self {
        Self { sandbox_root }
    }

    pub fn default_sandbox_root() -> PathBuf {
        std::env::temp_dir().join("red-river-sync-mock-steam")
    }
}

impl GamePlatform for MacOsPlatform {
    fn discover_game(&self) -> Result<GameInstall, PlatformError> {
        create_mock_game_dir(&self.sandbox_root)
    }

    fn launch_steam_url(&self, url: &str) -> Result<bool, PlatformError> {
        eprintln!("[red-river-sync] mock sandbox Steam launch: {url}");
        Ok(true)
    }
}

pub fn dev_sandbox_pack_dir() -> PathBuf {
    MacOsPlatform::default_sandbox_root().join("demo-squad-pack")
}

/// Seeds the macOS dev sandbox with a realistic Squad Pack and pre-existing game files
/// covering every app state:
/// - `Secure Containers` (SHA-256 Verified existing mod ready to adopt)
/// - `Safehouse Overhaul` (Heuristic hybrid PAK + UE4SS existing mod ready to adopt)
/// - `Swap Reload` (Heuristic UE4SS-only existing mod ready to adopt)
/// - `Armor Plates` (Version Mismatch existing mod on disk)
/// - `Drugs Plus` (Missing mod)
/// - `Hunger and Thirst` (Already synced in ledger, with a drifted `always_sync` config)
/// - `OldPersonalReshade_P.pak` (Unrecognized unmanaged file for Quarantine)
pub fn seed_dev_sandbox(
    install: &GameInstall,
    layout: &AppDataLayout,
) -> Result<SquadPackManifest, String> {
    let pack_dir = dev_sandbox_pack_dir();
    if pack_dir.exists() {
        fs::remove_dir_all(&pack_dir).map_err(|e| format!("failed to reset demo pack dir: {e}"))?;
    }
    fs::create_dir_all(pack_dir.join("configs/hunger-and-thirst"))
        .map_err(|e| format!("failed to create demo configs dir: {e}"))?;

    // Reset mock mod directories for a clean demo state (preserving any mock vanilla paks in Content/Paks/)
    if install.paks_dir.is_dir() {
        for entry in fs::read_dir(&install.paks_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                continue;
            }
            let path = entry.path();
            let is_pak = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pak" | "ucas" | "utoc"))
                .unwrap_or(false);
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            if is_pak && !is_vanilla_or_merged_pak_stem(stem) {
                fs::remove_file(&path)
                    .map_err(|e| format!("failed to reset {}: {e}", path.display()))?;
            }
        }
    }
    for dir in [&install.mods_dir, &install.logic_mods_dir, &install.ue4ss_dir] {
        if dir.exists() {
            fs::remove_dir_all(dir)
                .map_err(|e| format!("failed to reset {}: {e}", dir.display()))?;
        }
    }
    fs::create_dir_all(&install.paks_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&install.mods_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&install.logic_mods_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(install.ue4ss_dir.join("Mods")).map_err(|e| e.to_string())?;

    // 1. Secure Containers — exact SHA-256 verified existing mod (PAK trio in Content/Paks/)
    let sc_pak = install.paks_dir.join("SecureContainers_P.pak");
    let sc_ucas = install.paks_dir.join("SecureContainers_P.ucas");
    let sc_utoc = install.paks_dir.join("SecureContainers_P.utoc");
    fs::write(&sc_pak, b"MOCK_SECURE_CONTAINERS_V1_1_10_PAK").map_err(|e| e.to_string())?;
    fs::write(&sc_ucas, b"MOCK_SECURE_CONTAINERS_V1_1_10_UCAS").map_err(|e| e.to_string())?;
    fs::write(&sc_utoc, b"MOCK_SECURE_CONTAINERS_V1_1_10_UTOC").map_err(|e| e.to_string())?;
    let sc_expected = vec![
        ExpectedFile {
            rel_path: "Content/Paks/SecureContainers_P.pak".into(),
            sha256: sha256_file(&sc_pak).map_err(|e| e.to_string())?,
        },
        ExpectedFile {
            rel_path: "Content/Paks/SecureContainers_P.ucas".into(),
            sha256: sha256_file(&sc_ucas).map_err(|e| e.to_string())?,
        },
        ExpectedFile {
            rel_path: "Content/Paks/SecureContainers_P.utoc".into(),
            sha256: sha256_file(&sc_utoc).map_err(|e| e.to_string())?,
        },
    ];

    // 2. Safehouse Overhaul — heuristic hybrid PAK + UE4SS existing mod (no expected_files)
    fs::write(
        install.paks_dir.join("SafehouseOverhaul_P.pak"),
        b"MOCK_SAFEHOUSE_OVERHAUL_V1_3_5_PAK",
    )
    .map_err(|e| e.to_string())?;
    let so_lua = install
        .ue4ss_dir
        .join("Mods/SafehouseOverhaul/Scripts/main.lua");
    fs::create_dir_all(so_lua.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&so_lua, b"-- Safehouse Overhaul Lua script\nprint('loaded')\n")
        .map_err(|e| e.to_string())?;

    // 3. Swap Reload — heuristic UE4SS-only existing mod (no expected_files)
    let sr_lua = install.ue4ss_dir.join("Mods/SwapReload/Scripts/main.lua");
    fs::create_dir_all(sr_lua.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&sr_lua, b"-- Swap Reload Lua script\n").map_err(|e| e.to_string())?;

    // 4. Armor Plates — expected_files present, but older version on disk -> Version Mismatch
    fs::write(
        install.paks_dir.join("ArmorPlates_P.pak"),
        b"MOCK_ARMOR_PLATES_OLD_V1_1_2_PAK",
    )
    .map_err(|e| e.to_string())?;

    // 5. Hunger and Thirst — already synced in ledger + staged, with a drifted Synced Config
    let ht_pak_rel = "Content/Paks/HungerAndThirst_P.pak";
    let ht_pak_disk = install.project_dir.join(ht_pak_rel);
    fs::write(&ht_pak_disk, b"MOCK_HUNGER_AND_THIRST_V1_3_1_PAK").map_err(|e| e.to_string())?;
    let ht_pak_sha = sha256_file(&ht_pak_disk).map_err(|e| e.to_string())?;

    let ht_staged = layout
        .staged_dir("hunger-and-thirst", "1.3.1")
        .join(ht_pak_rel);
    fs::create_dir_all(ht_staged.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::copy(&ht_pak_disk, &ht_staged).map_err(|e| e.to_string())?;

    let ht_cfg_repo = "configs/hunger-and-thirst/settings.ini";
    let ht_cfg_target = "Binaries/Win64/ue4ss/Mods/HungerAndThirst/settings.ini";
    let ht_cfg_repo_path = pack_dir.join(ht_cfg_repo);
    fs::write(
        &ht_cfg_repo_path,
        b"[HungerAndThirst]\nDrainRate=0.65\nCoopSync=true\n",
    )
    .map_err(|e| e.to_string())?;
    let ht_cfg_expected_sha = sha256_file(&ht_cfg_repo_path).map_err(|e| e.to_string())?;

    // Write a locally drifted config on disk so Sync Configs is immediately demonstrable
    let ht_cfg_disk = install.project_dir.join(ht_cfg_target);
    fs::create_dir_all(ht_cfg_disk.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&ht_cfg_disk, b"[HungerAndThirst]\nDrainRate=1.00\n").map_err(|e| e.to_string())?;

    // Seed UE4SS mods.txt with core entries + SwapReload + HungerAndThirst
    let mods_txt_path = install.ue4ss_dir.join("Mods/mods.txt");
    fs::write(
        &mods_txt_path,
        "BPModLoaderMod : 1\nKeybinds : 1\nSwapReload : 1\nHungerAndThirst : 1\n",
    )
    .map_err(|e| e.to_string())?;

    // 6. Unrecognized extra file for testing selective Quarantine
    fs::write(
        install.mods_dir.join("OldPersonalReshade_P.pak"),
        b"MOCK_UNMANAGED_PERSONAL_FILE",
    )
    .map_err(|e| e.to_string())?;

    let ht_archive_sha = "97c0f7ee74a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456";

    let manifest = SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Red River Squad Ops (Demo)".into(),
        pack_version: "1.4.0".into(),
        tested_steam_build_id: DEFAULT_MOCK_BUILD_ID.into(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".into(),
            source: ModSource::Direct {
                url: "https://github.com/UE4SS-RE/RE-UE4SS/releases/download/v3.0.1/UE4SS_v3.0.1.zip"
                    .into(),
            },
            sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: true,
            nexus_mod_id: 160,
            nexus_file_id: 412,
            version: "1.4.0".into(),
        },
        mods: vec![
            ModEntry {
                id: "secure-containers".into(),
                name: "Secure Containers".into(),
                author: "s10th24b".into(),
                version: "1.1.10".into(),
                enabled: true,
                optional: false,
                load_order: 10,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 101,
                    file_id: 501,
                },
                sha256: "41c105c9fa000000000000000000000000000000000000000000000000000001".into(),
                install_rules: vec![InstallRule {
                    from: ".".into(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![],
                expected_files: sc_expected,
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "safehouse-overhaul".into(),
                name: "Safehouse Overhaul".into(),
                author: "s10th24b".into(),
                version: "1.3.5".into(),
                enabled: true,
                optional: false,
                load_order: 20,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 102,
                    file_id: 502,
                },
                sha256: "71a25ac967000000000000000000000000000000000000000000000000000002".into(),
                install_rules: vec![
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
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: Some(">=3.0.0, <4.0.0".into()),
            },
            ModEntry {
                id: "swap-reload".into(),
                name: "Swap Reload".into(),
                author: "s10th24b".into(),
                version: "1.0.1".into(),
                enabled: true,
                optional: false,
                load_order: 30,
                requires_merge: false,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 103,
                    file_id: 503,
                },
                sha256: "6155d71c51000000000000000000000000000000000000000000000000000003".into(),
                install_rules: vec![InstallRule {
                    from: "ue4ss/Mods/SwapReload".into(),
                    to: InstallTarget::Ue4ssMods,
                    enable_in_mods_txt: Some(true),
                }],
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: Some(">=3.0.0".into()),
            },
            ModEntry {
                id: "armor-plates".into(),
                name: "Armor Plates".into(),
                author: "s10th24b".into(),
                version: "1.1.5".into(),
                enabled: true,
                optional: false,
                load_order: 40,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 104,
                    file_id: 504,
                },
                sha256: "f8cf5be549000000000000000000000000000000000000000000000000000004".into(),
                install_rules: vec![InstallRule {
                    from: ".".into(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![],
                expected_files: vec![ExpectedFile {
                    rel_path: "Content/Paks/ArmorPlates_P.pak".into(),
                    sha256: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
                        .into(),
                }],
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "drugs-plus".into(),
                name: "Drugs Plus".into(),
                author: "TnTfourU".into(),
                version: "3".into(),
                enabled: true,
                optional: false,
                load_order: 50,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 105,
                    file_id: 505,
                },
                sha256: "dbd158a333000000000000000000000000000000000000000000000000000005".into(),
                install_rules: vec![InstallRule {
                    from: ".".into(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![],
                expected_files: vec![],
                ue4ss_requirement: None,
            },
            ModEntry {
                id: "hunger-and-thirst".into(),
                name: "Hunger and Thirst".into(),
                author: "s10th24b".into(),
                version: "1.3.1".into(),
                enabled: true,
                optional: false,
                load_order: 60,
                requires_merge: true,
                source: ModSource::Nexus {
                    game_domain: "incursionredriver".into(),
                    mod_id: 106,
                    file_id: 506,
                },
                sha256: ht_archive_sha.into(),
                install_rules: vec![InstallRule {
                    from: ".".into(),
                    to: InstallTarget::PaksMods,
                    enable_in_mods_txt: None,
                }],
                configs: vec![SyncedConfig {
                    repo_path: ht_cfg_repo.into(),
                    target_rel_path: ht_cfg_target.into(),
                    policy: ConfigPolicy::AlwaysSync,
                    sha256: ht_cfg_expected_sha,
                }],
                expected_files: vec![ExpectedFile {
                    rel_path: ht_pak_rel.into(),
                    sha256: ht_pak_sha.clone(),
                }],
                ue4ss_requirement: None,
            },
        ],
    };

    manifest
        .validate()
        .map_err(|e| format!("demo manifest failed validation: {e}"))?;

    let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(pack_dir.join("manifest.json"), manifest_json).map_err(|e| e.to_string())?;

    // Write fresh ledger with Hunger and Thirst already synced & tracked
    let mut ledger = DeploymentLedger::default();
    let ht_source_rel = ht_staged
        .strip_prefix(layout.root())
        .ok()
        .map(normalize_rel_path);
    ledger.record_file(
        ht_pak_rel,
        DeployedFile {
            mod_id: "hunger-and-thirst".into(),
            sha256: ht_pak_sha,
            source_path: ht_source_rel,
            shared: false,
        },
    );
    ledger.record_mod("hunger-and-thirst", "1.3.1", ht_archive_sha);
    ledger
        .save_atomic(&layout.ledger_path())
        .map_err(|e| format!("failed to save demo ledger: {e}"))?;

    Ok(manifest)
}
