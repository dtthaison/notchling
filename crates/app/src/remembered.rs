use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use notchling_engine::settings::Settings;
use notchling_engine::vault::store::{KeychainError, VaultKeychain};
use notchling_locale as t;

use crate::actions::Choice;
use crate::chat::data::DataRoot;
use crate::switches::feed::SwitchChoice;
use crate::switches::restart::Area;
use crate::switches::Switch;
use crate::welcome::own::{Flags, FIRST_RUN_KEY};

pub const SERVICE: &str = "Notchling Switch Choices";
pub const ACCOUNT: &str = "switches";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Moved,
    Unreadable(String),
}

pub trait SwitchStore: Send + Sync {
    fn get(&self, area: Area) -> bool;
    fn set(&self, area: Area, on: bool) -> Result<(), String>;
    fn ask(&self) -> Option<Ask> {
        None
    }
    fn answered(&self) {}
}

fn key(area: Area) -> &'static str {
    match area {
        Area::Acting => "acting",
        Area::Bridge => "bridge",
        Area::Accounts => "accounts",
        Area::Vault => "vault",
        Area::Install => "install",
        Area::Machines => "machines",
        Area::Bots => "bots",
    }
}

fn file_key(area: Area) -> String {
    format!("{}On", key(area))
}

pub struct FileStore {
    pub file: PathBuf,
}

impl SwitchStore for FileStore {
    fn get(&self, area: Area) -> bool {
        Flags {
            file: self.file.clone(),
        }
        .get(&file_key(area))
    }

    fn set(&self, area: Area, on: bool) -> Result<(), String> {
        Flags {
            file: self.file.clone(),
        }
        .set_choice(&file_key(area), on)
    }
}

pub struct NoStore;

impl SwitchStore for NoStore {
    fn get(&self, _: Area) -> bool {
        false
    }

    fn set(&self, _: Area, _: bool) -> Result<(), String> {
        Err("there is nowhere to keep the choice".into())
    }
}

pub struct Kept {
    pub store: Arc<dyn SwitchStore>,
    pub area: Area,
}

impl Choice for Kept {
    fn get(&self) -> bool {
        SwitchStore::get(self.store.as_ref(), self.area)
    }

    fn set(&self, on: bool) -> Result<(), String> {
        SwitchStore::set(self.store.as_ref(), self.area, on)
    }
}

impl SwitchChoice for Arc<dyn SwitchStore> {
    fn get(&self, switch: Switch) -> bool {
        SwitchStore::get(self.as_ref(), Area::of(switch))
    }

    fn set(&self, switch: Switch, on: bool) -> Result<(), String> {
        SwitchStore::set(self.as_ref(), Area::of(switch), on)
    }

    fn ask(&self) -> Option<Ask> {
        SwitchStore::ask(self.as_ref())
    }

    fn answered(&self) {
        SwitchStore::answered(self.as_ref())
    }
}

enum Loaded {
    Unread,
    Absent,
    Kept(BTreeSet<String>),
    Garbled(String),
    Refused(String),
}

pub struct ItemStore {
    item: Box<dyn VaultKeychain>,
    file: PathBuf,
    set_up: bool,
    loaded: Mutex<Loaded>,
}

impl ItemStore {
    pub fn new(item: Box<dyn VaultKeychain>, file: PathBuf) -> ItemStore {
        let set_up = Flags { file: file.clone() }.get(FIRST_RUN_KEY);
        ItemStore {
            item,
            file,
            set_up,
            loaded: Mutex::new(Loaded::Unread),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Loaded) -> T) -> T {
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*loaded, Loaded::Unread) {
            *loaded = self.read();
        }
        f(&mut loaded)
    }

    fn read(&self) -> Loaded {
        match self.item.read() {
            Ok(None) => Loaded::Absent,
            Ok(Some(data)) => match serde_json::from_slice::<Vec<String>>(&data) {
                Ok(on) => Loaded::Kept(on.into_iter().collect()),
                Err(e) => Loaded::Garbled(t::settings::switches_keychain_failed(&e.to_string())),
            },
            Err(e) => Loaded::Refused(why(&e)),
        }
    }

    fn save(&self, loaded: &mut Loaded, on: BTreeSet<String>) -> Result<(), String> {
        let list: Vec<&String> = on.iter().collect();
        let data = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
        match self.item.write(&data) {
            Ok(()) => {
                *loaded = Loaded::Kept(on);
                self.drop_file_keys();
                Ok(())
            }
            Err(e) => {
                let why = why(&e);
                *loaded = Loaded::Refused(why.clone());
                Err(why)
            }
        }
    }

    fn drop_file_keys(&self) {
        let Ok(mut settings) = Settings::open(&self.file) else {
            return;
        };
        for area in Area::ALL {
            let name = file_key(area);
            if settings.raw(&name).is_some() {
                let _ = settings.remove(&name);
            }
        }
    }
}

