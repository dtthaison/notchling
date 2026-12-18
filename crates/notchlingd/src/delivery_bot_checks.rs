use super::{Config, Repo};
use serde_json::{json, Value};
use std::sync::Arc;

pub const VERIFIER: &str = "verifier";
pub const NO_TRIGGER: &str = "no_trigger";

pub type BotTriggers = Arc<dyn Fn(&str, &str) -> Option<bool> + Send + Sync>;

pub fn untriggered(
    triggers: Option<&BotTriggers>,
    repo: &Repo,
    config: &Config,
) -> Option<Value> {
    let check = config.bug_repro.check.trim();
    if check.is_empty() {
        return None;
    }
    let triggers = triggers?;
    if triggers(&repo.full(), VERIFIER) != Some(false) {
        return None;
    }
    Some(json!([{
        "check": check,
        "bot": VERIFIER,
        "why": NO_TRIGGER,
        "line": format!(
            "The required check {check} is posted by the bot {VERIFIER}, which has no trigger, so bug pull requests wait for it. Turn rule 3 on again or add a trigger with notchling bot trigger add."
        ),
    }]))
}

#[cfg(test)]
#[path = "delivery_bot_checks_tests.rs"]
mod tests;
