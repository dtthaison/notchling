use crate::auto_reviewer::Choice;
use notchling_engine::delegate::agent_roles::{self, AgentPick};
use notchling_engine::settings::Settings;
use std::path::Path;

pub const KEY: &str = "agentAutoReviewer";
pub const READ: &str = "read";
pub const ROLE: &str = "read";
pub const CATALOG_FILE: &str = "catalog.json";

pub fn nothing() -> String {
    notchling_locale::delegate::agent_reviewer_nothing(
        notchling_locale::settings::section_notchling_agent(),
        "notchling delegate-models --pick read",
        "--reviewer-model",
    )
}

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
    pub from_role: Option<String>,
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
    let order = profile.delegation_order();
    let rest: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|tool| !order.contains(tool))
        .collect();
    order
        .into_iter()
        .chain(rest)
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
            from_role: None,
        });
    }
    match (pick, role) {
        (Pick::Model(model), _) => Ok(Resolved {
            endpoint: flags.endpoint.clone(),
            model: model.clone(),
            unreached: None,
            from_role: None,
        }),
        (Pick::Read, Some(role)) => Ok(Resolved {
            from_role: flags.endpoint.is_none().then(|| role.model.clone()),
            endpoint: flags.endpoint.clone().or(Some(role.endpoint)),
            model: role.model,
            unreached: None,
        }),
        (Pick::Read, None) => fall_back(flags.endpoint.clone(), session_model, pool),
    }
}

pub fn fall_back(
    endpoint: Option<String>,
    session_model: &str,
    unreached: Option<&str>,
) -> Result<Resolved, String> {
    let own = session_model.trim();
    if own.is_empty() {
        return Err(nothing());
    }
    Ok(Resolved {
        endpoint,
        model: own.to_string(),
        unreached: unreached.map(str::to_string),
        from_role: None,
    })
}

#[cfg(test)]
#[path = "auto_reviewer_pick_tests.rs"]
mod tests;