fn why(error: &KeychainError) -> String {
    match error {
        KeychainError::Denied => t::settings::switches_keychain_denied().to_owned(),
        other => t::settings::switches_keychain_failed(&other.to_string()),
    }
}

impl SwitchStore for ItemStore {
    fn get(&self, area: Area) -> bool {
        self.with(|loaded| matches!(loaded, Loaded::Kept(on) if on.contains(key(area))))
    }

    fn set(&self, area: Area, on: bool) -> Result<(), String> {
        self.with(|loaded| {
            let mut next = match loaded {
                Loaded::Refused(why) => return Err(why.clone()),
                Loaded::Kept(kept) if kept.contains(key(area)) == on => return Ok(()),
                Loaded::Kept(kept) => kept.clone(),
                Loaded::Absent if !on => return Ok(()),
                _ => BTreeSet::new(),
            };
            if on {
                next.insert(key(area).to_owned());
            } else {
                next.remove(key(area));
            }
            self.save(loaded, next)
        })
    }

    fn ask(&self) -> Option<Ask> {
        self.with(|loaded| match loaded {
            Loaded::Absent => self.set_up.then_some(Ask::Moved),
            Loaded::Garbled(why) | Loaded::Refused(why) => Some(Ask::Unreadable(why.clone())),
            Loaded::Unread | Loaded::Kept(_) => None,
        })
    }

    fn answered(&self) {
        self.with(|loaded| {
            if matches!(loaded, Loaded::Absent | Loaded::Garbled(_)) {
                let _ = self.save(loaded, BTreeSet::new());
            }
        })
    }
}

#[cfg(all(target_os = "macos", not(test)))]
struct SecurityItem;

#[cfg(all(target_os = "macos", not(test)))]
impl VaultKeychain for SecurityItem {
    fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
        match security_framework::passwords::get_generic_password(SERVICE, ACCOUNT) {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, data)
            .map_err(keychain_error)
    }
}

#[cfg(all(target_os = "macos", not(test)))]
fn keychain_error(e: security_framework::base::Error) -> KeychainError {
    match e.code() {
        -128 | -25293 | -25308 => KeychainError::Denied,
        code => KeychainError::Other(code, e.message().unwrap_or_else(|| "error".into())),
    }
}

fn is_the_real_folder(root: &DataRoot) -> bool {
    root.fixture.is_none()
        && notchling_platform::paths::data_dir().as_deref() == Some(root.data_dir.as_path())
}

#[cfg(all(target_os = "macos", not(test)))]
pub fn for_run(root: &DataRoot) -> Arc<dyn SwitchStore> {
    static ONE: std::sync::OnceLock<Arc<ItemStore>> = std::sync::OnceLock::new();
    if !is_the_real_folder(root) {
        return Arc::new(NoStore);
    }
    ONE.get_or_init(|| {
        let file = root.data_dir.join("settings.json");
        Arc::new(ItemStore::new(Box::new(SecurityItem), file))
    })
    .clone()
}

#[cfg(all(target_os = "macos", test))]
pub fn for_run(root: &DataRoot) -> Arc<dyn SwitchStore> {
    let _ = is_the_real_folder(root);
    Arc::new(NoStore)
}

#[cfg(not(target_os = "macos"))]
pub fn for_run(root: &DataRoot) -> Arc<dyn SwitchStore> {
    if !is_the_real_folder(root) {
        return Arc::new(NoStore);
    }
    Arc::new(FileStore {
        file: root.data_dir.join("settings.json"),
    })
}

#[cfg(test)]
#[path = "remembered_tests.rs"]
mod tests;
