use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

pub trait ChoiceItem: VaultKeychain {
    fn delete(&self) -> Result<(), KeychainError>;
}

pub trait SwitchStore: Send + Sync {
    fn get(&self, area: Area) -> bool;
    fn set(&self, area: Area, on: bool) -> Result<(), String>;
    fn ask(&self) -> Option<Ask> {
        None
    }
    fn answered(&self, _on: &[Area]) {}
    fn unsaved(&self) -> bool {
        false
    }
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

    fn answered(&self, on: &[Area]) {
        SwitchStore::answered(self.as_ref(), on)
    }

    fn keep(&self, area: Area, on: bool) -> Result<(), String> {
        SwitchStore::set(self.as_ref(), area, on)
    }

    fn unsaved(&self) -> bool {
        SwitchStore::unsaved(self.as_ref())
    }
}

enum Loaded {
    Unread,
    Absent,
    Kept(BTreeSet<String>),
    Garbled(String),
    Refused(String),
}

struct State {
    loaded: Loaded,
    chosen: BTreeSet<String>,
}

pub struct ItemStore {
    item: Box<dyn ChoiceItem>,
    file: PathBuf,
    set_up: bool,
    state: Mutex<State>,
    unsaved: AtomicBool,
}

impl ItemStore {
    pub fn new(item: Box<dyn ChoiceItem>, file: PathBuf) -> ItemStore {
        let set_up = Flags { file: file.clone() }.get(FIRST_RUN_KEY);
        ItemStore {
            item,
            file,
            set_up,
            state: Mutex::new(State {
                loaded: Loaded::Unread,
                chosen: BTreeSet::new(),
            }),
            unsaved: AtomicBool::new(false),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(state.loaded, Loaded::Unread) {
            state.loaded = self.read();
            if matches!(state.loaded, Loaded::Absent) && !self.set_up {
                let _ = self.save(&mut state, BTreeSet::new());
            }
        }
        f(&mut state)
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

    fn save(&self, state: &mut State, on: BTreeSet<String>) -> Result<(), String> {
        let list: Vec<&String> = on.iter().collect();
        let data = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
        match self.item.delete().and_then(|()| self.item.write(&data)) {
            Ok(()) => {
                state.loaded = Loaded::Kept(on);
                self.unsaved.store(false, Ordering::SeqCst);
                self.drop_file_keys();
                Ok(())
            }
            Err(e) => {
                let why = why(&e);
                state.loaded = Loaded::Refused(why.clone());
                Err(why)
            }
        }
    }

    fn give_up(&self, on: bool) {
        let gone = self.item.delete().is_ok();
        if on || !gone {
            self.unsaved.store(true, Ordering::SeqCst);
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
        self.with(|state| matches!(&state.loaded, Loaded::Kept(on) if on.contains(key(area))))
    }

    fn set(&self, area: Area, on: bool) -> Result<(), String> {
        self.with(|state| {
            let name = key(area).to_owned();
            if on {
                state.chosen.insert(name.clone());
            } else {
                state.chosen.remove(&name);
            }
            let mut next = match &state.loaded {
                Loaded::Refused(why) => {
                    let why = why.clone();
                    self.give_up(on);
                    return Err(why);
                }
                Loaded::Kept(kept) if kept.contains(&name) == on => return Ok(()),
                Loaded::Kept(kept) => kept.clone(),
                Loaded::Absent if !on => return Ok(()),
                _ => BTreeSet::new(),
            };
            if on {
                next.insert(name);
            } else {
                next.remove(&name);
            }
            self.save(state, next).inspect_err(|_| self.give_up(on))
        })
    }

    fn ask(&self) -> Option<Ask> {
        self.with(|state| match &state.loaded {
            _ if !self.set_up => None,
            Loaded::Absent => Some(Ask::Moved),
            Loaded::Garbled(why) | Loaded::Refused(why) => Some(Ask::Unreadable(why.clone())),
            Loaded::Unread | Loaded::Kept(_) => None,
        })
    }

    fn answered(&self, on: &[Area]) {
        self.with(|state| {
            let mut next = match &state.loaded {
                Loaded::Kept(kept) => kept.clone(),
                _ => BTreeSet::new(),
            };
            next.extend(state.chosen.iter().cloned());
            next.extend(on.iter().map(|area| key(*area).to_owned()));
            if self.save(state, next).is_err() {
                self.unsaved.store(true, Ordering::SeqCst);
            }
        })
    }

    fn unsaved(&self) -> bool {
        self.unsaved.load(Ordering::SeqCst)
    }
}

#[cfg(any(target_os = "macos", test))]
pub fn real_item_allowed(root: &DataRoot, home: Option<&Path>, exe: Option<&Path>) -> bool {
    let (Some(home), Some(exe)) = (home, exe) else {
        return false;
    };
    let mut above = exe.ancestors().skip(1);
    let bundled = ["MacOS", "Contents", "Notchling.app"].iter().all(|name| {
        above
            .next()
            .and_then(Path::file_name)
            .is_some_and(|n| n == *name)
    });
    bundled
        && root.fixture.is_none()
        && root.data_dir == home.join("Library/Application Support/Notchling")
}

#[cfg(not(target_os = "macos"))]
fn is_the_real_folder(root: &DataRoot) -> bool {
    root.fixture.is_none()
        && notchling_platform::paths::data_dir().as_deref() == Some(root.data_dir.as_path())
}

#[cfg(all(target_os = "macos", not(test)))]
pub fn for_run(root: &DataRoot) -> Arc<dyn SwitchStore> {
    static ONE: std::sync::OnceLock<Arc<ItemStore>> = std::sync::OnceLock::new();
    let home = crate::remembered_access::account_home();
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    if !real_item_allowed(root, home.as_deref(), exe.as_deref()) {
        return Arc::new(NoStore);
    }
    ONE.get_or_init(|| {
        let file = root.data_dir.join("settings.json");
        let item = crate::remembered_access::SecurityItem::new(SERVICE, ACCOUNT);
        Arc::new(ItemStore::new(Box::new(item), file))
    })
    .clone()
}

#[cfg(all(target_os = "macos", test))]
pub fn for_run(_: &DataRoot) -> Arc<dyn SwitchStore> {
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

#[cfg(test)]
#[path = "remembered_fail_tests.rs"]
mod fail_tests;
