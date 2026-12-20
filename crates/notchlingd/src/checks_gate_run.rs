use crate::checks_gate::GATE_SET;
use crate::checks_ops::ChecksOps;
use notchling_engine::bridge::model::SessionGate;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub const TREE_DEADLINE: Duration = Duration::from_secs(5);
pub const MAX_RUNS: usize = 64;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TreeState {
    pub key: String,
    pub head: String,
    pub dirty: bool,
    pub parent: Option<String>,
    pub committed_ms: i64,
}

#[cfg(test)]
impl TreeState {
    pub fn fake(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ..Default::default()
        }
    }
}

pub const BUSY_LOAD_PER_CORE: f64 = 1.5;

pub fn busy_at(load: f64, cores: usize) -> bool {
    load >= cores.max(1) as f64 * BUSY_LOAD_PER_CORE
}

#[cfg(unix)]
pub fn machine_busy() -> bool {
    let mut loads = [0.0f64; 3];
    let read = unsafe { libc::getloadavg(loads.as_mut_ptr(), 1) };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    read == 1 && busy_at(loads[0], cores)
}

#[cfg(not(unix))]
pub fn machine_busy() -> bool {
    false
}

pub type Tree = Arc<dyn Fn(&Path) -> Option<TreeState> + Send + Sync>;
pub type GateBoard = Arc<Mutex<HashMap<String, SessionGate>>>;
pub const MAX_BOARD: usize = 512;

pub fn post(board: &GateBoard, session: &str, gate: SessionGate) {
    let mut rows = lock(board);
    if rows.len() >= MAX_BOARD && !rows.contains_key(session) {
        rows.clear();
    }
    rows.insert(session.to_string(), gate);
}
type Done = Arc<(Mutex<Option<Result<Value, ApiError>>>, Condvar, AtomicBool)>;

pub(crate) struct Running {
    pub(crate) tree: Option<String>,
    done: Done,
    pub(crate) warm: bool,
    pub(crate) cancel: Arc<AtomicBool>,
}

impl Running {
    pub(crate) fn finished(&self) -> bool {
        finished(&self.done)
    }

    pub(crate) fn failed(&self) -> bool {
        lock(&self.done.0).as_ref().is_some_and(|r| r.is_err())
    }
}

#[derive(Default)]
pub(crate) struct Runs {
    pub(crate) by_project: Mutex<HashMap<String, Running>>,
    pub(crate) slow: Mutex<HashMap<String, u32>>,
}

pub const SLOW_IN_A_ROW: u32 = 3;
pub const SLOW_PREFIX: &str = "checks-gate-slow:";
const SLOW_DAYS_MS: i64 = 7 * 86_400_000;

pub fn slow_item(id: &str, project: &str, wait_seconds: u64, created_ms: i64) -> Item {
    let name = Path::new(project)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(project);
    Item {
        id: id.to_string(),
        kind: Kind::ActionFailed,
        title: t::inbox::checks_gate_slow_title(name),
        detail: t::inbox::checks_gate_slow_detail(&wait_seconds.to_string()),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + SLOW_DAYS_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::checks_gate_dismiss().to_string(),
            primary: true,
        }],
        state: State::Open,
        ..Default::default()
    }
}

impl Runs {
    pub(crate) fn timed_out(&self, project: &str) -> bool {
        let mut slow = lock(&self.slow);
        let count = slow.entry(project.to_string()).or_insert(0);
        *count += 1;
        if *count >= SLOW_IN_A_ROW {
            *count = 0;
            return true;
        }
        false
    }

    pub(crate) fn finished(&self, project: &str) {
        lock(&self.slow).remove(project);
    }
}

pub(crate) enum Waited {
    Done(Result<Value, ApiError>, bool),
    Running,
    Queued,
    Busy,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn finished(done: &Done) -> bool {
    lock(&done.0).is_some()
}

fn wait_on(done: &Done, wait: Duration) -> Option<Result<Value, ApiError>> {
    let (slot, signal, _) = &**done;
    let guard = lock(slot);
    let (guard, _) = signal
        .wait_timeout_while(guard, wait, |r| r.is_none())
        .unwrap_or_else(|e| e.into_inner());
    guard.clone()
}

impl ChecksOps {
    pub(crate) fn raise_slow(&self, project: &str, wait_seconds: u64) {
        let now = (self.clock)();
        let id = format!("{SLOW_PREFIX}{project}:{now}");
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.raise(slow_item(&id, project, wait_seconds, now), None);
        }
        let mut cards = lock(&self.gate.cards);
        cards.push(json!({
            "id": id,
            "kind": "checks_gate_slow",
            "project": project,
            "waitSeconds": wait_seconds,
            "at": self.now_iso(),
        }));
        if cards.len() > crate::checks_gate::MAX_CARDS {
            cards.remove(0);
        }
    }

    pub(crate) fn finished_run(&self, project: &str, tree: Option<&str>) -> Option<Waited> {
        let mut runs = lock(&self.gate.runs.by_project);
        let running = runs.get(project)?;
        if !finished(&running.done) {
            return Some(Waited::Running);
        }
        let running = runs.remove(project)?;
        let stale = matches!((running.tree.as_deref(), tree), (Some(a), Some(b)) if a != b);
        let result = lock(&running.done.0).clone()?;
        if running.warm
            && (tree.is_none() || result.is_err() || running.cancel.load(Ordering::SeqCst))
        {
            return None;
        }
        let busy = running.done.2.load(Ordering::SeqCst);
        (!stale).then_some(Waited::Done(result, busy))
    }

