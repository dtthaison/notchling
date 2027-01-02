use super::deps::Deps;
use super::options::Tool;
use super::role_models::{find_with, Found};
use super::switches;
use super::target::claims_account;
use crate::catalog::roles::Roles;

pub fn of_tools(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    may: fn(&str) -> bool,
) -> Vec<(String, String, String)> {
    let away = switches::TOOLS.into_iter();
    let away: Vec<Tool> = away
        .filter(|tool| deps.new_choice && !may(tool.raw()))
        .collect();
    find_with(role, roles, deps, &away, None).picks
}

pub fn of_tool(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    tool: Tool,
) -> Vec<(String, String, String)> {
    let away: Vec<Tool> = switches::TOOLS
        .into_iter()
        .filter(|other| *other != tool)
        .collect();
    let own = |found: Found| -> Vec<(String, String, String)> {
        found
            .picks
            .into_iter()
            .filter(|pick| Tool::from_name(&pick.0) == Some(tool))
            .collect()
    };
    let marked = own(find_with(role, roles, deps, &away, None));
    if !marked.is_empty() || !claims_account(tool.raw()) {
        return marked;
    }
    own(find_with(role, roles, deps, &away, Some(&[])))
}

#[cfg(test)]
#[path = "role_picks_tests.rs"]
mod tests;
