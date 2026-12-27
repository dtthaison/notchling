use notchling_locale as t;
use serde_json::Value;

use super::shortcut::{changed_to, refusal, Setting, Shortcut, Slot};

pub trait HotKey {
    fn label(&self) -> String;

    fn register(&self, on_press: Box<dyn Fn()>) -> Result<Box<dyn Registration>, String>;
}

pub trait Registration {}

pub const NO_HOT_KEY: &str =
    "no global hot key on this system yet: only macOS registers one, through Carbon";

pub struct NoHotKey(pub Shortcut);

impl HotKey for NoHotKey {
    fn label(&self) -> String {
        self.0.label()
    }

    fn register(&self, _on_press: Box<dyn Fn()>) -> Result<Box<dyn Registration>, String> {
        Err(NO_HOT_KEY.to_owned())
    }
}

pub fn for_system(shortcut: Shortcut) -> Result<Box<dyn HotKey>, String> {
    #[cfg(target_os = "macos")]
    {
        crate::mac::hotkey::CarbonHotKey::new(shortcut).map(|k| Box::new(k) as Box<dyn HotKey>)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(Box::new(NoHotKey(shortcut)))
    }
}

pub type Register<'a> = dyn FnMut(Slot, Shortcut) -> Result<Box<dyn Registration>, String> + 'a;

struct Held {
    active: Setting,
    saved: Setting,
    registration: Option<Box<dyn Registration>>,
    failure: Option<String>,
}

impl Default for Held {
    fn default() -> Held {
        Held {
            active: Setting::Off,
            saved: Setting::Off,
            registration: None,
            failure: None,
        }
    }
}

#[derive(Default)]
pub struct HotKeys {
    search: Held,
    inbox: Held,
}

fn taken(holder: Slot, key: Shortcut) -> String {
    match holder {
        Slot::Search => t::settings::shortcut_opens_search(&key.label()),
        Slot::Inbox => t::settings::shortcut_opens_inbox(&key.label()),
    }
}

impl HotKeys {
    fn held(&self, slot: Slot) -> &Held {
        match slot {
            Slot::Search => &self.search,
            Slot::Inbox => &self.inbox,
        }
    }

    fn held_mut(&mut self, slot: Slot) -> &mut Held {
        match slot {
            Slot::Search => &mut self.search,
            Slot::Inbox => &mut self.inbox,
        }
    }

    pub fn active(&self, slot: Slot) -> Setting {
        self.held(slot).active
    }

    pub fn failure(&self, slot: Slot) -> Option<String> {
        self.held(slot).failure.clone()
    }

    pub fn start(&mut self, slot: Slot, wanted: Setting, register: &mut Register) {
        if let Err(error) = self.set(slot, wanted, register) {
            let held = self.held_mut(slot);
            held.saved = wanted;
            held.failure = Some(error);
        }
    }

    pub fn set(
        &mut self,
        slot: Slot,
        setting: Setting,
        register: &mut Register,
    ) -> Result<(), String> {
        if self.held(slot).active != setting {
            let registration = match setting {
                Setting::Off => None,
                Setting::On(key) => {
                    if let Some(problem) = key.problem() {
                        return Err(problem.to_owned());
                    }
                    if setting.taken_by(self.held(slot.other()).saved) {
                        return Err(taken(slot.other(), key));
                    }
                    Some(register(slot, key)?)
                }
            };
            let held = self.held_mut(slot);
            held.registration = registration;
            held.active = setting;
        }
        let held = self.held_mut(slot);
        held.saved = setting;
        held.failure = None;
        Ok(())
    }

    pub fn changed(
        &mut self,
        slot: Slot,
        value: &Value,
        register: &mut Register,
    ) -> Option<Setting> {
        let before = self.active(slot);
        let Some(wanted) = changed_to(slot, slot.key(), value, before) else {
            let held = self.held_mut(slot);
            if held.saved != before {
                held.saved = before;
                held.failure = None;
            }
            return None;
        };
        let error = self.set(slot, wanted, register).err()?;
        let held = self.held_mut(slot);
        held.failure = Some(refusal(&error, before));
        (held.saved != wanted).then_some(held.saved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxPress {
    Show,
    Close,
}

pub fn inbox_press(open: bool, in_front: bool) -> InboxPress {
    if open && in_front {
        InboxPress::Close
    } else {
        InboxPress::Show
    }
}

#[cfg(test)]
#[path = "hotkey_tests.rs"]
mod tests;
