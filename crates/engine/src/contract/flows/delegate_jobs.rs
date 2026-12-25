use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::contract::subagents::{ClaudeProjects, Roots, SessionRef};
use crate::contract::Tool;
use crate::delegate::addresses;
use crate::delegate::record::{self, Delegation, End, State};
use crate::delegate::record_cache;
use crate::tools::agy::elsewhere;
use crate::tools::codex::list::find_rollout;
use crate::transcript::locate::{find_transcript, predecessor};
use crate::transcript::model::Timestamp;
use crate::transcript::subagents::{Origin, Status, Subagent};

pub const MAX_BACK: usize = 4;
pub const MISS_RETRY: Timestamp = 30.0;
const CACHE_LIMIT: usize = 5_000;

type Key = (PathBuf, String, String);

enum Seen {
    Hit(String),
    Waiting,
    Unknown,
}

#[derive(Default)]
pub struct TranscriptCache {
    hits: HashMap<Key, String>,
    misses: HashMap<Key, Timestamp>,
}

impl TranscriptCache {
    fn seen(&self, key: &Key, now: Timestamp) -> Seen {
        if let Some(hit) = self.hits.get(key) {
            return Seen::Hit(hit.clone());
        }
        let waiting = self
            .misses
            .get(key)
            .is_some_and(|at| (0.0..MISS_RETRY).contains(&(now - at)));
        if waiting {
            Seen::Waiting
        } else {
            Seen::Unknown
        }
    }

    fn record(&mut self, key: Key, found: Option<&String>, now: Timestamp) {
        match found {
            Some(found) => {
                self.misses.remove(&key);
                if self.hits.len() >= CACHE_LIMIT {
                    self.hits.clear();
                }
                self.hits.insert(key, found.clone());
            }
            None => {
                self.hits.remove(&key);
                if self.misses.len() >= CACHE_LIMIT {
                    self.misses.clear();
                }
                self.misses.insert(key, now);
            }
        }
    }
}

fn locked(cache: &Mutex<TranscriptCache>) -> std::sync::MutexGuard<'_, TranscriptCache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn lookup(
    cache: &Mutex<TranscriptCache>,
    projects: &Path,
    session: &str,
    cwd: &str,
    now: Timestamp,
) -> Option<String> {
    let key = (projects.to_path_buf(), session.to_owned(), cwd.to_owned());
    let seen = locked(cache).seen(&key, now);
    match seen {
        Seen::Hit(hit) if Path::new(&hit).is_file() => return Some(hit),
        Seen::Waiting => return None,
        Seen::Hit(_) | Seen::Unknown => {}
    }
    let found = find_transcript(&projects.to_string_lossy(), session, cwd);
    locked(cache).record(key, found.as_ref(), now);
    found
}

fn shared_cache() -> &'static Mutex<TranscriptCache> {
    static CACHE: OnceLock<Mutex<TranscriptCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TranscriptCache::default()))
}

pub fn claude_transcript(
    cache: &Mutex<TranscriptCache>,
    record: &Delegation,
    session: &str,
    roots: &Roots,
    now: Timestamp,
) -> Option<String> {
    let account = record.account.as_deref().filter(|a| !a.is_empty());
    let mine: Vec<&ClaudeProjects> = roots
        .claude_projects
        .iter()
        .filter(|p| account.is_some_and(|a| p.is_for(a)))
        .collect();
    let searched = if mine.is_empty() {
        roots.claude_projects.iter().collect()
    } else {
        mine
    };
    searched
        .into_iter()
        .find_map(|p| lookup(cache, &p.dir, session, &record.parent_cwd, now))
}

fn codex_rollout(
    cache: &Mutex<TranscriptCache>,
    (session, ended): (&str, bool),
    sessions: &Path,
    now: Timestamp,
) -> Option<String> {
    let key = (sessions.to_path_buf(), session.to_owned(), String::new());
    if ended && matches!(locked(cache).seen(&key, now), Seen::Waiting) {
        return None;
    }
    let found = find_rollout(sessions, session).map(|p| p.to_string_lossy().into_owned());
    if ended && found.is_none() {
        locked(cache).record(key, None, now);
    }
    found
}

fn claude_title(account: Option<&str>) -> String {
    match account.filter(|a| !a.is_empty()) {
        Some(account) => crate::words::chat::delegated_claude(account),
        None => crate::words::chat::delegated_claude_bare().to_owned(),
    }
}

pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(record::FOLDER)
}

pub fn read_folder(dir: &Path) -> Arc<Vec<Delegation>> {
    let records = record_cache::read_shared(dir);
    match dir.parent() {
        Some(data_dir) => addresses::in_full(data_dir, records),
        None => records,
    }
}