    pub(crate) fn start_run(
        &self,
        runs: &mut HashMap<String, Running>,
        project: &str,
        tree: Option<String>,
        warm: bool,
        session: Option<&str>,
    ) -> Option<Done> {
        if runs.len() >= MAX_RUNS {
            return None;
        }
        let me = self.me.upgrade()?;
        let done: Done = Arc::new((Mutex::new(None), Condvar::new(), AtomicBool::new(false)));
        let probe = self.gate.busy.get().cloned();
        let cancel = Arc::new(AtomicBool::new(false));
        let session = session.map(str::to_string);
        let args = json!({"path": project, "set": GATE_SET});
        let (filled, stop) = (done.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("checks-gate".into())
            .spawn(move || {
                let watch = || {
                    if let Some(probe) = &probe {
                        filled.2.store(probe(), Ordering::SeqCst);
                    }
                };
                let result = me.run_op_until(
                    &args,
                    &|| stop.load(Ordering::SeqCst),
                    &watch,
                    warm,
                    session.as_deref(),
                );
                let (slot, signal, _) = &*filled;
                *lock(slot) = Some(result);
                signal.notify_all();
            })
            .ok()?;
        runs.insert(
            project.to_string(),
            Running {
                tree,
                done: done.clone(),
                warm,
                cancel,
            },
        );
        Some(done)
    }

    pub(crate) fn cancel_warm(&self, project: &str, tree: Option<&str>, wait: Duration) -> bool {
        let done = {
            let runs = lock(&self.gate.runs.by_project);
            match runs.get(project) {
                Some(r) if r.warm && r.tree.as_deref() == tree => {
                    if r.cancel.swap(true, Ordering::SeqCst) {
                        return false;
                    }
                    r.done.clone()
                }
                _ => return false,
            }
        };
        if wait_on(&done, wait).is_some() {
            self.remove_run(project, &done);
        }
        true
    }

    fn remove_run(&self, project: &str, done: &Done) {
        let mut runs = lock(&self.gate.runs.by_project);
        if runs
            .get(project)
            .is_some_and(|r| Arc::ptr_eq(&r.done, done))
        {
            runs.remove(project);
        }
    }

    pub(crate) fn gate_run(
        &self,
        project: &str,
        tree: Option<String>,
        wait: Duration,
        session: Option<&str>,
    ) -> Waited {
        let started = Instant::now();
        loop {
            let (done, discard) = {
                let mut runs = lock(&self.gate.runs.by_project);
                match runs.get_mut(project) {
                    Some(running) => {
                        let discard = running.tree != tree
                            || (running.warm && tree.is_none())
                            || running.cancel.load(Ordering::SeqCst);
                        if discard && running.warm {
                            running.cancel.store(true, Ordering::SeqCst);
                        } else {
                            running.warm = false;
                        }
                        (running.done.clone(), discard)
                    }
                    None => {
                        match self.start_run(&mut runs, project, tree.clone(), false, session) {
                            Some(done) => (done, false),
                            None => return Waited::Busy,
                        }
                    }
                }
            };
            let Some(result) = wait_on(&done, wait.saturating_sub(started.elapsed())) else {
                return self.still_waiting(project);
            };
            self.remove_run(project, &done);
            if !discard {
                return Waited::Done(result, done.2.load(Ordering::SeqCst));
            }
            if started.elapsed() >= wait {
                return Waited::Running;
            }
        }
    }
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = out.read_to_end(&mut bytes).map(|_| bytes);
        let _ = send.send(read);
    });
    let Ok(Ok(bytes)) = recv.recv_timeout(TREE_DEADLINE) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    status.success().then_some(bytes)
}

pub fn git_lines(root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let out = git(root, args)?;
    Some(
        String::from_utf8_lossy(&out)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

pub fn git_tree(root: &Path) -> Option<TreeState> {
    let status = git(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let revision = git(
        root,
        &["rev-list", "--timestamp", "--parents", "-1", "HEAD"],
    )
    .unwrap_or_default();
    let mut parts = std::str::from_utf8(&revision).ok()?.split_whitespace();
    let committed_ms = parts
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_default()
        .saturating_mul(1000);
    let head = parts.next().unwrap_or_default().to_owned();
    let parent = parts
        .next()
        .filter(|_| parts.next().is_none())
        .map(str::to_owned);
    let mut hash = Sha256::new();
    hash.update(&head);
    hash.update(&status);
    for entry in status.split(|b| *b == 0) {
        let Some(name) = entry.get(3..) else {
            continue;
        };
        let path = root.join(String::from_utf8_lossy(name).as_ref());
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        hash.update(meta.len().to_le_bytes());
        let nanos = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        hash.update(nanos.to_le_bytes());
    }
    let digest = hash.finalize();
    Some(TreeState {
        key: digest[..8].iter().map(|b| format!("{b:02x}")).collect(),
        head,
        dirty: !status.is_empty(),
        parent,
        committed_ms,
    })
}

#[cfg(test)]
#[path = "checks_gate_run_tests.rs"]
mod checks_gate_run_tests;
