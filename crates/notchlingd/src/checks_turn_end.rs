use crate::checks_gate::{project_of, GATE_WAIT};
use crate::checks_ops::ChecksOps;
use notchling_engine::checks::gate::{Outcome, PassReason, ProjectGate};
use notchling_engine::checks::saved::{Kind, Sample};
use notchling_engine::checks::turn_end::{
    codex_turn_tokens, feedback_text, last_turn_end, Ended, Mark, TurnTool, TurnWatch,
};
use notchling_engine::checks::warm::WarmWatch;
use notchling_engine::sessions::Agent;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;

pub const WATCH_EVERY: Duration = Duration::from_secs(3);
pub const MAX_TURN_RUNS: usize = 8;
pub const MAX_FED: usize = 512;
pub const MAX_PENDING: usize = 64;
pub const MAX_MARKS: usize = notchling_engine::checks::turn_end::MAX_WATCHED;
pub const MAX_FEEDING: usize = 4;
pub const FEED_WAIT: Duration = Duration::from_secs(10);
pub const TAIL_BYTES: u64 = 262_144;
const FEEDBACK_ERROR: &str = "feedback is {\"codex\" or \"antigravity\": true or false}";

pub type Feed = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;
pub type TurnTokens = Arc<dyn Fn(&str) -> Option<u64> + Send + Sync>;
pub type Agents = Arc<dyn Fn() -> Vec<Agent> + Send + Sync>;
pub type Idle = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub fn set_feedback(gate: &mut ProjectGate, arg: Option<&Value>) -> Result<(), ApiError> {
    let tools = match arg {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Object(tools)) => tools,
        Some(_) => return Err(ApiError::bad_request(FEEDBACK_ERROR)),
    };
    for (word, on) in tools {
        let (Some(tool), Some(on)) = (TurnTool::parse(word), on.as_bool()) else {
            return Err(ApiError::bad_request(FEEDBACK_ERROR));
        };
        if on {
            gate.feedback.insert(tool);
        } else {
            gate.feedback.remove(&tool);
        }
    }
    Ok(())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn mark_fed(fed: &Mutex<HashSet<String>>, row: String) {
    let mut fed = lock(fed);
    if fed.len() >= MAX_FED {
        fed.clear();
    }
    fed.insert(row);
}

pub struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Inflight {
    running: Arc<AtomicUsize>,
    pending: VecDeque<Ended>,
}

impl Inflight {
    pub fn running(&self) -> usize {
        self.running.load(Ordering::SeqCst)
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn take(&mut self, ended: Vec<Ended>) -> Vec<(Ended, Slot)> {
        for turn in ended {
            self.pending.retain(|t| t.row != turn.row);
            if self.pending.len() >= MAX_PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(turn);
        }
        let mut out = Vec::new();
        while self.running() < MAX_TURN_RUNS {
            let Some(turn) = self.pending.pop_front() else {
                break;
            };
            self.running.fetch_add(1, Ordering::SeqCst);
            out.push((turn, Slot(self.running.clone())));
        }
        out
    }
}

#[derive(Default)]
pub struct TurnMarks {
    files: HashMap<PathBuf, (u64, Option<Mark>)>,
}

impl TurnMarks {
    fn look(&mut self, path: &Path) -> Option<Mark> {
        use std::io::{Read, Seek, SeekFrom};
        let len = std::fs::metadata(path).ok()?.len();
        let (seen, mark) = self.files.get(path).copied().unwrap_or((0, None));
        if len == seen {
            return mark;
        }
        let (seen, mark) = if len < seen { (0, None) } else { (seen, mark) };
        let from = seen.max(len.saturating_sub(TAIL_BYTES));
        let mut file = std::fs::File::open(path).ok()?;
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut bytes = Vec::new();
        file.take(len - from).read_to_end(&mut bytes).ok()?;
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let mark = match last_turn_end(&bytes[..whole]) {
            Some((at, aborted)) => Some(Mark {
                at: from + at as u64,
                aborted,
            }),
            None => mark,
        };
        if self.files.len() < MAX_MARKS || self.files.contains_key(path) {
            self.files
                .insert(path.to_path_buf(), (from + whole as u64, mark));
        }
        mark
    }

    pub fn tracked(&self) -> usize {
        self.files.len()
    }

    pub fn update(&mut self, agents: &[Agent]) -> BTreeMap<String, Mark> {
        let rows: Vec<(&str, &Path)> = agents
            .iter()
            .filter(|a| TurnTool::of(&a.id) == Some(TurnTool::Codex) && a.node.is_none())
            .filter_map(|a| Some((a.id.as_str(), Path::new(a.transcript_path.as_deref()?))))
            .collect();
        let listed: HashSet<&Path> = rows.iter().map(|(_, path)| *path).collect();
        self.files.retain(|path, _| listed.contains(path.as_path()));
        rows.into_iter()
            .filter_map(|(id, path)| Some((id.to_string(), self.look(path)?)))
            .collect()
    }
}

impl ChecksOps {
    pub fn link_feed(&self, feed: Feed) {
        let _ = self.gate.feed.set(feed);
    }

    pub fn link_feed_wait(&self, wait: Duration) {
        let _ = self.gate.feed_wait.set(wait);
    }

    pub fn link_idle(&self, idle: Idle) {
        let _ = self.gate.idle.set(idle);
    }

    pub fn link_turn_tokens(&self, tokens: TurnTokens) {
        let _ = self.gate.turn_tokens.set(tokens);
    }

