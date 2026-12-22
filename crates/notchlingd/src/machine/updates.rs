use super::machine_asks::MachineAsks;
use super::machine_update_runs::{view, Update};
use super::machines_ops::{bad, caller_of, forbidden, never, Plan};
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use notchling_engine::accounts::Secret;
use notchling_engine::consent::{new_id, Consent, State, MACHINE};
use notchling_engine::machines::build_id::build_id;
use notchling_engine::machines::engine_plan::PlanKind;
use notchling_engine::machines::registry::{AdminAccess, Machine};
use notchling_engine::machines::update_run::{plan_digest, Run};
use notchling_local_api::{ops, ApiError, Caller};
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

pub(super) const ACTION: &str = "update_notchling";

fn names(args: &Value) -> Result<Vec<String>, ApiError> {
    let names = args.get("machines").cloned().unwrap_or(json!([]));
    let names: Vec<String> =
        serde_json::from_value(names).map_err(|_| bad(t::cluster::update_bad_names()))?;
    let unique: BTreeSet<_> = names.iter().map(|name| name.to_lowercase()).collect();
    if unique.len() != names.len() || names.iter().any(|name| name.trim().is_empty()) {
        return Err(bad(t::cluster::update_bad_names()));
    }
    Ok(names)
}

fn not_found() -> ApiError {
    bad(t::cluster::update_no_run())
}

fn consent_update(row: &Consent) -> bool {
    row.kind == MACHINE && row.change["action"] == ACTION
}

impl MachineAsks {
    fn targets(&self, names: &[String], mine: Option<&str>) -> Result<Vec<Machine>, ApiError> {
        if let Some(mine) = mine {
            return names
                .iter()
                .map(|name| self.machines.owned(name, mine, never))
                .collect();
        }
        let all = self.machines.all();
        names
            .iter()
            .map(|name| {
                let mut matches = all
                    .iter()
                    .filter(|machine| machine.name.eq_ignore_ascii_case(name));
                match (matches.next(), matches.next()) {
                    (Some(only), None) if only.name == *name => Ok(only.clone()),
                    _ => Err(bad(t::cluster::update_changed())),
                }
            })
            .collect()
    }

