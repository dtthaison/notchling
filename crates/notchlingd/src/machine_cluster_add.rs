use super::machine_asks::MachineAsks;
use super::machine_asks_plans::CLUSTER_ADD;
use super::machines_ops::{bad, caller_of, never};
use crate::consent_ops::ConsentOps;
use notchling_engine::consent::{Consent, MACHINE};
use notchling_engine::machines::step::CheckState;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{bind_identity, ops, AgentIdentity, ApiError, Bound, Caller};
use serde_json::{json, Value};
use std::time::Duration;

pub const ADD_USAGE: &str =
    "cluster.add takes {\"machine\": \"<name>\"} or {\"address\": \"user@host\", \"name\"?, \"sshKey\"?}; cluster.add.status takes {\"machine\"?, \"id\"?, \"waitMs\"?}";

const WAIT_MAX_MS: u64 = 25_000;

fn machine_of(args: &Value) -> Option<&str> {
    args.get("machine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn address_of(args: &Value) -> Option<&str> {
    args.get("address")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|address| !address.is_empty())
}

fn is_add(row: &Consent) -> bool {
    row.kind == MACHINE && row.change["action"] == CLUSTER_ADD
}

struct Asker {
    session: Option<String>,
    mine: String,
    _bound: Option<Bound>,
}

impl MachineAsks {
    fn asker(&self, caller: &Caller) -> Result<Asker, ApiError> {
        if ConsentOps::app_only(caller).is_ok() {
            return Ok(Asker {
                session: None,
                mine: PERSONAL_ID.to_string(),
                _bound: Some(bind_identity(Some(AgentIdentity::shell()))),
            });
        }
        let (session, mine) = caller_of(&self.consent.who(caller))?;
        Ok(Asker {
            session: Some(session),
            mine,
            _bound: None,
        })
    }

    pub(super) fn start_add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let Asker { mine, _bound, .. } = self.asker(caller)?;
        self.machines.gate()?;
        self.machines.cluster_gate()?;
        if !args.is_object() {
            return Err(bad(ADD_USAGE));
        }
        let mut wrapped = args.clone();
        wrapped["action"] = json!(CLUSTER_ADD);
        wrapped["args"] = match (machine_of(args), address_of(args)) {
            (Some(name), None) => {
                let machine = self.machines.owned(name, &mine, never)?;
                self.machines
                    .engine
                    .refresh_cheap(Some(std::slice::from_ref(&machine.name)));
                json!({"machine": name})
            }
            (None, Some(address)) => {
                let mut inner = json!({"address": address});
                for key in ["name", "sshKey"] {
                    if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
                        inner[key] = value.clone();
                    }
                }
                inner
            }
            _ => return Err(bad(ADD_USAGE)),
        };
        self.request_as(caller, &wrapped, ops::CLUSTER_ADD, &[CLUSTER_ADD])
    }

    pub(super) fn step_states(&self, machine: &str, steps: &Value) -> Value {
        let results = self.machines.engine.results(machine);
        let rows: Vec<Value> = steps
            .as_array()
            .into_iter()
            .flatten()
            .map(|step| {
                let found = step["id"]
                    .as_str()
                    .and_then(|id| results.iter().find(|(key, _)| key.raw() == id))
                    .map(|(_, result)| &result.state);
                let (state, status, text) = match found {
                    Some(CheckState::Pass(text)) => ("pass", "done", text.as_str()),
                    Some(CheckState::Fail(text)) => ("fail", "failed", text.as_str()),
                    Some(CheckState::CantTell(text)) => ("cant_tell", "waiting", text.as_str()),
                    None => ("unknown", "waiting", ""),
                };
                let reason = (status == "failed").then_some(text);
                json!({"id": step["id"], "title": step["title"], "state": state,
                    "status": status, "reason": reason, "text": text})
            })
            .collect();
        json!(rows)
    }

    fn add_view(&self, row: &Consent) -> Value {
        let machine = row.change["machine"].as_str().unwrap_or_default();
        json!({
            "id": row.id,
            "machine": machine,
            "state": row.state.as_str(),
            "steps": self.step_states(machine, &row.change["steps"]),
            "health": self.health_of(machine),
            "request": self.consent.project(row, true),
        })
    }

    pub(super) fn add_status(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let Asker {
            session,
            mine,
            _bound,
        } = self.asker(caller)?;
        self.machines.gate()?;
        let machine = machine_of(args);
        let in_scope = |row: &Consent| {
            is_add(row)
                && row.session == session
                && (session.is_some() || !row.verified)
                && row.organization.as_deref().unwrap_or(PERSONAL_ID) == mine
                && machine.is_none_or(|name| {
                    row.change["machine"]
                        .as_str()
                        .is_some_and(|have| have.eq_ignore_ascii_case(name))
                })
        };
        let id = match args.get("id") {
            None => None,
            Some(id) => Some(
                id.as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| bad(ADD_USAGE))?,
            ),
        };
        let found = match id {
            Some(id) => self.consent.row_of(caller, id).ok(),
            None => match &session {
                Some(session) => self.consent.store.of_session(session),
                None => self.consent.store.all(),
            }
            .map_err(ApiError::internal)?
            .into_iter()
            .filter(in_scope)
            .max_by_key(|row| row.created_ms),
        };
        let Some(mut row) = found.filter(in_scope) else {
            return match id {
                Some(_) => Err(bad("No such cluster add.").with_reason("no_run")),
                None => Ok(json!({"run": null})),
            };
        };
        let wait =
            Duration::from_millis(args["waitMs"].as_u64().unwrap_or_default().min(WAIT_MAX_MS));
        if !wait.is_zero() && !row.state.closed() {
            row = self.consent.wait_for(&row.id, wait).unwrap_or(row);
        }
        Ok(self.add_view(&row))
    }
}
