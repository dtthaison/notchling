use crate::vault_caller::Processes;
use notchling_engine::contract::caller::{
    self, FallbackProbe, ProcessProbe, SessionRoots, ToolSource,
};
use notchling_engine::contract::Tool;
use notchling_engine::sessions::fresh::Process;
use notchling_engine::sessions::jobs::parse_object;
use notchling_engine::sessions::{config_dirs, Roots};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const LINEAGE_DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHit {
    pub session_id: String,
    pub claude_pid: u32,
    pub config_dir: PathBuf,
    pub cwd: Option<String>,
    pub job_id: Option<String>,
    pub chain: Vec<u32>,
}

pub struct CallerSession {
    roots: Roots,
    procs: Arc<dyn Processes>,
}

impl CallerSession {
    pub fn new(roots: Roots, procs: Arc<dyn Processes>) -> CallerSession {
        CallerSession { roots, procs }
    }

    pub fn session_of(&self, pid: u32) -> Option<SessionHit> {
        find_session(&self.roots, &|p| self.procs.parent(p), pid)
    }
}

pub fn claude_install_folders(home: &Path) -> Vec<PathBuf> {
    notchling_engine::contract::claude::caller::install_folders(home)
}

pub fn is_claude_binary(procs: &dyn Processes, pid: u32, home: &Path) -> bool {
    let Some(exe) = procs.exe(pid).and_then(|e| procs.resolve(&e)) else {
        return false;
    };
    claude_install_folders(home)
        .iter()
        .filter_map(|f| procs.resolve(f))
        .any(|f| exe.starts_with(&f))
}

pub fn trusted_in(
    roots: Roots,
    procs: Arc<dyn Processes>,
) -> Arc<dyn Fn(u32) -> Option<String> + Send + Sync> {
    let home = PathBuf::from(notchling_engine::control::session::home_of(&roots));
    let finder = CallerSession::new(roots, procs.clone());
    Arc::new(move |pid| {
        finder
            .session_of(pid)
            .filter(|hit| is_claude_binary(procs.as_ref(), hit.claude_pid, &home))
            .map(|hit| hit.session_id)
    })
}

pub struct CallerRoots<'a> {
    pub claude: &'a Roots,
    pub codex_home: Option<&'a Path>,
    pub agy_root: Option<&'a Path>,
    pub agent_home: Option<&'a Path>,
}

pub(crate) struct DelegateProbe<'a> {
    pub pid: u32,
    pub procs: &'a dyn Processes,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub cwd: Option<&'a Path>,
    pub agy_pids: &'a dyn Fn() -> Option<Vec<u32>>,
    pub live_claude: &'a dyn Fn(u32) -> bool,
}

#[derive(Default)]
struct CachedProc {
    name: Option<Option<String>>,
    exe: Option<Option<PathBuf>>,
    argv: Option<Option<Vec<String>>>,
    process: Option<Process>,
}

struct DelegateAdapter<'a> {
    tool: Tool,
    roots: &'a CallerRoots<'a>,
    lanes: &'a [PathBuf],
    orphan_lanes: &'a [PathBuf],
    home: &'a Path,
    procs: &'a dyn Processes,
    cache: &'a RefCell<HashMap<u32, CachedProc>>,
    agy_alive: &'a dyn Fn() -> bool,
    agy_with_env: &'a dyn Fn(&str, &str) -> usize,
}

impl DelegateAdapter<'_> {
    fn proc_process(&self, pid: u32) -> Process {
        let mut cache = self.cache.borrow_mut();
        let entry = cache.entry(pid).or_default();
        *entry
            .process
            .get_or_insert_with(|| self.procs.process_info(pid))
    }
}

fn is_agent_session_argv(argv: &[String]) -> bool {
    let program = argv
        .first()
        .and_then(|first| Path::new(first).file_name())
        .and_then(|name| name.to_str());
    if program != Some("notchling") || argv.get(1).map(String::as_str) != Some("agent") {
        return false;
    }
    argv.get(2..)
        .and_then(|rest| notchling_agent::cli::parse(rest).ok())
        .is_some_and(|parsed| {
            matches!(
                parsed.command,
                notchling_agent::cli::Command::Prompt | notchling_agent::cli::Command::Acp
            )
        })
}

