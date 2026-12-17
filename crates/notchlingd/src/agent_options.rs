use crate::acting::ACTING_OFF;
use crate::acting_ops::{bad, now_ms, switch_off, text_arg, ActingOps};
use crate::agent_launch::{listed, Listed, AGENT_MODES};
use crate::agent_runner::Check;
use notchling_agent::endpoints::FILE;
use notchling_agent::lease::Lease;
use notchling_agent::model_options::Effort;
use notchling_agent::secrets::Masker;
use notchling_agent::transcript::{Line, Writer};
use notchling_engine::delegate::record::pid_alive;
use notchling_engine::tools::notchling_agent::list::{self as agent_list, ROW_PREFIX};
use notchling_engine::tools::notchling_agent::remove;
use notchling_engine::transcript::agent as agent_transcript;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

pub const OPTIONS: [&str; 3] = ["model", "mode", "effort"];
const USAGE: &str =
    "agent.set_option takes {\"id\": \"notchling:<id>\", \"config\": \"model\"|\"mode\"|\"effort\", \"value\": text}";
const RUNNING_ELSEWHERE: &str = "That session is running somewhere else, so change it there.";
const LEASE_WAIT: Duration = Duration::from_secs(3);
const CLAIM_WAIT: Duration = Duration::from_secs(1);

fn shaped(config: &str, value: &str) -> Result<(), ApiError> {
    if !OPTIONS.contains(&config) {
        return Err(bad(USAGE).with_reason("bad_value"));
    }
    if value.is_empty() || value.len() > 120 || value.chars().any(|c| c.is_control()) {
        return Err(bad(USAGE).with_reason("bad_value"));
    }
    if config == "mode" && !AGENT_MODES.contains(&value) && value != "auto" {
        return Err(bad("Modes are plan, ask, edits and auto.")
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
        let on = || match self.acting.is_on() {
            true => Ok(()),
            false => Err(switch_off("acting", ACTING_OFF)),
        };
        on()?;
        let applied = match self.agents.get() {
            Some(hosts) => hosts.set_or_save(id, config, value, &|on: Check, hosted: bool| {
                self.save_option(id, config, value, on, hosted)
            })?,
            None => {
                self.save_option(id, config, value, &on, false)?;
                false
            }
        };
        Ok(json!({"id": id, "config": config, "value": value,
            "applied": applied, "saved": !applied}))
    }

    fn save_option(
        &self,
        id: &str,
        config: &str,
        value: &str,
        on: Check,
        hosted: bool,
    ) -> Result<(), ApiError> {
        let Some((home, _)) = &self.agent_home else {
            return Err(no_session());
        };
        let bare = id.strip_prefix(ROW_PREFIX).unwrap_or(id);
        let path = agent_list::find(home, bare).ok_or_else(no_session)?;
        let meta = agent_transcript::meta(&path.to_string_lossy()).ok_or_else(no_session)?;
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
        let _lease = lease_for(home, bare, &path, hosted, on)?;
        on()?;
        let failed = |e: std::io::Error| ApiError::new(ErrorCode::Failed, e.to_string());
        let mut writer = Writer::append_to(&path, Masker::none()).map_err(failed)?;
        let line = Line::Config {
            model,
            mode,
            network: None,
            effort,
        };
        writer
            .append(u64::try_from(now_ms()).unwrap_or_default(), line)
            .map_err(failed)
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

fn no_session() -> ApiError {
    bad("No such session.").with_reason("no_session")
}

fn lease_for(
    home: &Path,
    id: &str,
    path: &Path,
    hosted: bool,
    on: Check,
) -> Result<Lease, ApiError> {
    let here = || path.is_file().then_some(()).ok_or(());
    let started = Instant::now();
    loop {
        let held = remove::is_running_by_lock(home, id, &pid_alive).unwrap_or(false);
        if !held {
            match Lease::acquire_for(home, id, here) {
                Some(Ok((lease, ()))) => return Ok(lease),
                Some(Err(())) => return Err(no_session()),
                None => {}
            }
        }
        if !path.is_file() {
            return Err(no_session());
        }
        let wait = match (hosted, held) {
            (true, _) => LEASE_WAIT,
            (false, false) => CLAIM_WAIT,
            (false, true) => Duration::ZERO,
        };
        if started.elapsed() >= wait {
            on()?;
            return Err(bad(RUNNING_ELSEWHERE).with_reason("usage"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn model_offered(models: &[String], model: &str) -> Result<(), ApiError> {
    if models.iter().any(|m| m == model) {
        return Ok(());
    }
    let text = match models.is_empty() {
        true => "This session doesn't offer a choice of model.".to_string(),
        false => format!(
            "This session doesn't offer the model {model}: {}.",
            models.join(", ")
        ),
    };
    Err(bad(text)
        .with_reason("bad_value")
        .with_field("field", json!("model")))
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
