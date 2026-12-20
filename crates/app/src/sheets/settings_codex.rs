use notchling_locale as t;
use serde_json::Value;

use super::settings::{toggle, Section};

pub fn section(read: &dyn Fn(&str) -> Option<Value>) -> Section {
    Section {
        title: t::settings::section_codex(),
        rows: vec![
            toggle(read, "codexNetwork", t::settings::codex_network()),
            toggle(read, "codexUseChrome", t::settings::codex_use_chrome()),
        ],
        footer: None,
    }
}
