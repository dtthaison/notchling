use crate::caller_session::{find_session_where, is_claude_binary, SessionHit, LINEAGE_DEPTH};
use crate::late_emit::LateSalt;
use crate::vault_caller::Processes;
use notchling_agent::cli as agent_args;
use notchling_engine::ask::delegate_tool;
use notchling_engine::ask::evidence::{command_hash, output_hash};
use notchling_engine::control::session::home_of;
use notchling_engine::organizations::Organizations;
use notchling_engine::sessions::Roots;
use notchling_engine::tools::notchling_agent::{lease, list as agent_list};
use notchling_engine::transcript::agent as agent_transcript;
use notchling_events::kinds::choices::AgentTool;
use notchling_local_api::AgentIdentity;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

mod codex;

const ROOT_DEPTH: usize = 4096;
const UNROOTED: &str = "unrooted";

type LaunchRows = HashMap<(u32, u64), (AgentTool, String, Option<String>)>;

#[derive(Clone, Default)]
pub struct Launches {
    rows: Arc<Mutex<LaunchRows>>,
}

struct Launched {
    pid: u32,
    tool: AgentTool,
    session: String,
    folder: Option<String>,
}

impl Launches {
    pub fn register(
        &self,
        pid: u32,
        started: u64,
        tool: AgentTool,
        session: &str,
        folder: Option<&str>,
    ) {
        let folder = folder.filter(|f| !f.is_empty()).map(str::to_owned);
        self.rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((pid, started), (tool, session.to_string(), folder));
    }

    pub fn forget(&self, pid: u32, started: u64) {
        self.rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(pid, started));
    }

    pub(crate) fn find(&self, pid: u32, started: Option<u64>) -> Option<(AgentTool, String)> {
        self.record(pid, started)
            .map(|(tool, session, _)| (tool, session))
    }

    pub(crate) fn record(
        &self,
        pid: u32,
        started: Option<u64>,
    ) -> Option<(AgentTool, String, Option<String>)> {
        let rows = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        rows.get(&(pid, started?)).cloned()
    }
}

pub struct Identifier {
    roots: Roots,
    procs: Arc<dyn Processes>,
    home: PathBuf,
    sessions: Arc<Mutex<Value>>,
    organizations: Option<Organizations>,
    salt: LateSalt,
    launches: Launches,
    own_exe: PathBuf,
    agent_home: Option<PathBuf>,
    codex_home: Option<PathBuf>,
}

struct AgentRun {
    pid: u32,
    session: String,
    folder: Option<String>,
}

