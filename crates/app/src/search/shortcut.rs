use std::path::Path;

use notchling_engine::settings::Settings;
use notchling_locale as t;
use serde_json::Value;

pub use notchling_engine::settings::shortcut::{Mods, Setting, Shortcut, Slot};
#[cfg(test)]
pub use notchling_engine::settings::shortcut::{CODES, INBOX_DEFAULT, OFF, SEARCH_DEFAULT};

pub const IN_WINDOW_KEY: &str = "cmd-shift-p";
pub const IN_WINDOW_LABEL: &str = "⌘⇧P";

pub fn changed_to(slot: Slot, key: &str, value: &Value, active: Setting) -> Option<Setting> {
    (key == slot.key()).then_some(())?;
    Some(slot.setting(Some(value))).filter(|wanted| *wanted != active)
}

pub fn refusal(error: &str, before: Setting) -> String {
    match before {
        Setting::On(old) => format!("{error} {} stays.", old.label()),
        Setting::Off => error.to_owned(),
    }
}

pub fn bell_tip(inbox: Setting) -> String {
    match inbox {
        Setting::On(key) => t::chat::inbox_tip_shortcut(&key.label()),
        Setting::Off => t::chat::inbox_tip().to_owned(),
    }
}

pub fn stored(data_dir: &Path, slot: Slot) -> Option<Setting> {
    let settings = Settings::open(&data_dir.join("settings.json")).ok()?;
    Some(slot.read(&settings))
}

pub fn read(data_dir: &Path, slot: Slot) -> Setting {
    stored(data_dir, slot).unwrap_or(slot.default_setting())
}

#[cfg(test)]
#[path = "shortcut_tests.rs"]
mod tests;
