use crate::vault_caller::Processes;
use notchling_engine::sessions::jobs::parse_object;
use notchling_engine::sessions::{config_dirs, Roots};
use serde_json::Value;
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
    vec![
        home.join(".local").join("share").join("claude"),
        home.join(".claude").join("local"),
        PathBuf::from("/opt/homebrew/Caskroom/claude-code"),
        PathBuf::from("/usr/local/Caskroom/claude-code"),
    ]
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

pub fn agy_session_in(root: &Path, files: &[PathBuf]) -> Option<String> {
    crate::agy_programs::single_session_in(root, files)
}

pub(crate) fn find_delegate_parent(
    roots: &Roots,
    agy_root: Option<&Path>,
    procs: &dyn Processes,
    pid: u32,
) -> Option<String> {
    let lanes = config_dirs(roots);
    let mut next = procs.parent(pid);
    for _ in 0..LINEAGE_DEPTH {
        let p = next.filter(|p| *p > 1)?;
        if let Some(session_id) = lanes.iter().find_map(|lane| {
            let file = lane.dir.join("sessions").join(format!("{p}.json"));
            session_id_in(&file)
        }) {
            return Some(session_id);
        }
        if crate::agy_programs::is_cli(procs.name(p).as_deref()) {
            let root = procs.resolve(agy_root?)?;
            let files = procs.open_files(p)?;
            return agy_session_in(&root, &files);
        }
        next = procs.parent(p);
    }
    None
}

pub fn delegate_parent(roots: &Roots) -> Option<String> {
    delegate_parent_with_agy(roots, None)
}

pub fn delegate_parent_with_agy(roots: &Roots, agy_root: Option<&Path>) -> Option<String> {
    notchling_engine::contract::caller::parent_session(&|name| std::env::var(name).ok(), &|| {
        let me = std::process::id();
        let procs = crate::vault_caller::SystemProcesses;
        find_delegate_parent(roots, agy_root, &procs, me).or_else(|| {
            if has_agy_ancestor(&procs, me) {
                return None;
            }
            let cwd = std::env::current_dir().ok()?;
            let home = PathBuf::from(notchling_engine::control::session::home_of(roots));
            orphan_parent(roots, crate::hook::parent_pid(me), &cwd, &|pid| {
                notchling_engine::delegate::record::pid_alive(pid)
                    && is_claude_binary(&procs, pid, &home)
            })
        })
    })
}

fn has_agy_ancestor(procs: &dyn Processes, pid: u32) -> bool {
    let mut next = procs.parent(pid);
    for _ in 0..LINEAGE_DEPTH {
        let Some(p) = next.filter(|p| *p > 1) else {
            return false;
        };
        if crate::agy_programs::is_cli(procs.name(p).as_deref()) {
            return true;
        }
        next = procs.parent(p);
    }
    false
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
    std::fs::read(path)
        .ok()
        .and_then(|data| parse_object(&data))
        .and_then(|s| {
            s.get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|id| !id.is_empty())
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
