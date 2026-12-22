use std::collections::BTreeSet;
#[cfg(any(target_os = "macos", test))]
use std::path::Path;
use std::path::PathBuf;

use notchling_engine::settings::Settings;
use notchling_engine::vault::store::KeychainError;
use notchling_locale as t;

use crate::chat::data::DataRoot;
use crate::switches::restart::Area;
use crate::welcome::own::{Flags, FIRST_RUN_KEY};

pub const SERVICE: &str = "Notchling Switch Choices";
pub const ACCOUNT: &str = "switches";
pub const ASKED_KEY: &str = "switchChoicesAsked";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Moved,
    Unreadable(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Memory {
    #[default]
    Kept,
    NotKept,
    OffMayReturn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Absent,
    Foreign,
    Data(Vec<u8>),
}

pub trait ChoiceItem: Send {
    fn read(&self) -> Result<Found, KeychainError>;
    fn write(&self, data: &[u8]) -> Result<(), KeychainError>;
    fn delete(&self) -> Result<(), KeychainError>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub on: BTreeSet<Area>,
    pub ask: Option<Ask>,
}

pub trait SwitchStore: Send {
    fn load(&mut self) -> Loaded;
    fn set(&mut self, area: Area, on: bool);
    fn answered(&mut self, on: &[Area]);
    fn memory(&self) -> Memory;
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

pub struct NoStore;

impl SwitchStore for NoStore {
    fn load(&mut self) -> Loaded {
        Loaded::default()
    }

    fn set(&mut self, _: Area, _: bool) {}

    fn answered(&mut self, _: &[Area]) {}

    fn memory(&self) -> Memory {
        Memory::NotKept
    }
}

enum Held {
    Nothing,
    List(BTreeSet<Area>),
    Unknown,
}

pub struct ItemStore {
    item: Box<dyn ChoiceItem>,
    flags: Flags,
    remembers: bool,
    held: Held,
    wanted: BTreeSet<Area>,
    memory: Memory,
}

impl ItemStore {
    pub fn new(item: Box<dyn ChoiceItem>, file: PathBuf, remembers: bool) -> ItemStore {
        ItemStore {
            item,
            flags: Flags { file },
            remembers,
            held: Held::Unknown,
            wanted: BTreeSet::new(),
            memory: if remembers {
                Memory::Kept
            } else {
                Memory::NotKept
            },
        }
    }

    fn read(&mut self) -> Option<Ask> {
        let why = match self.item.read() {
            Ok(Found::Absent) => {
                self.held = Held::Nothing;
                return Some(Ask::Moved);
            }
            Ok(Found::Foreign) => t::settings::switches_keychain_foreign().to_owned(),
            Ok(Found::Data(data)) => match serde_json::from_slice::<Vec<String>>(&data) {
                Ok(names) => {
                    self.wanted = names.iter().filter_map(|n| Area::named(n)).collect();
                    self.held = Held::List(self.wanted.clone());
                    return None;
                }
                Err(e) => t::settings::switches_keychain_failed(&e.to_string()),
            },
            Err(KeychainError::Denied) => t::settings::switches_keychain_denied().to_owned(),
            Err(e) => t::settings::switches_keychain_failed(&e.to_string()),
        };
        Some(Ask::Unreadable(why))
    }

    fn delete(&mut self) -> bool {
        if self.item.delete().is_err() {
            return false;
        }
        self.held = Held::Nothing;
        true
    }

    fn save(&mut self) -> bool {
        let names: Vec<&str> = self.wanted.iter().map(|area| key(*area)).collect();
        let written = serde_json::to_vec(&names).is_ok_and(|data| self.item.write(&data).is_ok());
        if written {
            self.held = Held::List(self.wanted.clone());
            self.drop_file_keys();
        }
        written
    }

    fn replace(&mut self, on: bool) {
        let brings_back = match &self.held {
            Held::Nothing => false,
            Held::List(held) => !held.is_subset(&self.wanted),
            Held::Unknown => !on || self.memory == Memory::OffMayReturn,
        };
        let known = matches!(self.held, Held::List(_));
        self.memory = if !self.delete() {
            if brings_back {
                Memory::OffMayReturn
            } else {
                Memory::NotKept
            }
        } else if !self.remembers {
            Memory::NotKept
        } else if (self.wanted.is_empty() && !known) || self.save() || self.wanted.is_empty() {
            Memory::Kept
        } else {
            Memory::NotKept
        };
    }

    fn drop_file_keys(&self) {
        let Ok(mut settings) = Settings::open(&self.flags.file) else {
            return;
        };
        for area in Area::ALL {
            let name = format!("{}On", key(area));
            if settings.raw(&name).is_some() {
                let _ = settings.remove(&name);
            }
        }
    }
}

impl SwitchStore for ItemStore {
    fn load(&mut self) -> Loaded {
        if !self.remembers {
            return Loaded::default();
        }
        let asked = self.flags.get(ASKED_KEY);
        let mut ask = self.read();
        if ask.is_none() && asked {
            let _ = self.flags.set_choice(ASKED_KEY, false);
        } else if !self.flags.get(FIRST_RUN_KEY) {
            if ask.take() == Some(Ask::Moved) {
                self.save();
            }
        } else if asked {
            ask = None;
            self.memory = Memory::NotKept;
        }
        Loaded {
            on: self.wanted.clone(),
            ask,
        }
    }

    fn set(&mut self, area: Area, on: bool) {
        if on && self.remembers {
            self.wanted.insert(area);
        } else {
            self.wanted.remove(&area);
        }
        let settled = match &self.held {
            Held::Nothing => self.wanted.is_empty(),
            Held::List(held) => *held == self.wanted,
            Held::Unknown => on && !self.remembers,
        };
        if !settled {
            self.replace(on);
        }
    }

    fn answered(&mut self, on: &[Area]) {
        if !self.remembers {
            return;
        }
        let _ = self.flags.set_choice(ASKED_KEY, true);
        self.wanted.extend(on);
        self.memory = if !self.delete() {
            Memory::OffMayReturn
        } else if self.save() {
            Memory::Kept
        } else {
            Memory::NotKept
        };
    }

    fn memory(&self) -> Memory {
        self.memory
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

#[cfg(all(target_os = "macos", not(test)))]
pub fn for_run(root: &DataRoot) -> Box<dyn SwitchStore> {
    use crate::remembered_access::{account_home, signed_by_a_team, SecurityItem};
    let home = account_home();
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    match home {
        Some(home) if real_item_allowed(root, Some(&home), exe.as_deref()) => {
            Box::new(ItemStore::new(
                Box::new(SecurityItem::new(&home, SERVICE, ACCOUNT)),
                root.data_dir.join("settings.json"),
                signed_by_a_team(),
            ))
        }
        _ => Box::new(NoStore),
    }
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn for_run(_: &DataRoot) -> Box<dyn SwitchStore> {
    Box::new(NoStore)
}

#[cfg(test)]
#[path = "remembered_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "remembered_fail_tests.rs"]
mod fail_tests;
