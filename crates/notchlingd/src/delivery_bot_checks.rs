use super::{Config, Repo};
use notchling_engine::bots::templates::VERIFY_HEADS_RECIPE;
use notchling_engine::bots::Trigger;
use serde_json::{json, Value};
use std::sync::Arc;

pub const VERIFIER: &str = "verifier";
pub const NO_TRIGGER: &str = "no_trigger";
pub const CANNOT_POST: &str = "cannot_post";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BotState {
    Missing,
    Off,
    Waiting(String),
    Running,
}

pub type BotTriggers = Arc<dyn Fn(&str, &str) -> BotState + Send + Sync>;

pub fn posts_checks(bot: &str, triggers: &[Trigger]) -> bool {
    triggers
        .iter()
        .any(|t| t.on && (bot != VERIFIER || t.recipe == VERIFY_HEADS_RECIPE))
}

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
    match triggers(&repo.full(), VERIFIER) {
        BotState::Missing | BotState::Running => None,
        BotState::Off => Some(json!([{
            "check": check,
            "bot": VERIFIER,
            "why": NO_TRIGGER,
            "line": format!(
                "The required check {check} is posted by the bot {VERIFIER}, which has no trigger, so pull requests wait for it. Turn rule 3 on again or add a verify_heads trigger with notchling bot trigger add."
            ),
        }])),
        BotState::Waiting(reason) => Some(json!([{
            "check": check,
            "bot": VERIFIER,
            "why": CANNOT_POST,
            "reason": reason,
            "line": format!(
                "The bot {VERIFIER} could not post the required check {check} ({reason}), so it is waiting before trying again. Check that the project's GitHub App is installed and may write checks."
            ),
        }])),
    }
}

#[cfg(test)]
#[path = "delivery_bot_checks_tests.rs"]
mod tests;
