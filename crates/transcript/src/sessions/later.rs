use super::agent::{Agent, AgentGroup, AgentTarget};
use super::history::title_of;
use super::jobs::{agent_from_job, agent_from_session, rank, read_jobs, Rank};
use super::lanes::{config_dirs, Roots};
use crate::transcript::continued;
use crate::transcript::locate::find_transcript;
use crate::transcript::util::modified_secs;
use serde_json::Value;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Later {
    pub id: String,
    pub name: String,
}

pub(super) struct Own<'a> {
    pub short_id: &'a str,
    pub ids: &'a [&'a str],
    pub paths: [Option<&'a str>; 2],
}

struct Row {
    job: Option<String>,
    id: String,
    ids: Vec<String>,
    name: String,
    path: Option<String>,
    cwd: String,
    live: bool,
    at_ms: i64,
}

impl Row {
    fn of(agent: Agent) -> Row {
        let stem = agent.transcript_path.as_deref().and_then(stem_of);
        let ids = [Some(agent.id.clone()), agent.resume_session_id, stem];
        Row {
            job: match agent.target {
                AgentTarget::Job(job) => Some(job),
                _ => None,
            },
            id: agent.id,
            ids: ids.into_iter().flatten().collect(),
            name: agent.name,
            path: agent.transcript_path,
            cwd: agent.cwd,
            live: agent.group != AgentGroup::Completed,
            at_ms: agent.since_ms,
        }
    }

    fn past(id: &str, path: String, cwd: &str) -> Row {
        Row {
            job: None,
            id: id.to_string(),
            ids: vec![id.to_string()],
            name: title_of(Path::new(&path)).unwrap_or_else(|| id.to_string()),
            at_ms: modified_secs(&path).map_or(0, |secs| (secs * 1_000.0) as i64),
            path: Some(path),
            cwd: cwd.to_string(),
            live: false,
        }
    }

    fn is(&self, id: &str) -> bool {
        self.ids.iter().any(|own| own == id)
    }
}

pub(super) fn stem_of(path: &str) -> Option<String> {
    let stem = Path::new(path).file_stem()?.to_str()?;
    Some(stem.to_string())
}

fn moved_from(job: &Value) -> Option<&str> {
    job.get("movedFromSessionId")?
        .as_str()
        .filter(|from| !from.is_empty())
}

#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn reads() -> usize {
    READS.with(std::cell::Cell::get)
}

pub(super) struct Links<'a> {
    roots: &'a Roots,
    jobs: BTreeMap<String, (Rank, Value)>,
    rows: RefCell<Vec<Row>>,
}

impl Links<'_> {
    pub(super) fn read(roots: &Roots) -> Links<'_> {
        #[cfg(test)]
        READS.with(|n| n.set(n.get() + 1));
        let mut jobs: BTreeMap<String, (Rank, Value)> = BTreeMap::new();
        for config in config_dirs(roots) {
            for (short_id, job) in read_jobs(&config.dir) {
                let this = rank(&job);
                if jobs.get(&short_id).is_none_or(|(best, _)| this > *best) {
                    jobs.insert(short_id, (this, job));
                }
            }
        }
        Links {
            roots,
            jobs,
            rows: RefCell::default(),
        }
    }

    fn linked(&self, own: &Own) -> bool {
        let another = |to: &String| !own.ids.contains(&to.as_str());
        let mut paths = own.paths.into_iter().flatten();
        paths.any(|path| continued::next(path).as_ref().is_some_and(another))
            || self.jobs.iter().any(|(short_id, (_, job))| {
                short_id != own.short_id
                    && moved_from(job).is_some_and(|from| own.ids.contains(&from))
            })
    }

    pub(super) fn later(&self, own: &Own, sessions: &[Value]) -> Option<Later> {
        if !self.linked(own) {
            return None;
        }
        self.fill(sessions);
        let at = self.job(own.short_id)?;
        self.rows.borrow_mut()[at]
            .ids
            .extend(own.ids.iter().map(|id| id.to_string()));
        let to = self.end_of(at)?;
        let rows = self.rows.borrow();
        Some(Later {
            id: rows[to].id.clone(),
            name: rows[to].name.clone(),
        })
    }

    fn fill(&self, sessions: &[Value]) {
        let mut rows = self.rows.borrow_mut();
        if !rows.is_empty() {
            return;
        }
        let job_of = |session: &Value| session.get("jobId")?.as_str().map(String::from);
        for (short_id, (_, job)) in &self.jobs {
            let live = sessions
                .iter()
                .find(|session| job_of(session).as_ref() == Some(short_id));
            rows.push(Row::of(agent_from_job(job, short_id, live, &modified_secs)));
        }
        let terminals = sessions.iter().filter(|session| job_of(session).is_none());
        rows.extend(
            terminals
                .filter_map(|session| agent_from_session(session, &|_| None))
                .map(Row::of),
        );
    }

    fn job(&self, short_id: &str) -> Option<usize> {
        self.rows
            .borrow()
            .iter()
            .position(|row| row.job.as_deref() == Some(short_id))
    }

    fn end_of(&self, from: usize) -> Option<usize> {
        let mut path = vec![from];
        let mut at = self.next(from)?;
        while !path.contains(&at) {
            path.push(at);
            let live = self.rows.borrow()[at].live;
            match self.next(at).filter(|_| !live) {
                Some(next) => at = next,
                None => return Some(at),
            }
        }
        let start = path.iter().position(|seen| *seen == at)?;
        let rows = self.rows.borrow();
        path.drain(start..)
            .max_by_key(|i| (rows[*i].at_ms, rows[*i].id.clone()))
            .filter(|newest| *newest != from)
    }

    fn next(&self, at: usize) -> Option<usize> {
        let last = self.recorded(at);
        let rows = self.rows.borrow();
        let own = &rows[at];
        let moved = self
            .jobs
            .iter()
            .filter(|(_, (_, job))| moved_from(job).is_some_and(|from| own.is(from)))
            .filter_map(|(short_id, _)| {
                rows.iter()
                    .position(|row| row.job.as_ref() == Some(short_id))
            })
            .filter(|to| *to != at && !own.is(&rows[*to].id));
        moved.chain(last).max_by_key(|to| {
            let row = &rows[*to];
            (
                row.live,
                row.at_ms,
                Some(*to) == last,
                Reverse(row.id.clone()),
            )
        })
    }

    fn recorded(&self, at: usize) -> Option<usize> {
        let (to, cwd) = {
            let rows = self.rows.borrow();
            let to = continued::next(rows[at].path.as_deref()?)?;
            if rows[at].is(&to) {
                return None;
            }
            (to, rows[at].cwd.clone())
        };
        let known = {
            let rows = self.rows.borrow();
            let named = (0..rows.len()).filter(|i| *i != at && rows[*i].is(&to));
            named.max_by_key(|i| (rows[*i].id == to, rows[*i].live, rows[*i].at_ms))
        };
        known.or_else(|| {
            let path = config_dirs(self.roots).iter().find_map(|config| {
                find_transcript(&config.dir.join("projects").to_string_lossy(), &to, &cwd)
            })?;
            let mut rows = self.rows.borrow_mut();
            rows.push(Row::past(&to, path, &cwd));
            Some(rows.len() - 1)
        })
    }
}
