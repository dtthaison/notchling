use std::sync::Arc;

use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_work::bots::marks::{Mark, MarkKind};
use notchling_work::bots::placement::{place, Machine};
use serde_json::{json, Value};

use crate::bots_asks::{KEY_REUSED, PROPOSALS_PER_DAY};
use crate::bots_checks::NodeChecks;
use crate::bots_ops::{bad, refuse, store_error, text_of, BotsOps};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};

const MARK_USAGE: &str = "bots.mark.set takes {\"node\": text, \"kind\": \"model\"|\"checks\"|\"publish\", \"on\": bool, \"atOnce\": number?, \"consent\": {...}?, \"dryRun\": bool?}";
const CHECKS_USAGE: &str = "bots.checks takes {\"item\": text, \"sha\": text?, \"limit\": number?}";
const PROBE_USAGE: &str = "bots.checks.probe takes {\"node\": text}";

pub fn can_run_checks(status: &Value, member: &Value) -> bool {
    member["state"] == "active"
        && member["id"].as_str().is_some_and(|id| {
            status["cluster"]["home"]
                .as_str()
                .is_none_or(|home| home != id)
        })
}

fn is_publisher(status: &Value, marks: &[Mark], node: &str) -> bool {
    status["me"].as_str() == Some(node)
        || status["cluster"]["home"].as_str() == Some(node)
        || marks
            .iter()
            .any(|m| m.node == node && m.kind == MarkKind::Publish)
}

