use super::agent::{Agent, AgentGroup};
use super::exited_store::{ExitedStore, Row};
use super::fresh::{session_runs, Process};
use super::jobs::{agent_from_job, agent_from_session, rank, read_jobs, read_sessions, Rank};
use super::lanes::{config_dirs, Roots};
use super::own_runs::is_own_run;
use crate::settings::KeepFinished;
use crate::transcript::continued;
use crate::transcript::util::modified_secs;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct Probes<'a> {
    pub is_alive: &'a dyn Fn(u32) -> bool,
    pub host_app: &'a dyn Fn(u32) -> Option<String>,
}

impl Probes<'static> {
    pub fn from_proc() -> Self {
        Probes {
            is_alive: &pid_alive,
            host_app: &no_host,
        }
    }
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    // SAFETY: signal 0 delivers nothing; `kill` only checks that the process exists.
    unsafe {
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

#[cfg(not(unix))]
fn pid_alive(_: u32) -> bool {
    true
}

fn no_host(_: u32) -> Option<String> {
    None
}

pub struct Monitor {
    pub completed_window_ms: i64,
    last_live: HashMap<String, Agent>,
    exited: HashMap<String, Agent>,
    lane_of_session: HashMap<String, String>,
    own_working: usize,
    store: Option<ExitedStore>,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor {
            completed_window_ms: KeepFinished::default().window_ms(),
            last_live: HashMap::new(),
            exited: HashMap::new(),
            lane_of_session: HashMap::new(),
            own_working: 0,
            store: None,
        }
    }
}

impl Monitor {
    pub fn own_working(&self) -> usize {
        self.own_working
    }
    pub fn with_exited_store(mut self, store: ExitedStore) -> Monitor {
        for agent in store.load().into_iter().filter(|a| !is_own_run(&a.cwd)) {
            self.exited.insert(agent.id.clone(), agent);
        }
        self.store = Some(store);
        self
    }

    fn exited_ids(&self) -> HashSet<String> {
        self.exited.keys().cloned().collect()
    }

    pub fn poll(&mut self, roots: &Roots, probes: &Probes, now_ms: i64) -> Vec<Agent> {
        let process = |pid: u32| {
            if (probes.is_alive)(pid) {
                Process::Ours {
                    started_ms: None,
                    ticks: None,
                }
            } else {
                Process::Gone
            }
        };
        self.poll_with_process(roots, probes, &process, now_ms)
    }

    pub fn poll_with_process(
        &mut self,
        roots: &Roots,
        probes: &Probes,
        process: &dyn Fn(u32) -> Process,
        now_ms: i64,
    ) -> Vec<Agent> {
        let alive = |dir: &Path| read_sessions(dir, probes.is_alive);
        self.poll_sessions_with(roots, &alive, probes.host_app, process, now_ms)
    }

    pub(crate) fn poll_sessions(
        &mut self,
        roots: &Roots,
        sessions_in: &dyn Fn(&Path) -> Vec<Value>,
        host_app: &dyn Fn(u32) -> Option<String>,
        now_ms: i64,
    ) -> Vec<Agent> {
        let process = |_: u32| Process::Ours {
            started_ms: None,
            ticks: None,
        };
        self.poll_sessions_with(roots, sessions_in, host_app, &process, now_ms)
    }

