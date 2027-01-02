use crate::bots_ops::bad;
use notchling_local_api::ApiError;
use notchling_locale::bots as words;
use notchling_work::bots::templates::{self, Template};
use serde_json::{json, Value};

pub const REASON: &str = "bot_off";

pub(crate) struct Chosen {
    pub(crate) bots: Vec<String>,
    pub(crate) left_out: Vec<&'static str>,
}

impl Chosen {
    pub(crate) fn has(&self, bot: &str) -> bool {
        self.bots.iter().any(|b| b == bot)
    }

    pub(crate) fn told(&self, mut reply: Value) -> Value {
        if !self.left_out.is_empty() {
            reply["cannotRun"] = json!(self.left_out);
        }
        reply
    }
}

pub(crate) fn must_run(bot: &str) -> Result<(), ApiError> {
    if templates::bot_runs(bot) {
        return Ok(());
    }
    Err(bad(&words::board_cannot_run(bot)).with_reason(REASON))
}

pub(crate) fn chosen(template: &Template, only: &[String]) -> Result<Chosen, ApiError> {
    for bot in only {
        must_run(bot)?;
    }
    if !only.is_empty() {
        return Ok(Chosen {
            bots: only.to_vec(),
            left_out: Vec::new(),
        });
    }
    let bots = template.bot_names();
    let left_out: Vec<&'static str> = bots
        .iter()
        .copied()
        .filter(|b| !templates::bot_runs(b))
        .collect();
    if let (true, Some(first)) = (left_out.len() == bots.len(), left_out.first()) {
        must_run(first)?;
    }
    Ok(Chosen {
        bots: bots
            .into_iter()
            .filter(|b| !left_out.contains(b))
            .map(str::to_string)
            .collect(),
        left_out,
    })
}

pub(crate) fn mark(row: &mut Value, bot: &str) {
    let runs = templates::bot_runs(bot);
    row["canRun"] = json!(runs);
    if !runs {
        row["cannotRunReason"] = json!(words::board_cannot_run(bot));
    }
}

#[cfg(test)]
#[path = "locked_tests.rs"]
mod tests;
