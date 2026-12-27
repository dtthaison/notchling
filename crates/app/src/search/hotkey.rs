use notchling_engine::settings::Settings;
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
        if let Err(error) = self.take(slot, wanted, register) {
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
        self.take(slot, setting, register)?;
        self.retry(slot.other(), None, register);
        Ok(())
    }

    fn take(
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

    fn retry(&mut self, slot: Slot, earlier: Option<Setting>, register: &mut Register) {
        let held = self.held(slot);
        let wanted = held.saved;
        if wanted == held.active {
            return;
        }
        if let Err(error) = self.take(slot, wanted, register) {
            let held = self.held_mut(slot);
            held.failure = Some(error);
            if held.active != Setting::Off {
                held.saved = earlier.unwrap_or(wanted);
            }
        }
    }

    fn make_way(&mut self, slot: Slot, wanted: Setting, stored: Setting) -> Option<Setting> {
        let other = slot.other();
        if stored == self.held(other).saved || wanted.taken_by(stored) {
            return None;
        }
        let held = self.held_mut(other);
        let earlier = std::mem::replace(&mut held.saved, stored);
        if wanted.taken_by(held.active) {
            held.registration = None;
            held.active = Setting::Off;
        }
        Some(earlier)
    }

    pub fn changed(
        &mut self,
        slot: Slot,
        value: &Value,
        other: Option<Setting>,
        register: &mut Register,
    ) -> Option<Setting> {
        let earlier =
            other.and_then(|stored| self.make_way(slot, slot.setting(Some(value)), stored));
        let before = self.active(slot);
        let Some(wanted) = changed_to(slot, slot.key(), value, before) else {
            let held = self.held_mut(slot);
            if held.saved != before {
                held.saved = before;
                held.failure = None;
            }
            self.retry(slot.other(), earlier, register);
            return None;
        };
        let taken = self.take(slot, wanted, register);
        self.retry(slot.other(), earlier, register);
        let error = taken.err()?;
        let held = self.held_mut(slot);
        held.failure = Some(refusal(&error, before));
        (held.saved != wanted).then_some(held.saved)
    }
}

pub fn keep(store: &mut Settings, slot: Slot, refused: &Value, kept: Setting) -> Option<Value> {
    if store.get(slot.key()).as_ref() != Some(refused) || kept.taken_by(slot.other().read(store)) {
        return None;
    }
    let value = Value::from(kept.value());
    store.set(slot.key(), value.clone()).ok()?;
    Some(value)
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
