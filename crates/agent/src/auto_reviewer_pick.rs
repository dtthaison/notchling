use crate::auto_reviewer::Choice;
use notchling_engine::delegate::agent_roles::{self, AgentPick};
use notchling_engine::settings::Settings;
use std::path::Path;

pub const KEY: &str = "agentAutoReviewer";
pub const READ: &str = "read";
pub const ROLE: &str = "read";
pub const CATALOG_FILE: &str = "catalog.json";

pub const NOTHING: &str = "no reviewer model resolves: pick one in Settings > Notchling Agent, give the read role a Notchling Agent pick with notchling delegate-models --pick read, or pass --reviewer-model";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Read,
    Model(String),
}

impl Pick {
    pub fn of(value: Option<&str>) -> Pick {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) if !v.eq_ignore_ascii_case(READ) => Pick::Model(v.to_string()),
            _ => Pick::Read,
        }
    }

    pub fn saved(data: &Path) -> Pick {
        match Settings::open(&data.join("settings.json")) {
            Ok(settings) => Pick::of(settings.get_str(KEY).as_deref()),
            Err(_) => Pick::Read,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub endpoint: Option<String>,
    pub model: String,
}

pub fn role_pick(socket: &Path) -> Option<AgentPick> {
    let file = socket.parent()?.join(CATALOG_FILE);
    agent_roles::for_role(Some(&file), ROLE)
}

pub fn resolve(flags: &Choice, pick: &Pick, role: Option<AgentPick>) -> Result<Resolved, String> {
    if let Some(model) = &flags.model {
        return Ok(Resolved {
            endpoint: flags.endpoint.clone(),
            model: model.clone(),
        });
    }
    let endpoint = flags
        .endpoint
        .clone()
        .or_else(|| role.as_ref().map(|r| r.endpoint.clone()));
    match (pick, role) {
        (Pick::Model(model), _) => Ok(Resolved {
            endpoint,
            model: model.clone(),
        }),
        (Pick::Read, Some(role)) => Ok(Resolved {
            endpoint,
            model: role.model,
        }),
        (Pick::Read, None) => Err(NOTHING.to_string()),
    }
}

#[cfg(test)]
#[path = "auto_reviewer_pick_tests.rs"]
mod tests;
