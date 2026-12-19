use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;

use notchling_engine::delegate::record::{self, Delegation, State};
use notchling_engine::sessions::AgentGroup;
use notchling_locale as t;

use super::data::Session;
use super::markers;

pub fn job_parents(
    records: &[Delegation],
    now: f64,
    alive: &dyn Fn(u32) -> bool,
) -> HashSet<String> {
    if records.iter().all(|r| r.ended.is_some()) {
        return HashSet::new();
    }
    record::fold_followups(records)
        .into_iter()
        .filter(|r| matches!(r.state(now, alive), State::Running))
        .map(|r| r.parent_session)
        .filter(|parent| !parent.is_empty())
        .collect()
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
        && session.agent.label != markers::EXITED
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