impl ToolSource for DelegateAdapter<'_> {
    fn tool(&self) -> Tool {
        self.tool
    }

    fn matches_process(&self, pid: u32) -> bool {
        let (name, exe, argv) = {
            let mut cache = self.cache.borrow_mut();
            let entry = cache.entry(pid).or_default();
            let name = entry
                .name
                .get_or_insert_with(|| self.procs.name(pid))
                .clone();
            let exe = entry.exe.get_or_insert_with(|| self.procs.exe(pid)).clone();
            let argv = entry
                .argv
                .get_or_insert_with(|| self.procs.argv(pid))
                .clone();
            (name, exe, argv)
        };
        let resolve = |p: &Path| self.procs.resolve(p);
        let probe = ProcessProbe {
            name: name.as_deref(),
            exe: exe.as_deref(),
            argv: argv.as_deref(),
            home: self.home,
            is_agent_argv: &is_agent_session_argv,
            resolve: &resolve,
        };
        caller::is_program(self.tool, &probe)
    }

    fn matches_session_file(&self, pid: u32) -> bool {
        caller::has_session_file(self.tool, self.lanes, pid, &|| self.proc_process(pid))
    }

    fn prefers_fallback_over_env(&self) -> bool {
        caller::prefers_fallback_over_env(self.tool)
    }

    fn fallback_session(&self, pid: u32) -> Option<String> {
        let open_files = caller::needs_open_files(self.tool)
            .then(|| self.procs.open_files(pid))
            .flatten();
        let resolve = |p: &Path| self.procs.resolve(p);
        let process = || self.proc_process(pid);
        let probe = FallbackProbe {
            pid,
            claude_lanes: self.lanes,
            agy_root: self.roots.agy_root,
            open_files: open_files.as_deref(),
            process: &process,
            resolve: &resolve,
        };
        caller::fallback_session(self.tool, &probe)
    }

    fn is_known_session(&self, id: &str) -> bool {
        let roots = SessionRoots {
            claude_lanes: self.orphan_lanes,
            codex_home: self.roots.codex_home,
            agy_root: self.roots.agy_root,
            agent_home: self.roots.agent_home,
        };
        caller::session_exists(self.tool, &roots, id)
    }

    fn blocks_orphan_guess(&self) -> bool {
        caller::blocks_orphan_guess(self.tool, self.agy_alive)
    }

    fn programs_with_env(&self, var: &str, value: &str) -> usize {
        caller::programs_with_env(self.tool, var, value, self.agy_with_env)
    }
}

pub(crate) fn calling_in(
    roots: &CallerRoots<'_>,
    probe: &DelegateProbe<'_>,
) -> Option<caller::Caller> {
    let lanes: Vec<PathBuf> = config_dirs(roots.claude)
        .into_iter()
        .map(|l| l.dir)
        .collect();
    let mut orphan_lanes = lanes.clone();
    if let Some(extra) = caller::extra_claude_config_dir(probe.env) {
        if !orphan_lanes.contains(&extra) {
            orphan_lanes.push(extra);
        }
    }
    let home = PathBuf::from(notchling_engine::control::session::home_of(roots.claude));
    let cache = RefCell::new(HashMap::new());
    let agy_pids_cache: RefCell<Option<Option<Vec<u32>>>> = RefCell::new(None);
    let agy_pids = || {
        agy_pids_cache
            .borrow_mut()
            .get_or_insert_with(|| (probe.agy_pids)())
            .clone()
    };
    let agy_alive = || agy_pids().is_none_or(|pids| !pids.is_empty());
    let agy_with_env = |var: &str, value: &str| {
        agy_pids().map_or(0, |pids| {
            pids.into_iter()
                .filter(|pid| {
                    probe
                        .procs
                        .env_var(*pid, var)
                        .is_some_and(|v| v.trim() == value)
                })
                .count()
        })
    };
    let adapters: Vec<DelegateAdapter<'_>> = Tool::PROVIDERS
        .into_iter()
        .map(|tool| DelegateAdapter {
            tool,
            roots,
            lanes: &lanes,
            orphan_lanes: &orphan_lanes,
            home: &home,
            procs: probe.procs,
            cache: &cache,
            agy_alive: &agy_alive,
            agy_with_env: &agy_with_env,
        })
        .collect();
    let sources: Vec<&dyn ToolSource> = adapters.iter().map(|a| a as &dyn ToolSource).collect();
    let parent_of = |p: u32| probe.procs.parent(p);
    let orphan = || {
        let cwd = probe.cwd?;
        orphan_parent(roots.claude, parent_of(probe.pid), cwd, probe.live_claude)
    };
    caller::resolve(
        &sources,
        probe.env,
        &parent_of,
        probe.pid,
        LINEAGE_DEPTH,
        &orphan,
    )
}

