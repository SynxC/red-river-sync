use std::io;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const NXM_HKCU_SUBKEY: &str = r"Software\Classes\nxm";
pub const NXM_HKCU_COMMAND_SUBKEY: &str = r"Software\Classes\nxm\shell\open\command";
const DEFAULT_PROTOCOL_DESCRIPTION: &str = "URL:NXM Protocol";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NxmHandlerSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_protocol: Option<String>,
    pub command: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NxmRegistrationState {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_handler: Option<NxmHandlerSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum NxmProtocolStatus {
    RegisteredToSelf { command: String },
    RegisteredToOther { command: String },
    Unregistered,
}

#[derive(Debug, Error)]
pub enum NxmRegistryError {
    #[error("invalid executable path for nxm:// handler: '{0}'")]
    InvalidExePath(String),
    #[error("registry I/O error: {0}")]
    Io(#[from] io::Error),
}

pub trait NxmRegistryStore: Send + Sync {
    fn read_handler(&self) -> Result<Option<NxmHandlerSnapshot>, NxmRegistryError>;
    fn write_handler(&self, snapshot: &NxmHandlerSnapshot) -> Result<(), NxmRegistryError>;
    fn delete_handler(&self) -> Result<(), NxmRegistryError>;
}

impl<T: NxmRegistryStore + ?Sized> NxmRegistryStore for &T {
    fn read_handler(&self) -> Result<Option<NxmHandlerSnapshot>, NxmRegistryError> {
        (**self).read_handler()
    }

    fn write_handler(&self, snapshot: &NxmHandlerSnapshot) -> Result<(), NxmRegistryError> {
        (**self).write_handler(snapshot)
    }

    fn delete_handler(&self) -> Result<(), NxmRegistryError> {
        (**self).delete_handler()
    }
}

impl<'a> NxmRegistryStore for Box<dyn NxmRegistryStore + 'a> {
    fn read_handler(&self) -> Result<Option<NxmHandlerSnapshot>, NxmRegistryError> {
        (**self).read_handler()
    }

    fn write_handler(&self, snapshot: &NxmHandlerSnapshot) -> Result<(), NxmRegistryError> {
        (**self).write_handler(snapshot)
    }

    fn delete_handler(&self) -> Result<(), NxmRegistryError> {
        (**self).delete_handler()
    }
}

#[cfg(windows)]
pub fn platform_nxm_registrar<'a>(
    _dev_store: &'a InMemoryNxmRegistryStore,
) -> NxmRegistrar<Box<dyn NxmRegistryStore + 'a>> {
    NxmRegistrar::new(Box::new(WindowsNxmRegistryStore))
}

#[cfg(not(windows))]
pub fn platform_nxm_registrar<'a>(
    dev_store: &'a InMemoryNxmRegistryStore,
) -> NxmRegistrar<Box<dyn NxmRegistryStore + 'a>> {
    NxmRegistrar::new(Box::new(dev_store))
}

/// Restores the in-memory dev `nxm://` store on startup from persisted settings
/// (no-op on Windows where the real HKCU registry is the source of truth).
pub fn hydrate_dev_store_from_state(
    dev_store: &InMemoryNxmRegistryStore,
    exe_path: &str,
    state: &NxmRegistrationState,
) {
    #[cfg(not(windows))]
    if state.enabled {
        if let Ok(command) = NxmRegistrar::<&InMemoryNxmRegistryStore>::format_command(exe_path) {
            let _ = dev_store.write_handler(&NxmHandlerSnapshot {
                default_description: Some(DEFAULT_PROTOCOL_DESCRIPTION.to_string()),
                url_protocol: Some(String::new()),
                command,
            });
        }
    }
    #[cfg(windows)]
    {
        let _ = (dev_store, exe_path, state);
    }
}

#[derive(Debug, Default)]
pub struct InMemoryNxmRegistryStore {
    current: Mutex<Option<NxmHandlerSnapshot>>,
}

impl InMemoryNxmRegistryStore {
    pub fn empty() -> Self {
        Self {
            current: Mutex::new(None),
        }
    }

    pub fn with_existing(snapshot: NxmHandlerSnapshot) -> Self {
        Self {
            current: Mutex::new(Some(snapshot)),
        }
    }
}

impl NxmRegistryStore for InMemoryNxmRegistryStore {
    fn read_handler(&self) -> Result<Option<NxmHandlerSnapshot>, NxmRegistryError> {
        Ok(self.current.lock().expect("in-memory registry lock").clone())
    }

    fn write_handler(&self, snapshot: &NxmHandlerSnapshot) -> Result<(), NxmRegistryError> {
        *self.current.lock().expect("in-memory registry lock") = Some(snapshot.clone());
        Ok(())
    }

