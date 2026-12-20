use super::{bad, card_vars, ChecksAsks, KEY_REUSED};
use crate::checks_gate::GATE_SET;
use crate::checks_sets::{find, required_path, state_of};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown, switch_off};
use crate::switches::INSTALL_OFF;
use notchling_engine::checks::config;
use notchling_engine::checks::gate::RETRIES_RANGE;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Installer = Arc<dyn Fn() -> Result<Value, ApiError> + Send + Sync>;

const SET_UP: &str =
    "Checks are set up for this project already: every set is approved, Gate on Stop is on and the Stop hook is installed.";
const OFF_ALREADY: &str = "Gate on Stop is off for this project already.";
const NIGHTLY: &str = "nightly";

pub struct Missing {
    pub sets: Vec<(String, String)>,
    pub gate: Option<Value>,
    pub hook: bool,
}

impl Missing {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.gate.is_none() && !self.hook
    }
}

fn retries_of(args: &Value) -> Result<Option<u64>, ApiError> {
    match args.get("retries") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(n) if (RETRIES_RANGE.0 as u64..=RETRIES_RANGE.1 as u64).contains(&n) => {
                Ok(Some(n))
            }
            _ => Err(ApiError::bad_request(format!(
                "retries is {} to {}",
                RETRIES_RANGE.0, RETRIES_RANGE.1
            ))),
        },
    }
}

fn warm_of(args: &Value) -> Result<Option<bool>, ApiError> {
    match args.get("warm") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => Err(ApiError::bad_request("warm is true or false")),
    }
}

pub(crate) fn require_applied(reply: Value) -> Result<Value, ApiError> {
    if reply.get("applied").and_then(Value::as_bool) == Some(true) {
        return Ok(reply);
    }
    let message = reply
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(INSTALL_OFF);
    Err(switch_off(message))
}

fn check_hook_reply(reply: Value) -> Result<Value, ApiError> {
    if reply.get("applied").is_some() {
        return require_applied(reply);
    }
    Ok(reply)
}

fn step(name: &str, extra: Value, result: Result<Value, ApiError>) -> (Value, bool) {
    let mut row = json!({"step": name});
    if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
        row.extend(extra.clone());
    }
    match result {
        Ok(reply) => {
            row["ok"] = json!(true);
            row["result"] = reply;
            (row, true)
        }
        Err(e) => {
            row["ok"] = json!(false);
            row["error"] = json!(e.message);
            if let Some(reason) = e
                .data
                .as_ref()
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str)
            {
                row["reason"] = json!(reason);
            }
            (row, false)
        }
    }
}

impl ChecksAsks {
    pub(crate) fn missing(
        &self,
        root: &Path,
        loaded: &config::Loaded,
        retries: Option<u64>,
        warm: Option<bool>,
    ) -> Result<Missing, ApiError> {
        find(loaded, GATE_SET)?;
        let project = root.display().to_string();
        let approvals = self.checks.sets.approvals_ref();
        let sets = loaded
            .sets
            .iter()
            .filter_map(|entry| entry.as_ref().ok())
            .filter(|(set, _)| set.name != NIGHTLY)
            .filter(|(set, hash)| {
                let approved = approvals.and_then(|a| a.get(&project, &set.name));
                state_of(approved.as_ref(), hash) != "approved"
            })
            .map(|(set, hash)| (set.name.clone(), hash.clone()))
            .collect();
        let now = self.checks.gate_settings_of(&project)?;
        let gate = (!now.on).then(|| {
            let mut gate =
                json!({"on": true, "maxRetries": retries.unwrap_or(u64::from(now.retries()))});
            if let Some(warm) = warm {
                gate["warmStart"] = json!(warm);
            }
            gate
        });
        let hook = self.checks.gate_slot() == Some(false);
        Ok(Missing { sets, gate, hook })
    }

