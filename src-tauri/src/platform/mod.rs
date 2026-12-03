pub mod macos;
pub mod steam;
#[cfg(windows)]
pub mod windows;

use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const INCURSION_RED_RIVER_APP_ID: u32 = 2116120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameInstall {
    pub game_root: PathBuf,
    pub project_dir: PathBuf,
    pub paks_dir: PathBuf,
    pub mods_dir: PathBuf,
    pub logic_mods_dir: PathBuf,
    pub ue4ss_dir: PathBuf,
    pub steam_build_id: Option<String>,
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("failed to parse Steam file: {0}")]
    ParseError(String),
    #[error("game installation not found: {0}")]
    GameNotFound(String),
    #[error("project subfolder not found under game root: {0}")]
    ProjectSubfolderNotFound(PathBuf),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub trait GamePlatform: Send + Sync {
    fn discover_game(&self) -> Result<GameInstall, PlatformError>;

    fn resolve_game_install(&self, game_root: &Path) -> Result<GameInstall, PlatformError> {
        let build_id = self.read_steam_build_id(game_root)?;
        steam::build_game_install(game_root, build_id)
    }

    fn read_steam_build_id(&self, game_root: &Path) -> Result<Option<String>, PlatformError> {
        steam::read_build_id_for_game_root(game_root, INCURSION_RED_RIVER_APP_ID)
    }

    /// Launches a `steam://` URL on the current platform.
    ///
    /// Returns `Ok(false)` when handed off to the real OS/Steam handler, or
    /// `Ok(true)` when simulated in a mock dev sandbox (e.g. macOS).
    fn launch_steam_url(&self, url: &str) -> Result<bool, PlatformError> {
        open_external_url(url)?;
        Ok(false)
    }
}

#[cfg(windows)]
pub fn current_platform() -> Box<dyn GamePlatform> {
    Box::new(windows::WindowsPlatform)
}

#[cfg(not(windows))]
pub fn current_platform() -> Box<dyn GamePlatform> {
    Box::new(macos::MacOsPlatform::new(
        macos::MacOsPlatform::default_sandbox_root(),
    ))
}

pub fn open_external_url(url: &str) -> Result<(), PlatformError> {
    use std::process::Command;

    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn()?;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        Command::new("xdg-open").arg(url).spawn()?;
    }

    Ok(())
}

pub fn open_directory(path: &Path) -> Result<(), PlatformError> {
    use std::process::Command;

    if !path.is_dir() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("directory does not exist: {}", path.display()),
        )));
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn()?;
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer").arg(path).spawn()?;
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
    }

    Ok(())
}
