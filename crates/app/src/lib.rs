#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod accounts;
pub mod acting;
#[cfg(test)]
mod acting_kept_tests;
pub mod actions;
pub mod activity;
pub mod appearance;
pub mod attention;
pub mod autonomy;
pub mod bots;
pub mod chat;
pub mod checks;
pub mod cli;
pub mod cluster;
pub mod costs;
pub mod crash_log;
pub mod delivery;
pub mod dock;
pub mod held;
pub mod inbox;
pub mod keep_awake;
pub mod language;
pub mod leftover;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod machines;
pub mod memory_cap;
pub mod menu;
pub mod notch;
pub mod organizations;
pub mod pages;
pub mod phone;
pub mod remembered;
#[cfg(target_os = "macos")]
mod remembered_access;
#[cfg(target_os = "macos")]
pub mod remembered_probe;
#[cfg(any(target_os = "macos", test))]
mod remembered_trust;
pub mod search;
pub mod session_source;
pub mod sheets;
pub mod switches;
#[cfg(test)]
mod test_tmp;
#[cfg(test)]
mod testutil;
pub mod tools;
pub mod transcripts;
pub mod tray_glyph;
pub mod tray_render;
pub mod tray_sync;
mod unanswered;
pub mod vault;
pub mod views;
pub mod welcome;
pub mod window_frame;

pub const NOT_SUPPORTED: &str = "notchling-app: not supported yet on this system";

pub fn crate_name() -> &'static str {
    "app"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        assert_eq!(crate_name(), "app");
    }
}