pub fn read(data_dir: &Path) -> Arc<Vec<Delegation>> {
    read_folder(&folder(data_dir))
}

pub fn hidden(records: &[Delegation]) -> HashSet<String> {
    record::hidden_rows(records).into_iter().collect()
}

pub fn hidden_in(data_dir: &Path) -> HashSet<String> {
    let mut rows = hidden(&record_cache::read_shared(&folder(data_dir)));
    rows.extend(record::dropped_rows(&folder(data_dir)));
    rows
}

pub fn parent_ids(path: &str, name: &str) -> Vec<String> {
    let stem = |p: &str| {
        Path::new(p)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
    };
    let mut ids: Vec<String> = stem(path).into_iter().collect();
    let mut current = path.to_string();
    for _ in 0..MAX_BACK {
        let Some(before) = predecessor(&current, name) else {
            break;
        };
        ids.extend(stem(&before));
        current = before;
    }
    ids
}

pub fn parents_of(parent: &SessionRef) -> Vec<String> {
    match (&parent.transcript, parent.tool) {
        (Some(path), Tool::Claude) if parent.id == parent.session => {
            parent_ids(&path.to_string_lossy(), &parent.name)
        }
        _ => vec![parent.own_id().to_owned()],
    }
}

pub struct Jobs<'a> {
    folded: Vec<Cow<'a, Delegation>>,
    under: HashMap<String, Vec<usize>>,
}

#[cfg(test)]
thread_local! {
    pub static LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Jobs<'a> {
    pub fn of(records: &'a [Delegation]) -> Jobs<'a> {
        #[cfg(test)]
        LISTED.with(|listed| listed.set(listed.get() + 1));
        let folded = record::fold_followups(records);
        let mut under: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, job) in folded.iter().enumerate() {
            match under.get_mut(&job.parent_session) {
                Some(jobs) => jobs.push(i),
                None => {
                    under.insert(job.parent_session.clone(), vec![i]);
                }
            }
        }
        Jobs { folded, under }
    }

    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    pub fn under(&self, parents: &[String]) -> Vec<&Delegation> {
        let mut found: Vec<usize> = parents
            .iter()
            .filter_map(|parent| self.under.get(parent))
            .flatten()
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|i| &*self.folded[i]).collect()
    }
}

pub fn subagents(
    jobs: &Jobs<'_>,
    parent: &SessionRef,
    roots: &Roots,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<Subagent> {
    if jobs.is_empty() {
        return Vec::new();
    }
    select(jobs, &parents_of(parent), parent, roots, now, alive)
}

pub fn select(
    jobs: &Jobs<'_>,
    parents: &[String],
    parent: &SessionRef,
    roots: &Roots,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<Subagent> {
    jobs.under(parents)
        .into_iter()
        .map(|job| subagent(job, parent, roots, now, alive))
        .collect()
}

pub fn subagent(
    record: &Delegation,
    parent: &SessionRef,
    roots: &Roots,
    now: Timestamp,
    alive: &dyn Fn(u32) -> bool,
) -> Subagent {
    let (tool, title) = match record.tool.as_str() {
        "agy" => (Tool::Antigravity, "Antigravity CLI".to_owned()),
        "claude" => (Tool::Claude, claude_title(record.shown_account())),
        _ => (Tool::Codex, "Codex".to_owned()),
    };
    let state = record.state(now, alive);
    let over = matches!(state, State::Ended(_));
    let path = record
        .session
        .as_deref()
        .and_then(|session| match tool {
            Tool::Antigravity => {
                let log = elsewhere::log_path(&roots.antigravity, session);
                log.is_file().then_some(log.to_string_lossy().into_owned())
            }
            Tool::Claude => claude_transcript(shared_cache(), record, session, roots, now),
            _ => codex_rollout(shared_cache(), (session, over), &roots.codex_sessions, now),
        })
        .unwrap_or_default();
    let status = match state {
        State::Running => Status::Running,
        State::Ended(End::Ok) if record.needs_checks => Status::NeedsChecks,
        State::Ended(End::Ok) => Status::Completed,
        State::Ended(End::Failed) => Status::Failed,
        State::Ended(End::Stopped) => Status::Stopped,
    };
    Subagent {
        id: format!("job:{}", record.id()),
        path,
        description: record.description.clone(),
        agent_type: title,
        model: record.model.clone(),
        effort: record.effort.clone(),
        background: false,
        tool_use_id: None,
        started: record.started,
        updated: record.ended.unwrap_or(now),
        status,
        origin: Origin::delegated(tool),
        session: parent.session.clone(),
        parent: parent.id.clone(),
        depth: 1,
    }
}

#[cfg(test)]
#[path = "delegate_jobs_tests.rs"]
mod tests;