impl Identifier {
    pub fn new(
        roots: Roots,
        procs: Arc<dyn Processes>,
        sessions: Arc<Mutex<Value>>,
        salt: LateSalt,
        launches: Launches,
    ) -> Identifier {
        let home = PathBuf::from(home_of(&roots));
        Identifier {
            roots,
            procs,
            home,
            sessions,
            organizations: None,
            salt,
            launches,
            own_exe: std::env::current_exe().unwrap_or_default(),
            agent_home: None,
            codex_home: None,
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn with_organizations(mut self, organizations: Organizations) -> Identifier {
        self.organizations = Some(organizations);
        self
    }

    pub fn with_agent_home(mut self, home: PathBuf) -> Identifier {
        self.agent_home = Some(home);
        self
    }

    pub fn with_codex_home(mut self, home: PathBuf) -> Identifier {
        self.codex_home = Some(home);
        self
    }

    pub fn with_own_exe(mut self, exe: PathBuf) -> Identifier {
        self.own_exe = exe;
        self
    }

    pub fn identify(&self, pid: u32) -> AgentIdentity {
        let chain = self.chain(pid);
        let hit = find_session_where(&self.roots, &|p| self.procs.parent(p), pid, &|p| {
            is_claude_binary(self.procs.as_ref(), p, &self.home)
        });
        let mut who = AgentIdentity::shell();
        who.root = self.root_of(pid);
        let agent = self.notchling_agent(&chain).filter(|run| {
            hit.as_ref().is_none_or(|h| {
                let at = |pid: u32| chain.iter().position(|p| *p == pid).unwrap_or(usize::MAX);
                at(run.pid) < at(h.claude_pid)
            })
        });
        let hit = hit.filter(|_| agent.is_none());
        let launched = self.launched(&chain);
        let delegated = self.delegated(&chain);
        let codex = self
            .codex_thread(&chain, hit.as_ref().map(|h| h.claude_pid))
            .filter(|_| launched.is_none() && delegated.is_none() && agent.is_none());
        let hit = hit.filter(|_| codex.is_none());
        if let Some(run) = &codex {
            who.tool = AgentTool::Codex;
            who.session = Some(run.session.clone());
            who.verified = true;
            who.folder = run.folder.clone();
        }
        match (launched, delegated, hit, agent) {
            (Some(launch), delegated, _, _) => {
                who.tool = delegated.unwrap_or(launch.tool);
                who.session = Some(launch.session);
                who.verified = true;
                who.folder = launch.folder.or_else(|| self.live_folder(launch.pid));
            }
            (None, delegated, _, Some(run)) => {
                who.tool = delegated.unwrap_or(AgentTool::Notchling);
                who.session = Some(format!("{}{}", agent_list::ROW_PREFIX, run.session));
                who.verified = true;
                who.folder = run.folder.or_else(|| self.live_folder(run.pid));
            }
            (None, Some(tool), hit, None) => {
                who.tool = tool;
                who.verified = hit.is_some();
                who.folder = hit.as_ref().and_then(|h| self.folder_of(h));
                who.session = hit.map(|h| h.session_id);
            }
            (None, None, Some(hit), None) => {
                who.tool = AgentTool::Claude;
                who.folder = self.folder_of(&hit);
                who.session = Some(hit.session_id);
                who.verified = true;
            }
            (None, None, None, None) if codex.is_some() => {}
            (None, None, None, None) => who.tool = self.tool_by_name(&chain),
        }
        if who.verified {
            who.organization = self.organization_of(who.folder.as_deref());
        }
        let salt = self.salt.get().map(|s| s.0);
        if let Some(salt) = salt {
            who.cmd_hash = self
                .procs
                .argv(pid)
                .and_then(|argv| command_hash(&salt, &argv));
            who.out_hash = self
                .procs
                .stdout_path(pid)
                .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.is_file()))
                .map(|path| output_hash(&salt, &path));
        }
        who
    }

    pub fn owner_pid(&self, pid: u32, session: &str) -> Option<u32> {
        let launched = self.chain(pid).into_iter().find(|p| {
            self.launches
                .find(*p, self.procs.start_time(*p))
                .is_some_and(|(_, launched)| launched == session)
        });
        let codex = || {
            self.codex_thread(&self.chain(pid), None)
                .filter(|run| run.session == session)
                .map(|run| run.pid)
        };
        launched.or_else(codex).or_else(|| {
            find_session_where(&self.roots, &|p| self.procs.parent(p), pid, &|p| {
                is_claude_binary(self.procs.as_ref(), p, &self.home)
            })
            .filter(|hit| hit.session_id == session)
            .map(|hit| hit.claude_pid)
        })
    }

    fn chain(&self, pid: u32) -> Vec<u32> {
        lineage(self.procs.as_ref(), pid)
    }

    fn root_of(&self, pid: u32) -> Option<String> {
        let unrooted = || Some(UNROOTED.to_owned());
        let mut seen = HashSet::from([pid]);
        let mut top = pid;
        let mut hops = 0;
        while let Some(p) = self.procs.parent(top).filter(|p| *p > 1) {
            if hops >= ROOT_DEPTH || !seen.insert(p) {
                return unrooted();
            }
            hops += 1;
            top = p;
        }
        let Some(exe) = self
            .procs
            .exe(top)
            .or_else(|| self.procs.name(top).map(PathBuf::from))
        else {
            return unrooted();
        };
        let exe = self.procs.resolve(&exe).unwrap_or(exe);
        let Some(started) = self.procs.start_time(top) else {
            return unrooted();
        };
        Some(format!("{}:{started}", exe.to_string_lossy()))
    }

