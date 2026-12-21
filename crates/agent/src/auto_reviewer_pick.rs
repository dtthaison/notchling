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
    pub unreached: Option<String>,
}

pub fn role_pick(socket: &Path) -> Option<AgentPick> {
    let file = socket.parent()?.join(CATALOG_FILE);
    agent_roles::for_role(Some(&file), ROLE)
}

pub fn pool_read_model(socket: &Path) -> Option<String> {
    use notchling_engine::catalog::Tool;
    use notchling_engine::cost_profile::{Profile, Role};
    let file = socket.parent()?.join("settings.json");
    let profile = Profile::load(&file);
    [Tool::Antigravity, Tool::Codex, Tool::Claude]
        .into_iter()
        .filter(|tool| profile.is_on(*tool))
        .find_map(|tool| profile.cell(Role::Read, tool).and_then(|cell| cell.model))
}

pub fn resolve(
    flags: &Choice,
    pick: &Pick,
    role: Option<AgentPick>,
    pool: Option<&str>,
    session_model: &str,
) -> Result<Resolved, String> {
    if let Some(model) = &flags.model {
        return Ok(Resolved {
            endpoint: flags.endpoint.clone(),
            model: model.clone(),
            unreached: None,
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
            unreached: None,
        }),
        (Pick::Read, Some(role)) => Ok(Resolved {
            endpoint,
            model: role.model,
            unreached: None,
        }),
        (Pick::Read, None) => {
            let own = session_model.trim();
            if own.is_empty() {
                return Err(NOTHING.to_string());
            }
            Ok(Resolved {
                endpoint: flags.endpoint.clone(),
                model: own.to_string(),
                unreached: pool.map(str::to_string),
            })
        }
    }
}

#[cfg(test)]
#[path = "auto_reviewer_pick_tests.rs"]
mod tests;