pub fn delegate_parent(roots: &CallerRoots<'_>) -> Option<String> {
    calling(roots).map(|hit| hit.session)
}

pub fn calling(roots: &CallerRoots<'_>) -> Option<caller::Caller> {
    let procs = crate::vault_caller::SystemProcesses;
    let cwd = std::env::current_dir().ok();
    let home = PathBuf::from(notchling_engine::control::session::home_of(roots.claude));
    let live_claude = |pid: u32| {
        notchling_engine::delegate::record::pid_alive(pid) && is_claude_binary(&procs, pid, &home)
    };
    calling_in(
        roots,
        &DelegateProbe {
            pid: std::process::id(),
            procs: &procs,
            env: &|name| std::env::var(name).ok(),
            cwd: cwd.as_deref(),
            agy_pids: &crate::agy_programs::cli_pids,
            live_claude: &live_claude,
        },
    )
}

pub(crate) fn orphan_parent(
    roots: &Roots,
    parent: Option<u32>,
    cwd: &Path,
    live_claude: &dyn Fn(u32) -> bool,
) -> Option<String> {
    if parent != Some(1) {
        return None;
    }
    let home = PathBuf::from(notchling_engine::control::session::home_of(roots));
    let mut found: Vec<(usize, String)> = Vec::new();
    for lane in config_dirs(roots) {
        let Ok(entries) = std::fs::read_dir(lane.dir.join("sessions")) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            let pid = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u32>().ok());
            let Some(pid) = pid.filter(|p| *p > 1) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != "json") || !live_claude(pid) {
                continue;
            }
            let Some(folder) = session_extras_in(&path).0 else {
                continue;
            };
            if Path::new(&folder).parent().is_none()
                || home.starts_with(&folder)
                || !cwd.starts_with(&folder)
            {
                continue;
            }
            if let Some(id) = session_id_in(&path) {
                found.push((Path::new(&folder).components().count(), id));
            }
        }
    }
    let deepest = found.iter().map(|(depth, _)| *depth).max()?;
    let mut ids: Vec<String> = found
        .into_iter()
        .filter(|(depth, _)| *depth == deepest)
        .map(|(_, id)| id)
        .collect();
    ids.sort();
    ids.dedup();
    match ids.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(crate) fn find_session(
    roots: &Roots,
    parent_of: &dyn Fn(u32) -> Option<u32>,
    pid: u32,
) -> Option<SessionHit> {
    find_session_where(roots, parent_of, pid, &|_| true)
}

pub(crate) fn find_session_where(
    roots: &Roots,
    parent_of: &dyn Fn(u32) -> Option<u32>,
    pid: u32,
    accept: &dyn Fn(u32) -> bool,
) -> Option<SessionHit> {
    let lanes = config_dirs(roots);
    let mut chain = Vec::new();
    let mut next = parent_of(pid);
    for _ in 0..LINEAGE_DEPTH {
        let p = next.filter(|p| *p > 1)?;
        chain.push(p);
        let found = lanes.iter().find_map(|lane| {
            let file = lane.dir.join("sessions").join(format!("{p}.json"));
            session_id_in(&file).map(|id| (id, lane.dir.clone(), session_extras_in(&file)))
        });
        if let Some((session_id, config_dir, (cwd, job_id))) = found.filter(|_| accept(p)) {
            return Some(SessionHit {
                session_id,
                claude_pid: p,
                config_dir,
                cwd,
                job_id,
                chain,
            });
        }
        next = parent_of(p);
    }
    None
}

pub(crate) fn session_id_in(path: &Path) -> Option<String> {
    notchling_engine::contract::claude::caller::session_id_in(path)
}

fn session_extras_in(path: &Path) -> (Option<String>, Option<String>) {
    let file = std::fs::read(path)
        .ok()
        .and_then(|data| parse_object(&data));
    let text = |key: &str| {
        file.as_ref()
            .and_then(|s| s.get(key).and_then(Value::as_str))
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    (text("cwd"), text("jobId"))
}