    fn launched(&self, chain: &[u32]) -> Option<Launched> {
        chain.iter().find_map(|p| {
            let (tool, session, folder) = self.launches.record(*p, self.procs.start_time(*p))?;
            Some(Launched {
                pid: *p,
                tool,
                session,
                folder,
            })
        })
    }

    fn delegated(&self, chain: &[u32]) -> Option<AgentTool> {
        chain.iter().find_map(|p| {
            let exe = self.procs.exe(*p)?;
            if !self.same_file(&exe, &self.own_exe) {
                return None;
            }
            match delegate_tool(&self.procs.argv(*p)?)? {
                notchling_engine::ask::Asker::Codex => Some(AgentTool::Codex),
                notchling_engine::ask::Asker::Antigravity => Some(AgentTool::Antigravity),
                _ => None,
            }
        })
    }

    fn runs_agent_prompt(&self, pid: u32) -> bool {
        let Some(exe) = self.procs.exe(pid) else {
            return false;
        };
        if !self.same_file(&exe, &self.own_exe) {
            return false;
        }
        let Some(argv) = self.procs.argv(pid) else {
            return false;
        };
        let program = argv
            .first()
            .and_then(|first| Path::new(first).file_name())
            .and_then(|name| name.to_str());
        if program != Some("notchling") || argv.get(1).map(String::as_str) != Some("agent") {
            return false;
        }
        argv.get(2..)
            .and_then(|rest| agent_args::parse(rest).ok())
            .is_some_and(|parsed| {
                matches!(
                    parsed.command,
                    agent_args::Command::Prompt | agent_args::Command::Acp
                )
            })
    }

    fn notchling_agent(&self, chain: &[u32]) -> Option<AgentRun> {
        let home = self.agent_home.as_deref()?;
        chain.iter().find_map(|pid| {
            if !self.runs_agent_prompt(*pid) || self.procs.exited(*pid) {
                return None;
            }
            let start = self.procs.start_time(*pid)?;
            let holder = lease::Holder { pid: *pid, start };
            let session = lease::id_held_by(home, holder)?;
            let path = agent_list::find(home, &session)?;
            let meta = agent_transcript::meta(&path.to_string_lossy())?;
            (meta.id == session).then(|| AgentRun {
                pid: *pid,
                session,
                folder: Some(meta.cwd).filter(|cwd| !cwd.is_empty()),
            })
        })
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        a == b
            || matches!(
                (self.procs.resolve(a), self.procs.resolve(b)),
                (Some(x), Some(y)) if x == y
            )
    }

    fn tool_by_name(&self, chain: &[u32]) -> AgentTool {
        tool_named(self.procs.as_ref(), chain)
    }

    fn folder_of(&self, hit: &SessionHit) -> Option<String> {
        let listed = {
            let list = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
            folder_in(&list, &hit.session_id, hit.job_id.as_deref())
        };
        listed
            .or_else(|| hit.cwd.clone().filter(|_| hit.job_id.is_none()))
            .or_else(|| self.live_folder(hit.claude_pid))
    }

    fn live_folder(&self, pid: u32) -> Option<String> {
        let live = self.procs.cwd(pid)?;
        Some(live.to_string_lossy().into_owned()).filter(|f| !f.is_empty())
    }

    fn organization_of(&self, folder: Option<&str>) -> Option<String> {
        let found = self
            .organizations
            .as_ref()?
            .view()
            .folder_here(Path::new(folder?), &self.home);
        Some(found.organization)
    }
}

fn lineage(procs: &dyn Processes, pid: u32) -> Vec<u32> {
    let mut seen = HashSet::from([pid]);
    let mut chain = vec![pid];
    let mut next = procs.parent(pid);
    while chain.len() <= LINEAGE_DEPTH {
        let Some(p) = next.filter(|p| *p > 1 && seen.insert(*p)) else {
            break;
        };
        chain.push(p);
        next = procs.parent(p);
    }
    chain
}

