use std::path::{Path, PathBuf};
use std::sync::Arc;

use notchling_engine::contract::flows::delegate_jobs;
use notchling_engine::contract::subagents::{Roots, SessionRef};
use notchling_engine::contract::Tool;
use notchling_engine::delegate::record::Delegation;
use notchling_engine::transcript::model::Timestamp;
use notchling_engine::transcript::subagents::Subagent;
use notchling_locale as t;

pub use notchling_engine::contract::flows::delegate_jobs::{folder, hidden, parent_ids, read};

pub struct Places<'a> {
    pub codex_sessions: &'a Path,
    pub antigravity: &'a Path,
    pub claude_projects: &'a [PathBuf],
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

pub fn subagents(
    records: &[Delegation],
    parents: &[String],
    places: &Places<'_>,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<Subagent> {
    let parent = parent_of(parents.first().map_or("", String::as_str));
    let selected: Vec<&Delegation> = records
        .iter()
        .filter(|r| parents.contains(&r.parent_session))
        .collect();
    let roots = roots(places);
    selected
        .into_iter()
        .map(|record| {
            retitled(
                delegate_jobs::subagent(record, &parent, &roots, now, alive),
                record,
            )
        })
        .collect()
}

fn retitled(mut agent: Subagent, record: &Delegation) -> Subagent {
    agent.agent_type = match agent.origin.tool {
        Tool::Antigravity => t::chat::delegated_antigravity().to_owned(),
        Tool::Claude => match record.account.as_deref() {
            Some(account) => t::chat::delegated_claude(account),
            None => t::chat::delegated_claude_bare().to_owned(),
        },
        _ => t::chat::delegated_codex().to_owned(),
    };
    agent
}

pub fn subagent(
    record: &Delegation,
    places: &Places<'_>,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Subagent {
    let parent = parent_of(&record.parent_session);
    retitled(
        delegate_jobs::subagent(record, &parent, &roots(places), now, alive),
        record,
    )
}

#[cfg(test)]
#[path = "delegated_tests.rs"]
mod tests;
