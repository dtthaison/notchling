use super::deps::Deps;
use super::options::Tool;
use super::review_loop::same_model;
use crate::catalog::Tool as CatalogTool;
use crate::cost_profile::{Profile, Role};

const ABOVE_CODE: [Role; 3] = [Role::Fix, Role::Judge, Role::Hardest];

fn catalog_tool(tool: Tool) -> CatalogTool {
    match tool {
        Tool::Codex => CatalogTool::Codex,
        Tool::Agy => CatalogTool::Antigravity,
        Tool::Claude => CatalogTool::Claude,
    }
}

pub fn stronger(deps: &Deps, tool: Tool, author: Option<&str>) -> Option<(String, String)> {
    let profile = Profile::load(&deps.settings_file()?);
    let catalog = catalog_tool(tool);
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