fn tool_named(procs: &dyn Processes, chain: &[u32]) -> AgentTool {
    for pid in chain.iter().skip(1) {
        let name = procs.name(*pid).unwrap_or_default();
        match name.as_str() {
            "claude" => return AgentTool::Claude,
            "codex" => return AgentTool::Codex,
            "agy" | "antigravity" => return AgentTool::Antigravity,
            _ => {}
        }
    }
    AgentTool::Shell
}

pub(crate) fn agent_above(procs: &dyn Processes, pid: u32, daemon: u32) -> bool {
    let chain = lineage(procs, pid);
    chain.iter().skip(1).any(|p| *p == daemon) || tool_named(procs, &chain) != AgentTool::Shell
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn cwd(row: &Value) -> Option<String> {
    text(row, "cwd").filter(|c| !c.is_empty())
}

fn running(row: &Value) -> bool {
    row.pointer("/target/job").is_some()
        && match row.get("group").and_then(Value::as_str) {
            Some("working" | "needsInput") => true,
            Some("completed") => row.get("label").and_then(Value::as_str) == Some("Idle"),
            _ => false,
        }
}

fn names(row: &Value, session: &str) -> bool {
    text(row, "id").as_deref() == Some(session)
        || text(row, "resumeSessionId").as_deref() == Some(session)
}

pub(crate) fn folder_in(list: &Value, session: &str, job: Option<&str>) -> Option<String> {
    let rows = list.as_array()?;
    if let Some(job) = job {
        return rows.iter().find_map(|row| {
            (row.pointer("/target/job").and_then(Value::as_str) == Some(job) && names(row, session))
                .then(|| cwd(row))
                .flatten()
        });
    }
    rows.iter()
        .find_map(|row| {
            (text(row, "id").as_deref() == Some(session))
                .then(|| cwd(row))
                .flatten()
        })
        .or_else(|| {
            let mut resumed = rows
                .iter()
                .filter(|row| {
                    running(row) && text(row, "resumeSessionId").as_deref() == Some(session)
                })
                .filter_map(cwd);
            let only = resumed.next()?;
            resumed.next().is_none().then_some(only)
        })
}

pub(crate) fn folders_naming(list: &Value, session: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|row| names(row, session))
        .filter_map(cwd)
        .collect()
}

pub fn for_daemon(
    layout: &crate::layout::Layout,
    sessions: &Arc<Mutex<Value>>,
    salt: &LateSalt,
    launches: &Launches,
    names: &std::sync::OnceLock<Arc<crate::agent_named::AgentNames>>,
    events: &Arc<crate::late_emit::LateEmit>,
) -> (Arc<Identifier>, Arc<crate::agent_named::AgentNames>) {
    let home = PathBuf::from(notchling_engine::control::session::home_of(&layout.roots()));
    let names = names
        .get_or_init(|| {
            Arc::new(crate::agent_named::AgentNames::spawn(
                events.clone(),
                salt.clone(),
                sessions.clone(),
            ))
        })
        .clone();
    let identity = Identifier::new(
        layout.roots(),
        Arc::new(crate::vault_caller::SystemProcesses),
        sessions.clone(),
        salt.clone(),
        launches.clone(),
    )
    .with_organizations(Organizations::new(&layout.data_dir).with_home(&home))
    .with_agent_home(layout.agent_dir())
    .with_codex_home(layout.codex_dir());
    (Arc::new(identity), names)
}

#[cfg(test)]
#[path = "identity/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "identity/job_tests.rs"]
mod job_tests;

#[cfg(test)]
#[path = "identity/folder_tests.rs"]
mod folder_tests;

#[cfg(test)]
#[path = "identity/launch_tests.rs"]
mod launch_tests;

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "identity/agent_tests.rs"]
pub mod agent_tests;

#[cfg(test)]
#[path = "identity/codex_tests.rs"]
mod codex_tests;
