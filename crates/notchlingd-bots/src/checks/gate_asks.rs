use super::{bad, ChecksAsks};
use crate::checks_gate::edited;
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of};
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, AgentIdentity, ApiError, Caller};
use notchling_work::checks::gate::{changes, GateChange};
use notchling_work::checks::turn_end::TurnTool;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const SET_FIELDS: [&str; 4] = ["maxRetries", "onTimeout", "feedback", "warmStart"];
const NOT_ON_OFF: &str =
    "To turn Gate on Stop on, use checks setup; to turn it off, checks gate request-off.";
const GATE_OFF: &str = "Gate on Stop is off for this project. Turn it on with its settings through checks.setup.request (notchling checks setup).";
const NO_CHANGE: &str = "Gate on Stop is set that way already, so there is nothing to change.";
const PAUSED_ALREADY: &str = "Gate on Stop is paused for that session already.";
const NOT_PAUSED: &str = "Gate on Stop is not paused for your session.";
const NOT_OWN_SESSION: &str = "An agent may pause or resume Gate on Stop only for its own session.";
const NOT_OWN_PROJECT: &str = "An agent may pause Gate on Stop only in its own session's project.";
const PAUSE_USAGE: &str = "checks.gate.request_pause takes {\"session\"?: your session id, \"paused\"?: true or false, \"path\"?: your session's project folder}";

fn own_root(who: &AgentIdentity) -> Option<PathBuf> {
    let folder = who
        .folder
        .as_deref()
        .filter(|f| Path::new(f).is_absolute())?;
    crate::checks_gate::project_of(Path::new(folder))
        .or_else(|| std::fs::canonicalize(folder).ok())
        .map(|found| crate::checks_projects::project_root(&found))
}

fn same_place(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    canon(a) == canon(b)
}

fn owns(who: &AgentIdentity, project: &Path) -> bool {
    own_root(who).is_some_and(|root| same_place(&root, project))
}

pub(super) fn tool_name(tool: Option<TurnTool>) -> &'static str {
    tool.and_then(|t| notchling_engine::contract::Tool::parse(t.as_str()))
        .map_or("", notchling_engine::contract::Tool::title)
}

fn row_of(change: &GateChange) -> Value {
    let mut row = json!({
        "field": change.field,
        "from": change.from,
        "to": change.to,
        "stricter": change.stricter,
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
        if !before.on {
            return Err(bad(GATE_OFF).with_reason("gate_off"));
        }
        let after = edited(before.clone(), &inner)?;
        let changed = changes(&before, &after);
        if changed.is_empty() {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let rows: Vec<Value> = changed.iter().map(row_of).collect();
        if changed.iter().all(|c| c.stricter) && owns(&who, &root) {
            if dry_run(args) {
                return Ok(json!({"dryRun": true, "op": ops::CHECKS_GATE_REQUEST_SET,
                    "would": "apply", "changes": rows, "error": null}));
            }
            let reply = self.checks.gate_set_if(&project, &before, &inner)?;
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
        let session = session_of(&who)?;
        match args.get("session") {
            None | Some(Value::Null) => {}
            Some(Value::String(s)) if *s == session => {}
            Some(Value::String(_)) => return Err(forbidden(NOT_OWN_SESSION, "not_own_session")),
            Some(_) => return Err(bad(PAUSE_USAGE)),
        }
        let paused = match args.get("paused") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(paused)) => *paused,
            Some(_) => return Err(bad(PAUSE_USAGE)),
        };
        let inner = json!({"session": session, "paused": paused});
        if !paused {
            if !self.checks.gate_paused(&session) {
                return Err(bad(NOT_PAUSED).with_reason("not_paused"));
            }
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
        let root = own_root(&who).ok_or_else(|| forbidden(NOT_OWN_PROJECT, "not_own_project"))?;
        let project = match args.get("path").filter(|p| !p.is_null()) {
            Some(_) => {
                let path = required_path(args, ops::CHECKS_GATE_REQUEST_PAUSE)?;
                if !same_place(&root, &path) {
                    return Err(forbidden(NOT_OWN_PROJECT, "not_own_project"));
                }
                path.display().to_string()
            }
            None => root.display().to_string(),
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
