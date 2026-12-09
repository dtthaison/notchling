use notchling_engine::bots::personal::journal;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};

use super::PersonalOps;
use crate::bots_ops::{bad, text_of};

const JOURNAL_USAGE: &str = "bots.journal takes {\"bot\": text, \"organization\": text?, \"day\": \"YYYY-MM-DD\"?, \"run\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_JOURNAL => Some(OpSpec::AGENT_READ),
        _ => None,
    }
}

impl PersonalOps {
    pub(super) fn call_more(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_JOURNAL => self.journal(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn journal(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let day = match text_of(args, "day") {
            Some(d) if journal::valid_day(d) => d.to_string(),
            Some(_) => return Err(bad(JOURNAL_USAGE).with_reason("bad_day")),
            None => journal::day_of((self.now)()),
        };
        let run = text_of(args, "run");
        let steps: Vec<Value> = journal::read_day(&home, &day)
            .into_iter()
            .filter(|s| run.is_none_or(|r| s.run == r))
            .map(|s| {
                json!({"at": s.at, "run": s.run, "trigger": s.trigger, "step": s.step, "label": s.label})
            })
            .collect();
        Ok(json!({
            "bot": home.bot(),
            "day": day,
            "days": journal::days(&home),
            "steps": steps,
        }))
    }
}
