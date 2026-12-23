use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use notchling_engine::contract::subagents::Roots as SubagentRoots;
use notchling_engine::delegate::record::{self, Delegation, State};
use notchling_engine::sessions::AgentGroup;
use notchling_locale as t;

use super::data::Session;
use super::markers;

pub const QUIET_CUTOFF_SECS: f64 = 30.0 * 60.0;

pub fn job_parents(
    records: &[Delegation],
    now: f64,
    alive: &dyn Fn(u32) -> bool,
    changed: &dyn Fn(&Delegation) -> Option<f64>,
) -> HashSet<String> {
    if records.iter().all(|r| r.ended.is_some()) {
        return HashSet::new();
    }
    record::fold_followups(records)
        .into_iter()
        .filter(|r| matches!(r.state(now, alive), State::Running))
        .filter(|r| {
            let last = changed(r).map_or(r.began(), |t| t.max(r.began()));
            now - last <= QUIET_CUTOFF_SECS
        })
        .map(|r| r.parent_session.clone())
        .filter(|parent| !parent.is_empty())
        .collect()
}

pub fn last_changed(
    record: &Delegation,
    roots: &SubagentRoots,
    now: f64,
    alive: &dyn Fn(u32) -> bool,
) -> Option<f64> {
    let places = super::delegated::Places {
        codex_sessions: &roots.codex_sessions,
        antigravity: &roots.antigravity,
        claude_projects: &roots.claude_projects,
    };
    let output = super::delegated::subagent(record, &places, now, alive).path;
    [
        roots.delegations.join(record.file_name()),
        PathBuf::from(output),
    ]
    .iter()
    .filter(|p| !p.as_os_str().is_empty())
    .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
    .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
    .map(|d| d.as_secs_f64())
    .reduce(f64::max)
}

fn started_jobs(session: &Session, parents: &HashSet<String>) -> bool {
    if parents.is_empty() {
        return false;
    }
    let stem = session
        .transcript
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str());
    session
        .agent
        .session_id()
        .is_some_and(|id| parents.contains(&id))
        || stem.is_some_and(|s| parents.contains(s))
        || super::sidebar::copyable_id(&session.agent.id).is_some_and(|id| parents.contains(id))
}

pub fn busy(
    sessions: &[Session],
    parents: &HashSet<String>,
    selected: Option<&str>,
    selected_running: bool,
) -> HashSet<String> {
    sessions
        .iter()
        .filter(|s| {
            (selected_running && selected == Some(s.agent.id.as_str())) || started_jobs(s, parents)
        })
        .map(|s| s.agent.id.clone())
        .collect()
}

fn lifts(session: &Session, busy: &HashSet<String>) -> bool {
    session.agent.group == AgentGroup::Completed
        && !markers::ENDED_LABELS
            .iter()
            .any(|l| session.agent.label.eq_ignore_ascii_case(l))
        && busy.contains(&session.agent.id)
}

pub fn lifted<'a>(sessions: &'a [Session], busy: &HashSet<String>) -> Cow<'a, [Session]> {
    if !sessions.iter().any(|s| lifts(s, busy)) {
        return Cow::Borrowed(sessions);
    }
    Cow::Owned(
        sessions
            .iter()
            .map(|s| {
                let mut s = s.clone();
                if lifts(&s, busy) {
                    s.agent.group = AgentGroup::Working;
                    s.agent.label = t::chat::background_running().to_owned();
                    s.agent.detail = None;
                }
                s
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "sidebar_running_tests.rs"]
mod tests;