    pub(crate) fn poll_sessions_with(
        &mut self,
        roots: &Roots,
        sessions_in: &dyn Fn(&Path) -> Vec<Value>,
        host_app: &dyn Fn(u32) -> Option<String>,
        process: &dyn Fn(u32) -> Process,
        now_ms: i64,
    ) -> Vec<Agent> {
        let mut result: Vec<Agent> = Vec::new();
        let mut live: HashMap<String, Agent> = HashMap::new();
        let mut lanes: HashMap<String, String> = HashMap::new();
        let mut main_ids: Vec<String> = Vec::new();
        let mut job_rank: HashMap<String, Rank> = HashMap::new();
        let exited_before = self.store.as_ref().map(|_| self.exited_ids());
        let mut claimed: HashSet<String> = HashSet::new();
        let mut job_ended: HashSet<String> = HashSet::new();
        let mut moved: Vec<(String, String)> = Vec::new();
        let mut own_working = 0;

        for config in config_dirs(roots) {
            let lane_path = config.lane.as_ref().map(|l| l.path.clone());
            let sessions = sessions_in(&config.dir);
            let jobs = read_jobs(&config.dir);

            let mut session_by_job: HashMap<String, &Value> = HashMap::new();
            let mut parked_jobs: HashSet<&str> = HashSet::new();
            for s in &sessions {
                if let Some(job_id) = s.get("jobId").and_then(Value::as_str) {
                    session_by_job.insert(job_id.to_string(), s);
                }
                if let Some(job_id) = s.get("parkedJobId").and_then(Value::as_str) {
                    parked_jobs.insert(job_id);
                }
            }

            for (short_id, job) in &jobs {
                let live_session = session_by_job.get(short_id).copied();
                let mut agent = agent_from_job(job, short_id, live_session, &modified_secs);
                agent.config_dir = lane_path.clone();
                if let Some(from) = job
                    .get("movedFromSessionId")
                    .and_then(Value::as_str)
                    .filter(|from| !from.is_empty() && *from != agent.id)
                {
                    moved.push((from.to_string(), agent.id.clone()));
                }
                let this = rank(job);
                if let Some(index) = result.iter().position(|a| a.id == agent.id) {
                    match job_rank.get(&agent.id) {
                        Some(best) if this > *best => result[index] = agent.clone(),
                        _ => continue,
                    }
                } else {
                    result.push(agent.clone());
                }
                job_rank.insert(agent.id.clone(), this);
                let ended = matches!(
                    job.get("state").and_then(Value::as_str),
                    Some("stopped" | "done")
                ) && !session_by_job.contains_key(short_id)
                    && !parked_jobs.contains(short_id.as_str());
                if ended {
                    job_ended.insert(agent.id.clone());
                } else {
                    job_ended.remove(&agent.id);
                }
                match &lane_path {
                    Some(path) => {
                        lanes.insert(agent.id.clone(), path.clone());
                    }
                    None => {
                        lanes.remove(&agent.id);
                        main_ids.push(agent.id.clone());
                    }
                }
            }

            for s in &sessions {
                let job_id = s.get("jobId").and_then(Value::as_str);
                let parked = s.get("parkedJobId").and_then(Value::as_str);
                if job_id.is_some_and(|id| jobs.contains_key(id))
                    || parked.is_some_and(|id| jobs.contains_key(id))
                {
                    if let Some(id) = s.get("sessionId").and_then(Value::as_str) {
                        claimed.insert(id.to_string());
                    }
                    continue;
                }
                let Some(mut agent) = agent_from_session(s, host_app) else {
                    continue;
                };
                if is_own_run(&agent.cwd) {
                    if agent.group == AgentGroup::Working && session_runs(s, process) {
                        own_working += 1;
                    }
                    continue;
                }
                agent.config_dir = lane_path.clone();
                self.exited.remove(&agent.id);
                if let Some(path) = &lane_path {
                    lanes.insert(agent.id.clone(), path.clone());
                }
                live.insert(agent.id.clone(), agent);
            }
        }

        self.lane_of_session.extend(lanes.clone());
        for id in main_ids {
            if !lanes.contains_key(&id) {
                self.lane_of_session.remove(&id);
            }
        }

        let cutoff = now_ms - self.completed_window_ms;
        for agent in &result {
            if agent.group == AgentGroup::Completed && agent.since_ms <= cutoff {
                continue;
            }
            claimed.insert(agent.id.clone());
            if !job_ended.contains(&agent.id) {
                if let Some(resumed) = &agent.resume_session_id {
                    claimed.insert(resumed.clone());
                }
            }
        }
        self.exited.retain(|id, _| !claimed.contains(id));
        for (id, old) in &self.last_live {
            if live.contains_key(id) || claimed.contains(id) {
                continue;
            }
            self.exited.insert(id.clone(), Row::of(old, now_ms).agent());
        }
        self.exited.retain(|_, agent| agent.since_ms > cutoff);
        if let (Some(store), Some(before)) = (&self.store, exited_before) {
            if before != self.exited_ids() {
                let kept: Vec<Agent> = self.exited.values().cloned().collect();
                store.save(&kept);
            }
        }
        self.last_live = live.clone();
        self.own_working = own_working;

        result.extend(live.into_values());
        result.extend(self.exited.values().cloned());

        result.retain(|a| a.group != AgentGroup::Completed || a.since_ms > cutoff);
        mark_continued(&mut result, &moved);
        result.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then(b.since_ms.cmp(&a.since_ms))
                .then(a.id.cmp(&b.id))
        });
        result
    }

    pub fn config_dir_for_session(&self, id: &str) -> Option<String> {
        self.lane_of_session.get(id).cloned()
    }
}

fn is_session(agent: &Agent, id: &str) -> bool {
    agent.id == id || agent.resume_session_id.as_deref() == Some(id)
}

fn same_conversation(a: &Agent, b: &Agent) -> bool {
    is_session(b, &a.id)
        || a.resume_session_id
            .as_deref()
            .is_some_and(|resumed| is_session(b, resumed))
}

fn target_of(rows: &[Agent], old: usize, moved: &[(String, String)]) -> Option<usize> {
    let valid = |new: &usize| !same_conversation(&rows[old], &rows[*new]);
    let last = rows[old]
        .transcript_path
        .as_deref()
        .and_then(continued::next)
        .and_then(|to| rows.iter().position(|a| is_session(a, &to)))
        .filter(valid);
    let mut named: Vec<usize> = moved
        .iter()
        .filter(|(from, _)| is_session(&rows[old], from))
        .filter_map(|(_, to)| rows.iter().position(|a| a.id == *to))
        .filter(valid)
        .collect();
    named.extend(last);
    named.into_iter().max_by_key(|i| {
        (
            rows[*i].group != AgentGroup::Completed,
            rows[*i].since_ms,
            Some(*i) == last,
            std::cmp::Reverse(rows[*i].id.clone()),
        )
    })
}

fn leads_back(links: &[Option<usize>], from: usize) -> Option<Vec<usize>> {
    let mut path = vec![from];
    let mut at = links[from]?;
    while at != from {
        if path.contains(&at) || path.len() > links.len() {
            return None;
        }
        path.push(at);
        at = links[at]?;
    }
    Some(path)
}

fn mark_continued(rows: &mut [Agent], moved: &[(String, String)]) {
    let mut links: Vec<Option<usize>> = (0..rows.len())
        .map(|old| {
            if rows[old].group == AgentGroup::Completed {
                target_of(rows, old, moved)
            } else {
                None
            }
        })
        .collect();
    for start in 0..rows.len() {
        while let Some(cycle) = leads_back(&links, start) {
            let newest = cycle
                .into_iter()
                .max_by(|a, b| {
                    (rows[*a].since_ms, &rows[*a].id).cmp(&(rows[*b].since_ms, &rows[*b].id))
                })
                .unwrap_or(start);
            links[newest] = None;
        }
    }
    for (old, new) in links.iter().enumerate() {
        if let Some(new) = new {
            rows[old].detail = Some(crate::words::chat::continued_in(&rows[*new].name));
        }
    }
}
