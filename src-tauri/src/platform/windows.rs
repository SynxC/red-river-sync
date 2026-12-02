use std::fs;
use std::path::PathBuf;

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

use crate::platform::steam::{detect_game_install_in_libraries, parse_library_folders};
use crate::platform::{GameInstall, GamePlatform, PlatformError, INCURSION_RED_RIVER_APP_ID};

pub struct WindowsPlatform;

impl WindowsPlatform {
    fn find_steam_root() -> Result<PathBuf, PlatformError> {
        let candidates = [
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
            (
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Valve\Steam",
                "InstallPath",
            ),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
        ];

        for (hkey, subkey, value_name) in candidates {
            let root = RegKey::predef(hkey);
            if let Ok(key) = root.open_subkey(subkey) {
                if let Ok(path) = key.get_value::<String, _>(value_name) {
                    let candidate = PathBuf::from(path);
                    if candidate.is_dir() {
                        return Ok(candidate);
                    }
                }
            }
        }

        Err(PlatformError::GameNotFound(
            "Steam installation path not found in Windows Registry".into(),
        ))
    }
}

impl GamePlatform for WindowsPlatform {
    fn discover_game(&self) -> Result<GameInstall, PlatformError> {
        let steam_root = Self::find_steam_root()?;
        let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");

        let mut libraries = if vdf_path.is_file() {
            let contents = fs::read_to_string(&vdf_path)?;
            parse_library_folders(&contents)?
        } else {
            Vec::new()
        };

        if !libraries.iter().any(|p| p == &steam_root) {
            libraries.insert(0, steam_root);
        }

        detect_game_install_in_libraries(&libraries, INCURSION_RED_RIVER_APP_ID)
    }
}
