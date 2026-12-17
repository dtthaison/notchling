use crate::endpoints::{Registry, FILE};
use notchling_engine::settings::Settings;
use std::path::Path;

pub const ENDPOINT_KEY: &str = "agentDefaultEndpoint";
pub const MODE_KEY: &str = "agentDefaultMode";
pub const IDLE_KEY: &str = "agentIdleMinutes";
pub const MODES: [&str; 4] = ["plan", "ask", "edits", "auto"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub endpoint: Option<String>,
    pub mode: Option<String>,
}

impl Defaults {
    pub fn read(data: &Path) -> Defaults {
        match Settings::open(&data.join("settings.json")) {
            Ok(settings) => Defaults::from_settings(&settings),
            Err(_) => Defaults::default(),
        }
    }

    pub fn from_settings(settings: &Settings) -> Defaults {
        Defaults::of(
            settings.get_str(ENDPOINT_KEY).as_deref(),
            settings.get_str(MODE_KEY).as_deref(),
        )
    }

    pub fn of(endpoint: Option<&str>, mode: Option<&str>) -> Defaults {
        Defaults {
            endpoint: endpoint
                .map(|e| e.trim().to_lowercase())
                .filter(|e| !e.is_empty()),
            mode: mode
                .map(|m| m.trim().to_lowercase())
                .filter(|m| MODES.contains(&m.as_str())),
        }
    }
}

pub fn stale(name: &str) -> String {
    format!(
        "The default endpoint {name} is not saved. Choose another in Settings > Notchling Agent, or name one with --endpoint."
    )
}

pub fn saved(data: &Path, name: &str) -> bool {
    Registry::load(&data.join(FILE))
        .map(|r| r.get(name).is_some())
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
