use crate::bots_merge::{Checks, MergeCards, Refusal};
use crate::bots_ops::{bad, refuse, text_of, BotsOps};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

const USAGE: &str = "bots.pr.ready takes {\"number\": number, \"project\": text?}";
const FAILING_SHOWN: usize = 5;

pub struct MergeOps {
    cards: Arc<MergeCards>,
    bots: Arc<BotsOps>,
}

impl MergeOps {
    pub fn new(cards: Arc<MergeCards>, bots: Arc<BotsOps>) -> Arc<MergeOps> {
        Arc::new(MergeOps { cards, bots })
    }

    fn ready(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let number = args
            .get("number")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .ok_or_else(|| bad(USAGE))?;
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.bots.visible(caller, project)?;
        }
        let ready = self.cards.ready(project, number).map_err(refusal)?;
        self.bots.visible(caller, &ready.project)?;
        Ok(json!({
            "id": ready.id,
            "number": ready.number,
            "project": ready.project,
            "checks": match ready.checks {
                Checks::Passing => "passing",
                _ => "running",
            },
            "approved": false,
        }))
    }
}

fn refusal(why: Refusal) -> ApiError {
    match why {
        Refusal::NoProject => bad("There is no such project, or no repository is set up for it.")
            .with_reason("no_project"),
        Refusal::WhichProject => {
            bad("Say which project: more than one is set up.").with_reason("which_project")
        }
        Refusal::NoPull => bad("That pull request is not open.").with_reason("no_pull"),
        Refusal::NotApp => refuse(
            "Only a pull request the project's GitHub App opened gets this card.",
            "not_app",
        ),
        Refusal::Draft => refuse("That pull request is a draft.", "draft"),
        Refusal::Failing(names) => refuse(
            "Its checks are failing, so there is no card until they pass.",
            "failing",
        )
        .with_field(
            "failing",
            json!(names.into_iter().take(FAILING_SHOWN).collect::<Vec<_>>()),
        ),
        Refusal::Github => refuse("GitHub did not answer.", "github"),
    }
}

impl OpGroup for MergeOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::BOTS_PR_READY).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_PR_READY => self.ready(caller, args),
            _ => Err(ApiError::bad_request("Unknown op.")),
        }
    }
}

#[cfg(test)]
#[path = "merge_ops_tests.rs"]
mod tests;
