use super::machine_asks::MachineAsks;
use super::machine_asks_plans::{need_word, CLUSTER_ADD, NOTHING_TO_JOIN};
use super::machines_ops::{address_line, bad, forbidden, never, Machines, Plan};
use notchling_engine::consent::Consent;
use notchling_engine::machines::engine_plan::{AdminNeed, ShownPlan};
use notchling_engine::machines::registry::{Machine, NodeSettings};
use notchling_engine::machines::step::StepId;
use notchling_engine::naming;
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Map, Value};

fn rank(need: &str) -> u8 {
    match need {
        "none" => 0,
        "root" => 1,
        "password" => 2,
        _ => 3,
    }
}

pub fn is_late(row: &Consent) -> bool {
    row.change["late"] == json!(true)
}

impl Machines {
    pub fn plan_late(
        &self,
        mut machine: Machine,
        fresh: bool,
        args: &Value,
    ) -> Result<Plan, ApiError> {
        if fresh && naming::machine_generic(&machine.name) {
            return Err(bad(&naming::machine_refusal(&machine.name)));
        }
        machine.node = Some(NodeSettings::default());
        let (steps, need) = self.engine.preview_steps(&machine);
        if let AdminNeed::Refused(why) = &need {
            return Err(bad(why).with_reason("refused"));
        }
        if !steps.iter().any(|s| s.id == StepId::NODE_JOINED) {
            return Err(bad(NOTHING_TO_JOIN).with_reason("nothing_to_join"));
        }
        let need = need_word(&need);
        let mut facts = vec![self.machine_fact(&machine)];
        if fresh {
            facts.push(json!({"line": "consent-machine-cluster-new", "args": {
                "machine": machine.name, "address": address_line(&machine)}}));
        }
        facts.push(
            json!({"line": "consent-machine-cluster-node-on", "args": {"machine": machine.name}}),
        );
        for s in &steps {
            facts.push(json!({"line": "consent-machine-cluster-later", "args": {
                "title": s.title, "display": s.display}}));
        }
        facts.push(json!({"line": "consent-machine-admin", "args": {"need": need}}));
        let listed: Vec<Value> = steps
            .iter()
            .map(|s| json!({"id": s.id.raw(), "title": s.title, "display": s.display}))
            .collect();
        let mut change = Map::new();
        change.insert("action".into(), json!(CLUSTER_ADD));
        change.insert("args".into(), args.clone());
        change.insert("machine".into(), json!(machine.name));
        change.insert("late".into(), json!(true));
        change.insert("fresh".into(), json!(fresh));
        change.insert("steps".into(), json!(listed));
        change.insert("admin".into(), json!(need));
        if need == "password" {
            if let Some(entry) = machine.admin_secret() {
                change.insert("adminEntry".into(), json!(entry));
            }
        }
        change.insert(
            "apply".into(),
            json!({"op": ops::MACHINES_APPLY, "args": {}}),
        );
        Ok(Plan {
            action: CLUSTER_ADD,
            target: format!("{CLUSTER_ADD}:{}", machine.name),
            change: Value::Object(change),
            facts: json!(facts),
        })
    }
}

impl MachineAsks {
    pub(super) fn enroll(&self, row: &Consent, mine: &str) -> Result<Machine, ApiError> {
        let m = &self.machines;
        let args = &row.change["args"];
        let name = if row.change["fresh"] == json!(true) {
            let mut machine = m.added_machine(args, mine)?;
            machine.node = Some(NodeSettings::default());
            let name = machine.name.clone();
            m.commit(|list| {
                if list.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
                    return Err(forbidden("That name is taken now.", "stale"));
                }
                list.push(machine);
                Ok(true)
            })?;
            name
        } else {
            let name = row.change["machine"].as_str().unwrap_or_default();
            let found = m.owned(name, mine, never)?;
            m.commit(|list| {
                let Some(x) = list.iter_mut().find(|x| x.name == found.name) else {
                    return Err(forbidden("That machine is gone.", "stale"));
                };
                if x.node.is_some() {
                    return Ok(false);
                }
                x.node = Some(NodeSettings::default());
                Ok(true)
            })?;
            found.name
        };
        let machine = m.owned(&name, mine, never)?;
        m.engine
            .refresh_cheap(Some(std::slice::from_ref(&machine.name)));
        Ok(machine)
    }

    pub(super) fn late_fits(row: &Consent, shown: &ShownPlan, need: &str) -> Result<(), ApiError> {
        let planned: Vec<&str> = row.change["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["id"].as_str())
            .collect();
        let outside = shown.steps.iter().any(|s| !planned.contains(&s.id.raw()));
        let asked = row.change["admin"].as_str().unwrap_or("refused");
        if outside || rank(need) > rank(asked) {
            return Err(forbidden("The steps changed since the request.", "stale"));
        }
        Ok(())
    }

    pub(super) fn health_of(&self, machine: &str) -> Value {
        let not_yet =
            || json!({"member": false, "line": format!("{machine} is not a member yet.")});
        let Some(node) = self.machines.members.node_of(machine) else {
            return not_yet();
        };
        let status = self.machines.members.status();
        let found = status["members"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["id"].as_str() == Some(node.as_str()) && x["state"] != json!("removed"));
        let Some(member) = found else {
            return not_yet();
        };
        let online = member["online"] == json!(true);
        let version = member["versions"]["notchling"].as_str();
        let line = format!(
            "{machine}: {}, version {}.",
            if online { "reachable" } else { "not reachable" },
            version.unwrap_or("unknown")
        );
        json!({"member": true, "reachable": online, "version": version,
            "state": member["state"], "line": line})
    }
}
