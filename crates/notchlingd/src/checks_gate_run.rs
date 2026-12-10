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
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, UNIX_EPOCH};

pub const TREE_DEADLINE: Duration = Duration::from_secs(5);
pub const MAX_RUNS: usize = 64;

pub type Tree = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;
pub type GateBoard = Arc<Mutex<HashMap<String, SessionGate>>>;
pub const MAX_BOARD: usize = 512;

pub fn post(board: &GateBoard, session: &str, gate: SessionGate) {
    let mut rows = lock(board);
    if rows.len() >= MAX_BOARD && !rows.contains_key(session) {
        rows.clear();
    }
    rows.insert(session.to_string(), gate);
}
type Done = Arc<(Mutex<Option<Result<Value, ApiError>>>, Condvar)>;

pub(crate) struct Running {
    pub(crate) tree: Option<String>,
    done: Done,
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
    Done(Result<Value, ApiError>),
    Running,
    Busy,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn finished(done: &Done) -> bool {
    lock(&done.0).is_some()
}

fn wait_on(done: &Done, wait: Duration) -> Option<Result<Value, ApiError>> {
    let (slot, signal) = &**done;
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
        (!stale).then_some(Waited::Done(result))
    }

    pub(crate) fn gate_run(&self, project: &str, tree: Option<String>, wait: Duration) -> Waited {
        let done = {
            let mut runs = lock(&self.gate.runs.by_project);
            match runs.get(project) {
                Some(running) => running.done.clone(),
                None => {
                    if runs.len() >= MAX_RUNS {
                        return Waited::Busy;
                    }
                    let Some(me) = self.me.upgrade() else {
                        return Waited::Busy;
                    };
                    let done: Done = Arc::new((Mutex::new(None), Condvar::new()));
                    let args = json!({"path": project, "set": GATE_SET});
                    let filled = done.clone();
                    let spawned = std::thread::Builder::new()
                        .name("checks-gate".into())
                        .spawn(move || {
                            let result = me.run_op(&args);
                            let (slot, signal) = &*filled;
                            *lock(slot) = Some(result);
                            signal.notify_all();
                        });
                    if spawned.is_err() {
                        return Waited::Busy;
                    }
                    runs.insert(
                        project.to_string(),
                        Running {
                            tree,
                            done: done.clone(),
                        },
                    );
                    done
                }
            }
        };
        match wait_on(&done, wait) {
            Some(result) => {
                lock(&self.gate.runs.by_project).remove(project);
                Waited::Done(result)
            }
            None => Waited::Running,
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

pub fn git_tree(root: &Path) -> Option<String> {
    let status = git(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let head = git(root, &["rev-parse", "HEAD"]).unwrap_or_default();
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
    Some(digest[..8].iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
#[path = "checks_gate_run_tests.rs"]
mod checks_gate_run_tests;