    fn any_gate_on(&self) -> bool {
        self.gate
            .settings
            .as_ref()
            .is_some_and(|s| s.all().values().any(|g| g.on))
    }

    pub(crate) fn turn_tick(
        &self,
        watch: &mut TurnWatch,
        marks: &mut TurnMarks,
        agents: &dyn Fn() -> Vec<Agent>,
    ) -> Vec<Ended> {
        let acting = self.gate.link.get().is_some_and(|link| (link.acting)());
        if !acting || !self.any_gate_on() {
            *watch = TurnWatch::default();
            *marks = TurnMarks::default();
            return Vec::new();
        }
        let rows = agents();
        let seen = marks.update(&rows);
        watch.step(&rows, &seen)
    }

    pub(crate) fn turn_ended(&self, ended: &Ended, wait: Duration) -> Option<Value> {
        let link = self.gate.link.get()?;
        if !(link.acting)() {
            return None;
        }
        let root = Some(Path::new(&ended.cwd))
            .filter(|p| p.is_absolute())
            .and_then(project_of)?;
        let project = root.display().to_string();
        let settings = self.gate.settings.as_ref()?.get(&project);
        if !settings.on {
            return None;
        }
        let session = ended.row.as_str();
        let event = json!({"cwd": ended.cwd, "tool": ended.tool.as_str()});
        let fed = lock(&self.gate.fed).remove(session);
        let max = settings.retries();
        let begun = self
            .gate
            .book
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(session, fed, max);
        if let Some(why) = begun {
            return Some(self.answer(session, &project, &event, Outcome::Pass(why)));
        }
        let outcome = match self.gate_outcome(session, &project, &root, &settings, wait) {
            Ok(outcome) => outcome,
            Err(why) => return Some(json!({"gate": {"verdict": "pass", "why": why.as_str()}})),
        };
        if fed && outcome == Outcome::Pass(PassReason::Green) {
            self.record_fix(&project, session);
        }
        if let Outcome::Block { reason, .. } = &outcome {
            if settings.feedback.contains(&ended.tool) && !ended.aborted {
                self.send_failure(session, reason);
            }
        }
        Some(self.answer(session, &project, &event, outcome))
    }

    fn send_failure(&self, session: &str, reason: &str) {
        let (Some(feed), Some(idle)) = (self.gate.feed.get(), self.gate.idle.get()) else {
            return;
        };
        if !idle(session) {
            return;
        }
        let feeding = self.gate.feeding.clone();
        if feeding.fetch_add(1, Ordering::SeqCst) >= MAX_FEEDING {
            feeding.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let slot = Slot(feeding);
        let (tx, rx) = mpsc::channel();
        let (feed, row, text) = (feed.clone(), session.to_string(), feedback_text(reason));
        let fed = self.gate.fed.clone();
        let spawned = std::thread::Builder::new()
            .name("checks-turn-feed".to_string())
            .spawn(move || {
                let _slot = slot;
                if feed(&row, &text).is_ok() {
                    mark_fed(&fed, row);
                }
                let _ = tx.send(());
            });
        if spawned.is_err() {
            return;
        }
        let wait = self.gate.feed_wait.get().copied().unwrap_or(FEED_WAIT);
        let _ = rx.recv_timeout(wait);
    }

    fn record_fix(&self, project: &str, session: &str) {
        let (Some(store), Some(tokens)) = (self.gate.saved.as_ref(), self.gate.turn_tokens.get())
        else {
            return;
        };
        let Some(tokens) = tokens(session) else {
            return;
        };
        let _ = store.record(
            project,
            Kind::GateFix,
            Sample {
                at_ms: (self.clock)(),
                tokens,
            },
        );
    }
}

pub fn codex_tail_tokens(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    codex_turn_tokens(&String::from_utf8_lossy(&tail), size <= TAIL_BYTES)
}

pub fn spawn_watch(checks: Weak<ChecksOps>, agents: Agents, claude: Agents) {
    let warm_checks = checks.clone();
    let warm_agents = agents.clone();
    let _ = std::thread::Builder::new()
        .name("checks-warm".to_string())
        .spawn(move || {
            let mut watch = WarmWatch::default();
            loop {
                std::thread::sleep(WATCH_EVERY);
                let Some(alive) = warm_checks.upgrade() else {
                    return;
                };
                alive.warm_tick(&mut watch, &|| {
                    let mut rows = claude();
                    rows.extend(
                        warm_agents()
                            .into_iter()
                            .filter(|a| TurnTool::of(&a.id).is_some()),
                    );
                    rows
                });
            }
        });
    let _ = std::thread::Builder::new()
        .name("checks-turn-end".to_string())
        .spawn(move || {
            let mut watch = TurnWatch::default();
            let mut marks = TurnMarks::default();
            let mut inflight = Inflight::default();
            loop {
                std::thread::sleep(WATCH_EVERY);
                let Some(alive) = checks.upgrade() else {
                    return;
                };
                let ended = alive.turn_tick(&mut watch, &mut marks, &*agents);
                drop(alive);
                for (turn, slot) in inflight.take(ended) {
                    let checks = checks.clone();
                    let _ = std::thread::Builder::new()
                        .name("checks-turn-gate".to_string())
                        .spawn(move || {
                            let _slot = slot;
                            if let Some(checks) = checks.upgrade() {
                                checks.turn_ended(&turn, GATE_WAIT);
                            }
                        });
                }
            }
        });
}

#[path = "checks_warm.rs"]
pub mod warm;

#[cfg(test)]
#[path = "checks_turn_end_tests.rs"]
mod checks_turn_end_tests;
