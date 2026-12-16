use super::{bad, ChecksAsks};
use crate::checks_gate::edited;
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{dry_run, fact, session_of};
use notchling_engine::checks::gate::{changes, GateChange};
use notchling_engine::checks::turn_end::TurnTool;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};

const SET_FIELDS: [&str; 4] = ["maxRetries", "onTimeout", "feedback", "warmStart"];
const NOT_ON_OFF: &str =
    "To turn Gate on Stop on, use checks setup; to turn it off, checks gate request-off.";
const NO_CHANGE: &str = "Gate on Stop is set that way already, so there is nothing to change.";
const PAUSED_ALREADY: &str = "Gate on Stop is paused for that session already.";
const PAUSE_USAGE: &str = "checks.gate.request_pause takes {\"session\"?: a session id, defaulting to yours, \"paused\"?: true or false, \"path\"?: the project folder, defaulting to your session's}";

fn tool_name(tool: Option<TurnTool>) -> &'static str {
    match tool {
        Some(TurnTool::Codex) => "Codex",
        Some(TurnTool::Antigravity) => "Antigravity",
        None => "",
    }
}

fn row_of(change: &GateChange) -> Value {
    let mut row = json!({
        "field": change.field,
        "from": change.from,
        "to": change.to,
        "looser": change.looser,
    });
    if let Some(tool) = change.tool {
        row["tool"] = json!(tool.as_str());
    }
    row
}

fn fact_of(project: &str, change: &GateChange) -> Value {
    let to_on = change.to == "on";
    match change.field {
        "maxRetries" => fact(
            "consent-checks-gate-set-retries",
            json!({"project": project, "from": change.from, "to": change.to}),
        ),
        "onTimeout" if change.to == "pass" => fact(
            "consent-checks-gate-set-timeout-pass",
            json!({"project": project}),
        ),
        "onTimeout" => fact(
            "consent-checks-gate-set-timeout-block",
            json!({"project": project}),
        ),
        "warmStart" if to_on => fact(
            "consent-checks-gate-set-warm-on",
            json!({"project": project}),
        ),
        "warmStart" => fact(
            "consent-checks-gate-set-warm-off",
            json!({"project": project}),
        ),
        _ if to_on => fact(
            "consent-checks-gate-set-feedback-on",
            json!({"project": project, "tool": tool_name(change.tool)}),
        ),
        _ => fact(
            "consent-checks-gate-set-feedback-off",
            json!({"project": project, "tool": tool_name(change.tool)}),
        ),
    }
}

impl ChecksAsks {
    pub(super) fn set_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_path(args, ops::CHECKS_GATE_REQUEST_SET)?;
        if args.get("on").is_some_and(|on| !on.is_null()) {
            return Err(bad(NOT_ON_OFF).with_reason("use_setup_or_off"));
        }
        let project = root.display().to_string();
        let mut inner = json!({"path": project});
        for field in SET_FIELDS {
            if let Some(value) = args.get(field).filter(|v| !v.is_null()) {
                inner[field] = value.clone();
            }
        }
        let before = self.checks.gate_settings_of(&project)?;
        let after = edited(before.clone(), &inner)?;
        let changed = changes(&before, &after);
        if changed.is_empty() {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let rows: Vec<Value> = changed.iter().map(row_of).collect();
        if !changed.iter().any(|c| c.looser) {
            if dry_run(args) {
                return Ok(json!({"dryRun": true, "op": ops::CHECKS_GATE_REQUEST_SET,
                    "would": "apply", "changes": rows, "error": null}));
            }
            let reply = self.checks.gate_set(&inner)?;
            return Ok(json!({"free": true, "state": "applied", "stricter": true,
                "changes": rows, "project": reply["project"]}));
        }
        let was = serde_json::to_value(&before).map_err(|e| ApiError::internal(e.to_string()))?;
        let facts: Vec<Value> = changed.iter().map(|c| fact_of(&project, c)).collect();
        let request =
            json!({"op": ops::CHECKS_GATE_REQUEST_SET, "project": project, "changes": rows});
        self.open_card(
            caller,
            args,
            ops::CHECKS_GATE_REQUEST_SET,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#gate-set"),
                request,
                change: json!({
                    "action": "gate_set",
                    "project": project,
                    "changes": rows,
                    "before": was,
                    "apply": {"op": ops::CHECKS_GATE_SET, "args": inner},
                }),
                facts: Value::Array(facts),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn gate_set_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let now = self
            .checks
            .gate_settings_of(project)
            .map_err(|e| e.message)?;
        match serde_json::to_value(&now) {
            Ok(now) if now == row.change["before"] => Ok(()),
            _ => Err("the gate's settings changed since the card was shown".to_string()),
        }
    }

    pub(super) fn pause_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        let own = session_of(&who)?;
        let session = match args.get("session") {
            None | Some(Value::Null) => own,
            Some(Value::String(s)) if !s.is_empty() && s.len() <= 128 => s.clone(),
            Some(_) => return Err(bad(PAUSE_USAGE)),
        };
        let paused = match args.get("paused") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(paused)) => *paused,
            Some(_) => return Err(bad(PAUSE_USAGE)),
        };
        let inner = json!({"session": session, "paused": paused});
        if !paused {
            if dry_run(args) {
                return Ok(json!({"dryRun": true, "op": ops::CHECKS_GATE_REQUEST_PAUSE,
                    "would": "apply", "session": session, "paused": false, "error": null}));
            }
            let reply = self.checks.gate_pause(&inner)?;
            return Ok(json!({"free": true, "state": "applied",
                "session": reply["session"], "paused": false}));
        }
        if self.checks.gate_paused(&session) {
            return Err(bad(PAUSED_ALREADY).with_reason("already_paused"));
        }
        let project = match args.get("path").filter(|p| !p.is_null()) {
            Some(_) => required_path(args, ops::CHECKS_GATE_REQUEST_PAUSE)?
                .display()
                .to_string(),
            None => who.root.clone().ok_or_else(|| bad(PAUSE_USAGE))?,
        };
        let request =
            json!({"op": ops::CHECKS_GATE_REQUEST_PAUSE, "session": session, "project": project});
        self.open_card(
            caller,
            args,
            ops::CHECKS_GATE_REQUEST_PAUSE,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#gate-pause:{session}"),
                request,
                change: json!({
                    "action": "gate_pause",
                    "project": project,
                    "session": session,
                    "apply": {"op": ops::CHECKS_GATE_PAUSE, "args": inner},
                }),
                facts: json!([fact(
                    "consent-checks-gate-pause",
                    json!({"session": session, "project": project})
                )]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }
}