    fn offered_names(&self, mine: &str) -> Vec<String> {
        let status = self.machines.members.status();
        let failed = self.machines.engine.binary_failures();
        self.machines
            .all()
            .into_iter()
            .filter(|machine| machine.organization_id() == mine)
            .filter(|machine| {
                status["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|member| {
                        if member["id"] == status["me"] || member["state"] != "active" {
                            return false;
                        }
                        let shell_running =
                            status["jobs"].as_array().into_iter().flatten().any(|job| {
                                job["node"] == member["id"]
                                    && job["tool"] == "shell"
                                    && matches!(
                                        job["state"].as_str(),
                                        Some("running" | "dispatching")
                                    )
                            });
                        !shell_running
                            && member["name"] == machine.name
                            && match (build_id(), member["versions"]["build"].as_str()) {
                                (Some(ours), Some(theirs)) => ours != theirs,
                                _ => failed.contains(&machine.name),
                            }
                    })
            })
            .map(|machine| machine.name)
            .collect()
    }

    pub(super) fn update_plan(&self, args: &Value, mine: &str) -> Result<Plan, ApiError> {
        let names = names(args)?;
        if names.is_empty() {
            return Err(bad(t::cluster::update_nothing()));
        }
        let machines = self.targets(&names, Some(mine))?;
        let names: Vec<_> = machines.iter().map(|m| m.name.clone()).collect();
        let plan = self
            .machines
            .engine
            .plan("", PlanKind::UpdateNotchling(names.clone()))
            .map_err(|why| bad(&why))?;
        self.machines.engine.cancel(plan.id);
        let mut facts = Vec::new();
        for (machine, step) in machines.iter().zip(&plan.steps) {
            facts.push(self.machines.machine_fact(machine));
            facts.push(json!({"line": "consent-machine-step", "args": {"title": step.title, "display": step.display}}));
            if step.needs_admin && machine.admin() == AdminAccess::RootSsh {
                facts.push(json!({"line": "consent-machine-admin", "args": {"need": "root"}}));
            }
        }
        let digest = plan_digest(&plan, &machines);
        Ok(Plan {
            action: ACTION,
            target: format!("{ACTION}:{digest}"),
            change: json!({
                "action": ACTION, "args": {"machines": names}, "digest": digest,
                "apply": {"op": ops::MACHINES_APPLY, "args": {}},
            }),
            facts: json!(facts),
        })
    }

    pub(super) fn start_update(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let names = names(args)?;
        if ConsentOps::app_only(caller).is_ok() {
            let expected = args["digest"]
                .as_str()
                .ok_or_else(|| bad(t::cluster::update_changed()))?;
            if names.is_empty() {
                return Err(bad(t::cluster::update_nothing()));
            }
            let passwords: Option<BTreeMap<String, String>> = args
                .get("passwords")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| bad(t::cluster::update_bad_names()))?;
            let update = Update {
                id: new_id().ok_or_else(|| ApiError::internal(t::cluster::update_interrupted()))?,
                machines: self.targets(&names, None)?,
                expected: expected.to_owned(),
                session: None,
                preparation_error: args["preparationError"].as_str().map(str::to_owned),
                passwords: passwords
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(name, password)| (name, Secret::new(password)))
                    .collect(),
            };
            return self.updates.start(update).map(view);
        }
        let (_, mine) = caller_of(&self.consent.who(caller))?;
        self.machines.gate()?;
        let (reason, expires_in_ms, key) = options(args);
        let request = json!({"op": ops::MACHINES_UPDATE, "machines": names});
        if let Some(key) = key.as_deref().filter(|key| !key.is_empty()) {
            if let Some(first) = self.consent.earlier(caller, MACHINE, key)? {
                if first.request != request {
                    return Err(bad(t::cluster::update_key_reused()).with_reason("key_reused"));
                }
                return Ok(self.update_request_view(first));
            }
        }
        let names = if names.is_empty() {
            self.offered_names(&mine)
        } else {
            names
        };
        let plan = self.update_plan(&json!({"machines": names}), &mine)?;
        let opening = Opening {
            kind: MACHINE,
            target: plan.target,
            change: plan.change,
            facts: plan.facts,
            request,
            parts: None,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if args["dryRun"] == true {
            return Ok(json!({"dryRun": true, "request": self.consent.would(&opening)?}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(self.update_request_view(opened.row().clone()))
    }

    pub(super) fn apply_update(&self, row: &Consent, mine: &str) -> Result<Value, ApiError> {
        let names = names(&row.change["args"])?;
        let machines = self.targets(&names, Some(mine))?;
        let saved_facts = row
            .facts
            .as_array()
            .into_iter()
            .flatten()
            .filter(|fact| fact["line"] == "consent-machine")
            .cloned();
        let current_facts = machines
            .iter()
            .map(|machine| self.machines.machine_fact(machine));
        if saved_facts.ne(current_facts) {
            return Err(forbidden(t::cluster::update_changed(), "stale"));
        }
        self.updates
            .start(Update {
                id: row.id.clone(),
                machines,
                expected: row.change["digest"].as_str().unwrap_or_default().to_owned(),
                session: row.session.clone(),
                passwords: BTreeMap::new(),
                preparation_error: None,
            })
            .map(view)
    }

    fn update_request_view(&self, row: Consent) -> Value {
        if let Some(run) = self.updates.get(Some(&row.id), row.session.as_deref()) {
            return view(run);
        }
        let mut run = Run::new(
            row.id.clone(),
            names(&row.change["args"]).unwrap_or_default(),
        );
        if row.state == State::Applied {
            run.fail_remaining(t::cluster::update_no_run());
            return view(run);
        }
        let state = if row.state.closed() {
            row.state.as_str()
        } else {
            "waiting"
        };
        json!({"id": row.id, "state": state, "run": run, "request": self.consent.project(&row, true)})
    }

    pub(super) fn update_status(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = match args.get("id") {
            None => None,
            Some(id) => Some(
                id.as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(not_found)?,
            ),
        };
        if ConsentOps::app_only(caller).is_ok() {
            return match (id, self.updates.get(id, None)) {
                (_, Some(run)) => Ok(view(run)),
                (Some(_), None) => Err(not_found()),
                (None, None) => Ok(json!({"run": null})),
            };
        }
        let (session, mine) = caller_of(&self.consent.who(caller))?;
        let in_scope = |row: &Consent| {
            consent_update(row)
                && row.session.as_deref() == Some(&session)
                && row
                    .organization
                    .as_deref()
                    .unwrap_or(notchling_engine::organizations::PERSONAL_ID)
                    == mine
        };
        let row = if let Some(id) = id {
            self.consent.row_of(caller, id).ok()
        } else {
            self.consent
                .store
                .of_session(&session)
                .map_err(ApiError::internal)?
                .into_iter()
                .filter(in_scope)
                .max_by_key(|row| row.created_ms)
        };
        let Some(mut row) = row.filter(in_scope) else {
            return match id {
                Some(_) => Err(not_found()),
                None => Ok(json!({"run": null})),
            };
        };
        let wait = Duration::from_millis(args["waitMs"].as_u64().unwrap_or_default().min(25_000));
        if !wait.is_zero() {
            if self.updates.get(Some(&row.id), Some(&session)).is_some() {
                self.updates.wait(&row.id, Some(&session), wait);
            } else if !row.state.closed() {
                row = self.consent.wait_for(&row.id, wait).unwrap_or(row);
            }
        }
        Ok(self.update_request_view(row))
    }
}
