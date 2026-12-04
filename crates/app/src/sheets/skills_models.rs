use notchling_local_api::ops;
use serde_json::{json, Value};

use super::models_rows::ModelsShown;
use super::skills_rows::{reinstall_result, SkillLine, SkillTool, SkillsShown};
use crate::acting::Request;
use crate::actions::Actions;
use notchling_locale as t;

pub fn load(actions: &Actions, home: &str) -> (SkillsShown, ModelsShown) {
    let skills = actions.read(&Request {
        op: ops::INSTALL_PLAN,
        args: json!({}),
    });
    let models = actions.read(&Request {
        op: ops::CATALOG_ROLES,
        args: json!({}),
    });
    (
        SkillsShown::from_reply(skills),
        ModelsShown::from_reply(models, home),
    )
}

pub fn refresh_models(actions: &Actions) -> Result<Value, String> {
    actions.read(&Request {
        op: ops::MODELS_UPDATE,
        args: json!({}),
    })
}

pub fn reinstall(actions: &Actions, names: &[String]) -> Result<Value, String> {
    actions.read(&Request {
        op: ops::INSTALL_APPLY,
        args: json!({ "what": names }),
    })
}

pub fn preview(actions: &Actions, tool: SkillTool, line: &SkillLine) -> Result<String, String> {
    let reply = actions.read(&Request {
        op: ops::INSTALL_PLAN,
        args: json!({ "what": [&line.name], "skillDiff": line.id(tool) }),
    })?;
    reply["skillDiff"]["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| t::settings::skill_preview_unavailable().to_owned())
}

pub fn update(
    actions: &Actions,
    tool: SkillTool,
    line: &SkillLine,
) -> Result<&'static str, String> {
    let id = line.id(tool);
    let reply = actions.read(&Request {
        op: ops::INSTALL_APPLY,
        args: json!({
            "what": [&line.name],
            "parts": { (&id): line.before },
            "expectAfter": { (&id): line.after },
        }),
    })?;
    if reply["parts"].as_array().is_some_and(|parts| {
        parts
            .iter()
            .any(|part| part["id"].as_str() == Some(&id) && part["state"] == "stale")
    }) {
        return Err(t::settings::skill_changed_since_plan().into());
    }
    reinstall_result(Ok(reply)).map(|_| t::settings::skill_updated())
}
