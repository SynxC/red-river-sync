use std::fs;
use std::path::{Path, PathBuf};

use crate::platform::steam::detect_game_install_in_libraries;
use crate::platform::{GameInstall, GamePlatform, PlatformError, INCURSION_RED_RIVER_APP_ID};

pub const DEFAULT_MOCK_BUILD_ID: &str = "16500000";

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
