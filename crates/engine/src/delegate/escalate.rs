use super::deps::Deps;
use super::options::Tool;
use super::review_loop::same_model;
use crate::cost_profile::{Profile, Role};

const ABOVE_CODE: [Role; 3] = [Role::Fix, Role::Judge, Role::Hardest];

pub fn stronger(deps: &Deps, tool: Tool, author: Option<&str>) -> Option<(String, String)> {
    let profile = Profile::load(&deps.settings_file()?);
    let catalog = super::target::of(tool).catalog_tool();
    if !profile.is_on(catalog) {
        return None;
    }
    ABOVE_CODE.into_iter().find_map(|role| {
        let cell = profile.cell(role, catalog)?;
        let model = cell.model?;
        let same = author.is_some_and(|author| same_model(&model, author));
        (!same).then_some((model, cell.effort))
    })
}

#[cfg(test)]
#[path = "escalate_tests.rs"]
mod tests;
