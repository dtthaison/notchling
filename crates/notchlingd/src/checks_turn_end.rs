use crate::checks_gate::{project_of, GATE_WAIT};
use crate::checks_ops::ChecksOps;
use notchling_engine::checks::gate::{Outcome, PassReason, ProjectGate};
use notchling_engine::checks::saved::{estimate, Kind, Sample};
use notchling_engine::checks::turn_end::{feedback_text, Ended, TurnTool, TurnWatch};
use notchling_engine::sessions::Agent;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub const WATCH_EVERY: Duration = Duration::from_secs(3);
pub const MAX_TURN_RUNS: usize = 8;
pub const MAX_FED: usize = 512;
const FEEDBACK_ERROR: &str = "feedback is {\"codex\" or \"antigravity\": true or false}";

pub type Feed = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;
pub type TurnTokens = Arc<dyn Fn(&str) -> Option<u64> + Send + Sync>;
pub type Agents = Arc<dyn Fn() -> Vec<Agent> + Send + Sync>;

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

impl ChecksOps {
    pub fn link_feed(&self, feed: Feed) {
        let _ = self.gate.feed.set(feed);
    }

    pub fn link_turn_tokens(&self, tokens: TurnTokens) {
        let _ = self.gate.turn_tokens.set(tokens);
    }

    pub(crate) fn add_saved(&self, reply: &mut Value) {
        let Some(store) = self.gate.saved.as_ref() else {
            return;
        };
        let now = (self.clock)();
        let Some(rows) = reply["projects"].as_array_mut() else {
            return;
        };
        for row in rows {
            let Some(project) = row["project"].as_str() else {
                continue;
            };
            if let Some(saved) = estimate(&store.history(project), now) {
                row["saved"] = json!(saved);
            }
        }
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
            if settings.feedback.contains(&ended.tool) {
                self.send_failure(session, reason);
            }
        }
        Some(self.answer(session, &project, &event, outcome))
    }

    fn send_failure(&self, session: &str, reason: &str) {
        let Some(feed) = self.gate.feed.get() else {
            return;
        };
        if feed(session, &feedback_text(reason)).is_ok() {
            let mut fed = lock(&self.gate.fed);
            if fed.len() >= MAX_FED {
                fed.clear();
            }
            fed.insert(session.to_string());
        }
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

pub const TAIL_BYTES: u64 = 262_144;

pub fn codex_tail_tokens(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    notchling_engine::checks::turn_end::codex_turn_tokens(&String::from_utf8_lossy(&tail))
}

pub fn spawn_watch(checks: Weak<ChecksOps>, agents: Agents) {
    let running = Arc::new(AtomicUsize::new(0));
    let _ = std::thread::Builder::new()
        .name("checks-turn-end".to_string())
        .spawn(move || {
            let mut watch = TurnWatch::default();
            loop {
                std::thread::sleep(WATCH_EVERY);
                let Some(alive) = checks.upgrade() else {
                    return;
                };
                let on = alive.gate.link.get().is_some_and(|link| (link.acting)());
                drop(alive);
                if !on {
                    watch = TurnWatch::default();
                    continue;
                }
                for ended in watch.step(&agents()) {
                    if running.load(Ordering::SeqCst) >= MAX_TURN_RUNS {
                        break;
                    }
                    let checks = checks.clone();
                    let count = running.clone();
                    count.fetch_add(1, Ordering::SeqCst);
                    let spawned = std::thread::Builder::new()
                        .name("checks-turn-gate".to_string())
                        .spawn(move || {
                            if let Some(checks) = checks.upgrade() {
                                checks.turn_ended(&ended, GATE_WAIT);
                            }
                            count.fetch_sub(1, Ordering::SeqCst);
                        });
                    if spawned.is_err() {
                        running.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            }
        });
}

#[cfg(test)]
#[path = "checks_turn_end_tests.rs"]
mod checks_turn_end_tests;
