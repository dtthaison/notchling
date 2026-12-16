use crate::bots_acts::change_asks::{bare, freed, Widening};
use crate::bots_ops::{bad, refuse, store_error, text_of, BotsOps};
use crate::bots_publish_probe::PublishProbe;
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact};
use notchling_engine::bots::publish_ledger::Query;
use notchling_engine::bots::BotStore;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};
use std::sync::Arc;

const LIMIT_DEFAULT: u64 = 50;
const LIMIT_MAX: u64 = 200;
const PROBE_LIVE_LINE: &str = "consent-bots-publish-probe-live";
const PROBE_USAGE: &str =
    "bots.publish.probe takes {\"issue\": number, \"live\": bool, \"project\": text}";
const USAGE: &str ="bots.publishes takes {\"item\": text, \"project\": text, \"limit\": 1 to 200, \"before\": text}";

pub struct PublishOps {
    store: Arc<BotStore>,
    bots: Arc<BotsOps>,
    probe: PublishProbe,
}

impl PublishOps {
    pub fn new(store: Arc<BotStore>, bots: Arc<BotsOps>, probe: PublishProbe) -> Arc<PublishOps> {
        Arc::new(PublishOps { store, bots, probe })
    }

    fn publishes(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let limit = match args.get("limit") {
            None | Some(Value::Null) => LIMIT_DEFAULT,
            Some(value) => value
                .as_u64()
                .filter(|n| (1..=LIMIT_MAX).contains(n))
                .ok_or_else(|| bad(USAGE))?,
        };
        let before = match args.get("before") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let (at, key) = text.split_once(':').ok_or_else(|| bad(USAGE))?;
                Some((at.parse::<i64>().map_err(|_| bad(USAGE))?, key.to_string()))
            }
            Some(_) => return Err(bad(USAGE)),
        };
        let organization = self.bots.organization(caller);
        let mut rows = self
            .store
            .publishes(Query {
                organization: organization.as_deref(),
                item: text_of(args, "item"),
                project: text_of(args, "project"),
                limit: limit as u32 + 1,
                before: before.as_ref().map(|(at, key)| (*at, key.as_str())),
            })
            .map_err(store_error)?;
        let more = rows.len() as u64 > limit;
        rows.truncate(limit as usize);
        let next = if more {
            rows.last().map(|r| format!("{}:{}", r.at, r.key))
        } else {
            None
        };
        Ok(json!({"rows": rows, "next": next}))
    }

    fn probe_project(&self, caller: &Caller, args: &Value) -> Result<String, ApiError> {
        match args.get("project") {
            None | Some(Value::Null) => {}
            Some(Value::String(project)) => {
                if !self.bots.own_project(caller, project)? {
                    return Err(refuse(
                        "An agent can probe only its own project.",
                        "not_own_project",
                    ));
                }
                return Ok(project.clone());
            }
            Some(_) => return Err(bad(PROBE_USAGE)),
        }
        match self.bots.own_projects(caller)?.as_slice() {
            [only] => Ok(only.clone()),
            _ => Err(bad("Say which project with project.").with_reason("no_project")),
        }
    }

    fn probe_for(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier == Tier::App {
            return self.probe.call(args);
        }
        let project = self.probe_project(caller, args)?;
        let mut scoped = bare(args);
        scoped["project"] = json!(project);
        let issue = args
            .get("issue")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0 && i64::try_from(*n).is_ok())
            .ok_or_else(|| bad(PROBE_USAGE))?;
        if args.get("live").and_then(Value::as_bool) != Some(true) {
            if dry_run(args) {
                return Ok(json!({"dryRun": true, "op": ops::BOTS_PUBLISH_PROBE,
                    "would": "apply", "free": true, "state": "dry_run", "error": null}));
            }
            return Ok(freed(self.probe.call(&scoped)?, "done"));
        }
        self.bots.gate()?;
        let repo = self
            .probe
            .target(&project)
            .map_err(|why| bad("That project has no repository set up.").with_reason(why))?
            .repo;
        self.bots.ask_change(
            caller,
            args,
            Widening {
                op: ops::BOTS_PUBLISH_PROBE,
                project: &project,
                bot: "",
                apply: json!({"issue": issue, "live": true, "project": project}),
                text: String::new(),
                fact: Some(fact(
                    PROBE_LIVE_LINE,
                    json!({"issue": issue.to_string(), "project": project, "repo": repo}),
                )),
            },
        )
    }
}

impl OpGroup for PublishOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_PUBLISHES => Some(OpSpec::AGENT_READ),
            ops::BOTS_PUBLISH_PROBE => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_PUBLISHES => self.publishes(caller, args),
            ops::BOTS_PUBLISH_PROBE => self.probe_for(caller, args),
            _ => Err(ApiError::bad_request("Unknown op.")),
        }
    }
}

#[cfg(test)]
#[path = "bots_publish_ops_tests.rs"]
mod tests;