pub(crate) fn machines_of(
    status: &Value,
    marks: &[Mark],
    tools: impl Fn(&str) -> Vec<String>,
    running: impl Fn(&str) -> u32,
) -> Vec<Machine> {
    let members = status["members"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    members
        .iter()
        .filter_map(|member| {
            let id = member["id"].as_str()?;
            let online = member["online"] == json!(true) && member["state"] == "active";
            let publisher = is_publisher(status, marks, id);
            Some(Machine {
                id: id.to_string(),
                online,
                publisher,
                worker: can_run_checks(status, member),
                tools: if online && !publisher {
                    tools(id)
                } else {
                    Vec::new()
                },
                running: running(id),
            })
        })
        .collect()
}

impl BotsOps {
    pub fn bind_checks(&self, checks: Arc<NodeChecks>) {
        let _ = self.checks.set(checks);
    }

    fn mark_org(&self, caller: &Caller) -> String {
        self.organization(caller)
            .unwrap_or_else(|| PERSONAL_ID.to_string())
    }

    fn fleet_checks(&self) -> Result<&Arc<NodeChecks>, ApiError> {
        self.checks.get().ok_or_else(|| {
            ApiError::new(
                notchling_local_api::ErrorCode::Unavailable,
                "No cluster is running here.",
            )
            .with_reason("no_cluster")
        })
    }

    pub(crate) fn checks_op(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_CHECKS => self.checks_read(caller, args),
            ops::BOTS_MARKS => self.marks_read(caller),
            ops::BOTS_PLACEMENT => self.placement_read(caller),
            ops::BOTS_MARK_SET => self.mark_set(caller, args),
            ops::BOTS_CHECKS_PROBE => {
                self.gate()?;
                let node = text_of(args, "node").ok_or_else(|| bad(PROBE_USAGE))?;
                if caller.tier != Tier::App && self.organization(caller).is_none() {
                    return Err(refuse(
                        "Run this from a verified agent session in a project of an organization.",
                        "unverified",
                    ));
                }
                self.fleet_checks()?.probe(&self.mark_org(caller), node)
            }
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }

    fn checks_read(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = text_of(args, "item").ok_or_else(|| bad(CHECKS_USAGE))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 200) as u32;
        let rows = self
            .store
            .checks(
                &self.mark_org(caller),
                item,
                text_of(args, "sha"),
                None,
                limit,
            )
            .map_err(store_error)?;
        Ok(json!({"rows": rows}))
    }

    fn marks_read(&self, caller: &Caller) -> Result<Value, ApiError> {
        let org = self.mark_org(caller);
        let marks = self.store.marks(&org).map_err(store_error)?;
        let machines = self
            .checks
            .get()
            .map(|c| c.machines(&org))
            .unwrap_or_default();
        let rows: Vec<Value> = marks
            .iter()
            .map(|m| {
                let tools = machines
                    .iter()
                    .find(|n| n.id == m.node)
                    .map(|n| n.tools.clone());
                json!({"node": m.node, "kind": m.kind, "atOnce": m.at_once,
                    "tools": tools.unwrap_or_default()})
            })
            .collect();
        Ok(json!({"marks": rows}))
    }

    fn placement_read(&self, caller: &Caller) -> Result<Value, ApiError> {
        let org = self.mark_org(caller);
        let marks = self.store.marks(&org).map_err(store_error)?;
        let machines = self
            .checks
            .get()
            .map(|c| c.machines(&org))
            .unwrap_or_default();
        let steps: Vec<Value> = MarkKind::ALL
            .iter()
            .map(|kind| {
                let tools: &[&str] = if *kind == MarkKind::Checks {
                    &["runner"]
                } else {
                    &[]
                };
                let placed = place(*kind, &marks, &machines, tools, None);
                if *kind == MarkKind::Checks && placed.node.is_none() && self.checks_run_here() {
                    return json!({"kind": kind, "here": true});
                }
                serde_json::to_value(placed).unwrap_or_default()
            })
            .collect();
        Ok(json!({"steps": steps}))
    }

    fn mark_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let node = text_of(args, "node").ok_or_else(|| bad(MARK_USAGE))?;
        let kind = text_of(args, "kind")
            .and_then(MarkKind::parse)
            .ok_or_else(|| bad(MARK_USAGE))?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(MARK_USAGE))?;
        let at_once = match args.get("atOnce").filter(|v| !v.is_null()) {
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad(MARK_USAGE))?,
            None => 1,
        };
        let mark = Mark {
            node: node.to_string(),
            kind,
            at_once,
        };
        let org = if caller.tier == Tier::App {
            text_of(args, "organization")
                .unwrap_or(PERSONAL_ID)
                .to_string()
        } else {
            self.mark_org(caller)
        };
        let status = self
            .checks
            .get()
            .map(|c| c.status(&org))
            .unwrap_or(Value::Null);
        let known = status["members"]
            .as_array()
            .is_some_and(|m| m.iter().any(|m| m["id"] == json!(node)));
        if on && !known {
            return Err(bad("There is no such machine.").with_reason("no_machine"));
        }
        let marks = self.store.marks(&org).map_err(store_error)?;
        let publisher = is_publisher(&status, &marks, node);
        mark.validate(on, publisher)
            .map_err(|r| refuse("That machine cannot take that mark.", r))?;
        if caller.tier != Tier::App {
            return self.mark_card(caller, args, &mark, on, &org);
        }
        self.store
            .set_mark(&org, &mark, on, self.now())
            .map_err(store_error)?;
        Ok(json!({"node": node, "kind": kind, "on": on, "atOnce": at_once}))
    }

    fn mark_card(
        &self,
        caller: &Caller,
        args: &Value,
        mark: &Mark,
        on: bool,
        org: &str,
    ) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        let (reason, expires_in_ms, key) = options(args);
        let apply_args = json!({"node": mark.node, "kind": mark.kind, "on": on,
            "atOnce": mark.at_once, "organization": org});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let request =
            json!({"op": ops::BOTS_MARK_SET, "action": BotChangeAction::Mark, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, BOT_CHANGE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("mark:{}:{}", mark.node, mark.kind.as_str()),
            request,
            change: json!({"action": BotChangeAction::Mark,
                "apply": {"op": ops::BOTS_MARK_SET, "args": apply_args}}),
            facts: json!([fact(
                "bots-checks-mark-fact",
                json!({"node": mark.node, "kind": mark.kind.as_str(),
                    "on": if on { "on" } else { "off" }, "at_once": mark.at_once})
            )]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::BOTS_MARK_SET, "would": "ask",
                "change": opening.change, "request": would, "error": null}),
            );
        }
        let quota = format!("session:{session}");
        if !self
            .store
            .take_quota(&quota, "mark", PROPOSALS_PER_DAY, self.now())
            .map_err(store_error)?
        {
            return Err(refuse("That is enough mark requests for today.", "cap"));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }
}

#[cfg(test)]
#[path = "marks_ops_tests.rs"]
mod tests;
