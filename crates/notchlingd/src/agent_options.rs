use crate::acting::ACTING_OFF;
use crate::acting_ops::{bad, now_ms, switch_off, text_arg, ActingOps};
use crate::agent_launch::{listed, Listed, AGENT_MODES};
use notchling_agent::endpoints::FILE;
use notchling_agent::lease::Lease;
use notchling_agent::model_options::Effort;
use notchling_agent::secrets::Masker;
use notchling_agent::transcript::{Line, Writer};
use notchling_engine::delegate::record::pid_alive;
use notchling_engine::tools::notchling_agent::lease;
use notchling_engine::tools::notchling_agent::list::{self as agent_list, ROW_PREFIX};
use notchling_engine::transcript::agent as agent_transcript;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};

pub const OPTIONS: [&str; 3] = ["model", "mode", "effort"];
const USAGE: &str =
    "agent.set_option takes {\"id\": \"notchling:<id>\", \"config\": \"model\"|\"mode\"|\"effort\", \"value\": text}";
const RUNNING_ELSEWHERE: &str = "That session is running somewhere else, so change it there.";

fn shaped(config: &str, value: &str) -> Result<(), ApiError> {
    if !OPTIONS.contains(&config) {
        return Err(bad(USAGE).with_reason("bad_value"));
    }
    if value.is_empty() || value.len() > 120 || value.chars().any(|c| c.is_control()) {
        return Err(bad(USAGE).with_reason("bad_value"));
    }
    if config == "mode" && !AGENT_MODES.contains(&value) {
        return Err(bad("Modes are plan, ask and edits.")
            .with_reason("bad_value")
            .with_field("field", json!("value")));
    }
    Ok(())
}

pub(crate) fn shaped_value(config: &str, value: &str) -> Result<(), ApiError> {
    shaped(config, value)?;
    if config == "effort" {
        Effort::parse(value).map_err(|why| bad(why).with_reason("bad_value"))?;
    }
    Ok(())
}

impl ActingOps {
    pub(crate) fn agent_set_option(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        let config = text_arg(args, "config")?;
        let value = text_arg(args, "value")?;
        if !id.starts_with(ROW_PREFIX) || id.contains('/') {
            return Err(bad(USAGE));
        }
        shaped(config, value)?;
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        let reply = |applied: bool| {
            json!({"id": id, "config": config, "value": value,
                "applied": applied, "saved": !applied})
        };
        let hosts = self.agents.get();
        let gate = hosts.map(|h| h.exclusive());
        if let Some(hosts) = hosts.filter(|h| h.is_open(id)) {
            drop(gate);
            hosts.set_option(id, config, value)?;
            return Ok(reply(true));
        }
        let saved = self.save_option(id, config, value);
        drop(gate);
        saved?;
        Ok(reply(false))
    }

    fn save_option(&self, id: &str, config: &str, value: &str) -> Result<(), ApiError> {
        let no_session = || bad("No such session.").with_reason("no_session");
        let Some((home, _)) = &self.agent_home else {
            return Err(no_session());
        };
        let bare = id.strip_prefix(ROW_PREFIX).unwrap_or(id);
        let path = agent_list::find(home, bare).ok_or_else(no_session)?;
        let meta = agent_transcript::meta(&path.to_string_lossy()).ok_or_else(no_session)?;
        let elsewhere = || bad(RUNNING_ELSEWHERE).with_reason("usage");
        if lease::held(home, bare, 0, now_ms(), &pid_alive) {
            return Err(elsewhere());
        }
        let _lease = Lease::acquire(home, bare).ok_or_else(elsewhere)?;
        let (mut model, mut mode, mut effort) = (None, None, None);
        match config {
            "model" => {
                self.check_model(&meta.endpoint, value)?;
                model = Some(value.to_string());
            }
            "mode" => mode = Some(value.to_string()),
            _ => {
                Effort::parse(value).map_err(|why| bad(why).with_reason("bad_value"))?;
                effort = Some(value.to_string());
            }
        }
        let mut writer = Writer::append_to(&path, Masker::none())
            .map_err(|e| ApiError::new(ErrorCode::Failed, e.to_string()))?;
        writer
            .append(
                u64::try_from(now_ms()).unwrap_or_default(),
                Line::Config {
                    model,
                    mode,
                    network: None,
                    effort,
                },
            )
            .map_err(|e| ApiError::new(ErrorCode::Failed, e.to_string()))
    }

    fn check_model(&self, endpoint: &str, model: &str) -> Result<(), ApiError> {
        let Some(data) = &self.agent_data else {
            return Err(
                bad("The endpoints aren't available, so the model can't be checked.")
                    .with_reason("bad_value")
                    .with_field("field", json!("model")),
            );
        };
        let Some(row) = listed(&data.join(FILE), endpoint) else {
            return Err(bad(format!("There is no endpoint named {endpoint}."))
                .with_reason("bad_value")
                .with_field("field", json!("endpoint")));
        };
        model_listed(&row, model)
    }
}

pub(crate) fn model_listed(row: &Listed, model: &str) -> Result<(), ApiError> {
    let field = || json!("model");
    if row.models.is_empty() {
        return Err(bad(format!(
            "{} has no listed models yet. Test the endpoint first.",
            row.name
        ))
        .with_reason("bad_value")
        .with_field("field", field()));
    }
    if !row.models.iter().any(|m| m == model) {
        return Err(bad(format!(
            "{} doesn't list the model {model}: {}.",
            row.name,
            row.models.join(", ")
        ))
        .with_reason("bad_value")
        .with_field("field", field()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "agent_options_tests.rs"]
mod tests;