    pub(super) fn setup_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_path(args, ops::CHECKS_SETUP_REQUEST)?;
        self.checks.inherit(&root);
        let (loaded, _) = self.checks.nightly.configuration(&root);
        self.setup_for(caller, args, &root, &loaded)
    }

    pub(crate) fn setup_for(
        &self,
        caller: &Caller,
        args: &Value,
        root: &Path,
        loaded: &config::Loaded,
    ) -> Result<Value, ApiError> {
        let retries = retries_of(args)?;
        let warm = warm_of(args)?;
        let project = root.display().to_string();
        let missing = self.missing(root, loaded, retries, warm)?;
        if missing.is_empty() {
            return Err(bad(SET_UP).with_reason("already_set_up"));
        }
        let mut facts = Vec::new();
        let mut shown_sets = Vec::new();
        for (name, hash) in &missing.sets {
            let (set, _) = find(loaded, name)?;
            facts.push(fact(
                "consent-checks-approve",
                card_vars(&project, set, hash)?,
            ));
            shown_sets.push(json!({"set": name, "hash": hash, "steps": set.steps}));
        }
        if let Some(gate) = &missing.gate {
            facts.push(fact(
                "consent-checks-setup-gate",
                json!({"project": project, "set": GATE_SET, "retries": gate["maxRetries"].to_string()}),
            ));
        }
        if missing.hook {
            facts.push(fact("consent-checks-setup-hook", json!({})));
        }
        let sets: Vec<Value> = missing
            .sets
            .iter()
            .map(|(name, hash)| json!({"set": name, "hash": hash}))
            .collect();
        let inner =
            json!({"path": project, "sets": sets, "gate": missing.gate, "hook": missing.hook});
        let request = json!({"op": ops::CHECKS_SETUP_REQUEST, "project": project, "sets": sets, "gate": missing.gate, "hook": missing.hook});
        self.open_card(
            caller,
            args,
            ops::CHECKS_SETUP_REQUEST,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#setup"),
                request,
                change: json!({
                    "action": "setup",
                    "project": project,
                    "sets": shown_sets,
                    "gate": missing.gate,
                    "hook": missing.hook,
                    "apply": {"op": ops::CHECKS_SETUP_APPLY, "args": inner},
                }),
                facts: Value::Array(facts),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn off_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_path(args, ops::CHECKS_GATE_REQUEST_OFF)?;
        let project = root.display().to_string();
        if !self.checks.gate_settings_of(&project)?.on {
            return Err(bad(OFF_ALREADY).with_reason("already_off"));
        }
        let inner = json!({"path": project, "on": false});
        let request = json!({"op": ops::CHECKS_GATE_REQUEST_OFF, "project": project});
        self.open_card(
            caller,
            args,
            ops::CHECKS_GATE_REQUEST_OFF,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#gate-off"),
                request,
                change: json!({
                    "action": "gate_off",
                    "project": project,
                    "apply": {"op": ops::CHECKS_GATE_SET, "args": inner},
                }),
                facts: json!([fact("consent-checks-gate-off", json!({"project": project}))]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn open_card(
        &self,
        caller: &Caller,
        args: &Value,
        op: &str,
        mut opening: Opening,
    ) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, key) = options(args);
        opening.reason = reason;
        opening.expires_in_ms = expires_in_ms;
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, CHECKS_APPROVE, key)? {
                    Some(first) if first.request == opening.request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        opening.key = key;
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": op,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(super) fn setup_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let (loaded, _) = self.checks.nightly.configuration(&PathBuf::from(project));
        for shown in row.change["sets"].as_array().into_iter().flatten() {
            let name = shown["set"].as_str().unwrap_or_default();
            match find(&loaded, name) {
                Ok((_, hash)) if shown["hash"] == hash => {}
                Ok(_) => return Err(format!("the {name} set changed since the card was shown")),
                Err(e) => return Err(e.message),
            }
        }
        Ok(())
    }

    pub(super) fn setup_apply(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, ops::CHECKS_SETUP_APPLY)?;
        let project = root.display().to_string();
        let mut steps = Vec::new();
        let mut done = true;
        for shown in args["sets"].as_array().into_iter().flatten() {
            let body = json!({"path": project, "set": shown["set"], "hash": shown["hash"]});
            let (row, ok) = step(
                "approve",
                json!({"set": shown["set"], "hash": shown["hash"]}),
                self.checks.approve_op(caller, &body),
            );
            steps.push(row);
            if !ok {
                done = false;
                break;
            }
        }
        let mut gate_before = None;
        if let Some(gate) = args.get("gate").filter(|g| done && g.is_object()) {
            let was = self.checks.gate_settings_of(&project).ok();
            let mut body = gate.clone();
            body["path"] = json!(project);
            let (row, ok) = step("gate", json!({}), self.checks.gate_set(&body));
            if ok
                && was.as_ref().is_some_and(|g| !g.on)
                && self.checks.gate_settings_of(&project).is_ok_and(|g| g.on)
            {
                gate_before = was.zip(self.checks.gate_settings_of(&project).ok());
            }
            steps.push(row);
            done = ok;
        }
        if done && args.get("hook").and_then(Value::as_bool) == Some(true) {
            let result = match self.checks.gate.install_hook.get() {
                Some(install) => install().and_then(check_hook_reply),
                None => Err(ApiError::internal("no installer for the Stop hook")),
            };
            let (row, ok) = step("hook", json!({}), result);
            steps.push(row);
            done = ok;
        }
        if let (false, Some((before, after)), Some(settings)) =
            (done, gate_before, self.checks.gate.settings.as_ref())
        {
            let _ = settings.restore_if(&project, &after, before);
        }
        Ok(json!({"project": project, "done": done, "steps": steps}))
    }
}
