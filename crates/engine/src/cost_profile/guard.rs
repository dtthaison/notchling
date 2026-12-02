use super::manifest::Manifest;
use super::model::KEY_TOOLS;
use crate::catalog::Tool;
use crate::guard::rules::BUILDER_CAP;
use crate::guard::{policy, DIR};
use crate::settings::Settings;
use std::path::{Path, PathBuf};

pub const KEY: &str = "costGuard";
pub const LOG: &str = policy::LEVEL_LOG;
pub const OFF: &str = "off";
pub const BLOCK: &str = policy::LEVEL_BLOCK;

pub fn valid_level(level: &str) -> bool {
    matches!(level, LOG | OFF | BLOCK)
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

pub fn level(data_dir: &Path) -> String {
    Settings::open(&data_dir.join("settings.json"))
        .ok()
        .and_then(|s| s.get_str(KEY))
        .filter(|l| valid_level(l))
        .unwrap_or_else(|| LOG.to_string())
}

pub fn set_up(data_dir: &Path) -> bool {
    Manifest::load(data_dir)
        .map(|m| {
            m.entries
                .iter()
                .any(|e| e.tool == Tool::Claude && !e.removed)
        })
        .unwrap_or(false)
}

pub fn enabled(data_dir: &Path) -> bool {
    active_level(data_dir).is_some()
}

fn active_level(data_dir: &Path) -> Option<String> {
    let level = level(data_dir);
    let claude_on = Settings::open(&data_dir.join("settings.json"))
        .ok()
        .and_then(|s| s.get_bool(KEY_TOOLS[0]))
        .unwrap_or(true);
    (claude_on && level != OFF && set_up(data_dir)).then_some(level)
}

pub fn sync(data_dir: &Path, cap: u64) -> bool {
    let level = active_level(data_dir);
    policy::sync(&dir(data_dir), level.as_deref(), cap);
    level.is_some()
}

pub fn ensure_policy(data_dir: &Path) -> bool {
    let Some(level) = active_level(data_dir) else {
        return false;
    };
    let dir = dir(data_dir);
    let current = policy::read(&dir);
    if current.is_none_or(|limits| limits.block != (level == BLOCK)) {
        let cap = current.map_or(BUILDER_CAP, |limits| limits.cap);
        let _ = policy::write(&dir, cap, &level);
    }
    true
}