    fn delete_handler(&self) -> Result<(), NxmRegistryError> {
        *self.current.lock().expect("in-memory registry lock") = None;
        Ok(())
    }
}

#[cfg(windows)]
pub struct WindowsNxmRegistryStore;

#[cfg(windows)]
impl NxmRegistryStore for WindowsNxmRegistryStore {
    fn read_handler(&self) -> Result<Option<NxmHandlerSnapshot>, NxmRegistryError> {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let root_key = match hkcu.open_subkey(NXM_HKCU_SUBKEY) {
            Ok(key) => key,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(NxmRegistryError::Io(err)),
        };

        let cmd_key = match hkcu.open_subkey(NXM_HKCU_COMMAND_SUBKEY) {
            Ok(key) => key,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(NxmRegistryError::Io(err)),
        };

        let command: String = match cmd_key.get_value("") {
            Ok(val) => val,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(NxmRegistryError::Io(err)),
        };

        let default_description = root_key.get_value::<String, _>("").ok();
        let url_protocol = root_key.get_value::<String, _>("URL Protocol").ok();

        Ok(Some(NxmHandlerSnapshot {
            default_description,
            url_protocol,
            command,
        }))
    }

    fn write_handler(&self, snapshot: &NxmHandlerSnapshot) -> Result<(), NxmRegistryError> {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (root_key, _) = hkcu.create_subkey(NXM_HKCU_SUBKEY)?;
        match snapshot.default_description {
            Some(ref desc) => root_key.set_value("", desc)?,
            None => match root_key.delete_value("") {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(NxmRegistryError::Io(err)),
            },
        }
        match snapshot.url_protocol {
            Some(ref proto) => root_key.set_value("URL Protocol", proto)?,
            None => match root_key.delete_value("URL Protocol") {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(NxmRegistryError::Io(err)),
            },
        }

        let (cmd_key, _) = hkcu.create_subkey(NXM_HKCU_COMMAND_SUBKEY)?;
        cmd_key.set_value("", &snapshot.command)?;
        Ok(())
    }

    fn delete_handler(&self) -> Result<(), NxmRegistryError> {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        match hkcu.delete_subkey_all(NXM_HKCU_SUBKEY) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(NxmRegistryError::Io(err)),
        }
    }
}

pub struct NxmRegistrar<S: NxmRegistryStore> {
    store: S,
}

impl<S: NxmRegistryStore> NxmRegistrar<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn format_command(exe_path: &str) -> Result<String, NxmRegistryError> {
        let trimmed = exe_path.trim();
        if trimmed.is_empty() {
            return Err(NxmRegistryError::InvalidExePath(exe_path.to_string()));
        }
        Ok(format!("\"{trimmed}\" \"%1\""))
    }

    pub fn status(&self, exe_path: &str) -> Result<NxmProtocolStatus, NxmRegistryError> {
        let expected_cmd = Self::format_command(exe_path)?;
        match self.store.read_handler()? {
            None => Ok(NxmProtocolStatus::Unregistered),
            Some(snapshot) if snapshot.command.eq_ignore_ascii_case(&expected_cmd) => {
                Ok(NxmProtocolStatus::RegisteredToSelf {
                    command: snapshot.command,
                })
            }
            Some(snapshot) => Ok(NxmProtocolStatus::RegisteredToOther {
                command: snapshot.command,
            }),
        }
    }

    pub fn register(
        &self,
        exe_path: &str,
        existing_backup: Option<NxmHandlerSnapshot>,
    ) -> Result<NxmRegistrationState, NxmRegistryError> {
        let command = Self::format_command(exe_path)?;
        let current = self.store.read_handler()?;

        let previous_handler = match current {
            Some(ref existing) if existing.command.eq_ignore_ascii_case(&command) => existing_backup,
            other => other,
        };

        let target_snapshot = NxmHandlerSnapshot {
            default_description: Some(DEFAULT_PROTOCOL_DESCRIPTION.to_string()),
            url_protocol: Some(String::new()),
            command,
        };
        self.store.write_handler(&target_snapshot)?;

        Ok(NxmRegistrationState {
            enabled: true,
            previous_handler,
        })
    }

    pub fn unregister(
        &self,
        exe_path: &str,
        previous_handler: Option<&NxmHandlerSnapshot>,
    ) -> Result<NxmRegistrationState, NxmRegistryError> {
        if matches!(
            self.status(exe_path)?,
            NxmProtocolStatus::RegisteredToSelf { .. }
        ) {
            match previous_handler {
                Some(prior) => self.store.write_handler(prior)?,
                None => self.store.delete_handler()?,
            }
        }

        Ok(NxmRegistrationState {
            enabled: false,
            previous_handler: None,
        })
    }
}
