use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use notchling_engine::contract::flows::delegate_jobs::{self, Jobs};
use notchling_engine::contract::subagents::{ClaudeProjects, Roots, SessionRef};
use notchling_engine::contract::Tool;
use notchling_engine::delegate::record::Delegation;
use notchling_engine::transcript::model::Timestamp;
use notchling_engine::transcript::subagents::Subagent;
use notchling_locale as t;

use crate::cluster::model::ClusterModel;
use notchling_engine::delegate::record::fold_followups;

pub use notchling_engine::contract::flows::delegate_jobs::{
    folder, hidden, hidden_in, parent_ids, read,
};

pub struct Places<'a> {
    pub codex_sessions: &'a Path,
    pub antigravity: &'a Path,
    pub claude_projects: &'a [ClaudeProjects],
}

fn roots(places: &Places<'_>) -> Roots {
    Roots {
        codex_sessions: places.codex_sessions.to_path_buf(),
        antigravity: places.antigravity.to_path_buf(),
        claude_projects: places.claude_projects.to_vec(),
        ..Roots::default()
    }
}

fn parent_of(session: &str) -> SessionRef {
    SessionRef {
        id: session.to_owned(),
        tool: Tool::Claude,
        transcript: None,
        name: String::new(),
        finished: Arc::default(),
        session: session.to_owned(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machines {
    pub local: Option<String>,
    pub count: usize,
}

impl Machines {
    pub fn of(model: &ClusterModel) -> Machines {
        let live: Vec<_> = model
            .rows()
            .into_iter()
            .filter(|r| r.active && !r.removed && !r.pending)
            .collect();
        Machines {
            local: live.iter().find(|r| r.me).map(|r| r.name.clone()),
            count: live.len(),
        }
    }

    fn label(&self, record: &Delegation) -> Option<String> {
        match record.machine.as_deref().filter(|m| !m.is_empty()) {
            Some(machine) => Some(machine.to_owned()),
            None if self.count > 1 => self.local.clone().filter(|m| !m.is_empty()),
            None => None,
        }
    }
}

pub fn machine_labels(records: &[Delegation], machines: &Machines) -> HashMap<String, Placed> {
    fold_followups(records)
        .iter()
        .filter_map(|r| {
            let machine = machines.label(r)?;
            let account = r.account.clone().filter(|a| !a.is_empty());
            Some((format!("job:{}", r.id()), Placed { machine, account }))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub machine: String,
    pub account: Option<String>,
}

pub fn subagents(
    records: &[Delegation],
    parents: &[String],
    places: &Places<'_>,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<Subagent> {
    let parent = parent_of(parents.first().map_or("", String::as_str));
    let jobs = Jobs::of(records);
    delegate_jobs::select(&jobs, parents, &parent, &roots(places), now, alive)
        .into_iter()
        .map(retitled)
        .collect()
}

fn retitled(mut agent: Subagent) -> Subagent {
    match agent.origin.tool {
        Tool::Antigravity => agent.agent_type = t::chat::delegated_antigravity().to_owned(),
        Tool::Claude => {}
        _ => agent.agent_type = t::chat::delegated_codex().to_owned(),
    }
    agent
}

pub fn subagent(
    record: &Delegation,
    places: &Places<'_>,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Subagent {
    let parent = parent_of(&record.parent_session);
    retitled(delegate_jobs::subagent(
        record,
        &parent,
        &roots(places),
        now,
        alive,
    ))
}

#[cfg(test)]
#[path = "delegated_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "delegated_machine_tests.rs"]
mod machine_tests;
