use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notchling_engine::delegate::claude_account::AUTO;
use notchling_engine::delegate::options::BOT_VARIABLE;
use notchling_engine::delegate::quota;
use notchling_engine::delegate::real::kill_group;
use notchling_engine::delegate::target::claims_account;
use notchling_work::bots::personal::brain::{Choice, Hold};
use notchling_work::bots::personal::gateway;
use notchling_work::bots::personal::taint::{RunMarks, GUARD_UNSET};
use notchling_work::bots::personal::turns::{BrainEvent, BrainRun, Spawner, TurnRequest};
use serde_json::Value;

use crate::bots_gateway::TurnStart;
use crate::contract::REFUSED;

pub const TURN_TIMEOUT_SECS: u64 = 1800;
pub const POOL_TIMEOUT_SECS: u64 = 20;
pub const OUTPUT_WAIT_SECS: u64 = 10;
pub const LOST_SESSION: &str = "no conversation found";
pub const ACTIVE_ACCOUNT: &str = "active";
pub const BUSY: &str = "brain_busy";
pub const PROMPT_FILE: &str = "--prompt-file";
const NO_ROOM: &str = "limit_reached";
const JOB_FAILED: &str = "failed";

pub type Run =
    Arc<dyn Fn(&[String], &(dyn Fn(u32) + Sync)) -> Result<String, String> + Send + Sync>;

type Slots = HashMap<String, (u64, Option<u32>)>;

#[derive(Clone, Default)]
pub struct Procs {
    slots: Arc<Mutex<Slots>>,
    next: Arc<AtomicU64>,
}

impl Procs {
    pub fn reserve(&self, key: &str) -> Option<u64> {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if slots.contains_key(key) {
            return None;
        }
        let token = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        slots.insert(key.to_string(), (token, None));
        Some(token)
    }

    pub fn started(&self, key: &str, token: u64, pid: u32) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        match slots.get_mut(key) {
            Some(slot) if slot.0 == token => slot.1 = Some(pid),
            _ => kill_group(pid),
        }
    }

    pub fn release(&self, key: &str, token: u64) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if slots.get(key).is_some_and(|slot| slot.0 == token) {
            slots.remove(key);
        }
    }

    pub fn kill(&self, key: &str) -> bool {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        if let Some((_, Some(pid))) = slot {
            kill_group(pid);
        }
        slot.is_some()
    }

    pub fn busy(&self, key: &str) -> bool {
        self.slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
    }

    pub fn busy_count(&self) -> usize {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

struct SlotGuard<'a> {
    procs: &'a Procs,
    key: &'a str,
    token: u64,
    turns: Option<&'a TurnSink>,
    home: &'a Path,
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        if let Some(sink) = self.turns {
            let _ = sink(TurnEdge::End {
                home: self.home,
                token: self.token,
            });
        }
        self.procs.release(self.key, self.token);
    }
}

pub struct DelegateBrain {
    run: Run,
    procs: Procs,
    prompts: PathBuf,
    gateway: Option<PathBuf>,
    turns: Option<TurnSink>,
}

pub enum TurnEdge<'a> {
    Begin {
        home: &'a Path,
        start: TurnStart<'a>,
    },
    Brain {
        home: &'a Path,
        token: u64,
        pid: u32,
    },
    Read {
        home: &'a Path,
        token: u64,
        marks: &'a mut RunMarks,
    },
    End {
        home: &'a Path,
        token: u64,
    },
}

pub type TurnSink = Arc<dyn Fn(TurnEdge<'_>) -> Result<(), String> + Send + Sync>;

impl DelegateBrain {
    pub fn new(run: Run, procs: Procs, prompts: PathBuf) -> DelegateBrain {
        DelegateBrain {
            run,
            procs,
            prompts,
            gateway: None,
            turns: None,
        }
    }

    pub fn with_turns(mut self, sink: TurnSink) -> DelegateBrain {
        self.turns = Some(sink);
        self
    }

    pub fn with_gateway(mut self, exe: Option<PathBuf>) -> DelegateBrain {
        self.gateway = exe;
        self
    }

    fn marks_read(&self, req: &TurnRequest<'_>, token: u64) -> RunMarks {
        let mut marks = req.guard.marks;
        if let Some(sink) = &self.turns {
            let _ = sink(TurnEdge::Read {
                home: req.home,
                token,
                marks: &mut marks,
            });
        }
        marks
    }
}

pub fn key_of(home: &Path) -> String {
    home.to_string_lossy().into_owned()
}

pub fn args_of(req: &TurnRequest<'_>, pick: &Choice, prompt: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec!["delegate".into(), pick.tool.clone()];
    let mut pair = |flag: &str, value: &str| {
        if !value.is_empty() {
            args.push(flag.into());
            args.push(value.into());
        }
    };
    pair("--model", &pick.model);
    pair("--effort", &pick.effort);
    pair("--folder", &req.home.to_string_lossy());
    if pick.account != ACTIVE_ACCOUNT {
        pair("--account", &pick.account);
    }
    pair("--session", req.resume.unwrap_or(""));
    pair("--timeout", &TURN_TIMEOUT_SECS.to_string());
    pair(PROMPT_FILE, &prompt.to_string_lossy());
    args.push("--json".into());
    args
}

pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())
}

fn refusal_of(v: &Value) -> Option<BrainEvent> {
    let error = &v["error"];
    let reason = error["reason"].as_str()?;
    if reason == NO_ROOM {
        let reset_at = error["resetsAt"].as_f64().map(|at| (at * 1000.0) as i64);
        return Some(BrainEvent::Limit { reset_at });
    }
    (error["exit"].as_i64() == Some(REFUSED.into())).then(|| BrainEvent::Refused {
        reason: reason.to_string(),
    })
}

fn refused_claim(out: &str, pick: &Choice) -> Option<BrainEvent> {
    if [AUTO, ACTIVE_ACCOUNT].contains(&pick.account.as_str()) {
        return None;
    }
    let v: Value = serde_json::from_str(out.trim()).ok()?;
    refusal_of(&v).filter(|_| v["result"].is_null())
}

pub fn events_of(out: &str, resumed: bool, now_ms: i64) -> Vec<BrainEvent> {
    let Ok(v) = serde_json::from_str::<Value>(out.trim()) else {
        return vec![BrainEvent::Failed {
            reason: "brain_output".into(),
        }];
    };
    let mut events = Vec::new();
    if let Some(refusal) = refusal_of(&v) {
        if !v["result"].is_null() {
            events.push(BrainEvent::Accepted { session: None });
        }
        events.push(refusal);
        return events;
    }
    let session = v["session"].as_str().map(str::to_string);
    let reply = v["reply"].as_str().unwrap_or("").to_string();
    let ok = v["ok"].as_bool() == Some(true);
    let error = v["error"].as_str().unwrap_or("").to_string();
    if session.is_some() || ok || !reply.is_empty() {
        events.push(BrainEvent::Accepted { session });
    }
    if let Some(t) = v["tokens"].as_u64() {
        events.push(BrainEvent::Usage { context_tokens: t });
    }
    if !reply.is_empty() {
        events.push(BrainEvent::Text(reply));
    }
    if ok {
        events.push(BrainEvent::Done);
        return events;
    }
    if let Some(hit) = quota::detect(&error) {
        let reset_at = hit.resets_in.map(|secs| now_ms + (secs * 1000.0) as i64);
        events.push(BrainEvent::Limit { reset_at });
        return events;
    }
    if resumed && error.to_lowercase().contains(LOST_SESSION) {
        events.push(BrainEvent::Lost);
        return events;
    }
    let reason = v["error"]["reason"].as_str().filter(|r| *r != JOB_FAILED);
    let reason = reason.unwrap_or("brain_failed").to_string();
    events.push(BrainEvent::Failed { reason });
    events
}

struct Events {
    all: std::vec::IntoIter<BrainEvent>,
    refused: Option<BrainEvent>,
}

impl BrainRun for Events {
    fn next(&mut self) -> Option<BrainEvent> {
        self.all.next()
    }

    fn refused(&self) -> Option<BrainEvent> {
        self.refused.clone()
    }
}

impl Spawner for DelegateBrain {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        let pick = req.pick.ok_or_else(|| "no_brain".to_string())?;
        let key = key_of(req.home);
        let token = self.procs.reserve(&key).ok_or_else(|| BUSY.to_string())?;
        let _ = std::fs::create_dir_all(&self.prompts);
        let _slot = SlotGuard {
            procs: &self.procs,
            key: &key,
            token,
            turns: self.turns.as_ref(),
            home: req.home,
        };
        if let Some(sink) = &self.turns {
            sink(TurnEdge::Begin {
                home: req.home,
                start: TurnStart {
                    token,
                    owner: req.owner,
                    tool: &pick.tool,
                    resume: req.resume,
                    guard: req.guard,
                },
            })?;
        }
        let gated = gateway::has_gate(&pick.tool);
        let guarded = match self.gateway.as_ref() {
            Some(exe) if gated => gateway::write_mcp(req.home, &exe.to_string_lossy()).is_ok(),
            _ => {
                gateway::remove_mcp(req.home);
                !gated || req.guard.marks.is_clean()
            }
        };
        if !guarded {
            return Err(GUARD_UNSET.to_string());
        }
        let prompt = self
            .prompts
            .join(format!("turn-{}-{token}.txt", std::process::id()));
        let out = match write_private(&prompt, req.prompt) {
            Ok(()) => {
                let procs = self.procs.clone();
                let started = |pid: u32| {
                    if let Some(sink) = &self.turns {
                        let _ = sink(TurnEdge::Brain {
                            home: req.home,
                            token,
                            pid,
                        });
                    }
                    procs.started(&key, token, pid)
                };
                (self.run)(&args_of(req, pick, &prompt), &started)
            }
            Err(e) => Err(e.to_string()),
        };
        let _ = std::fs::remove_file(&prompt);
        let out = out?;
        let now = crate::acting_ops::now_ms();
        let mut events = events_of(&out, req.resume.is_some(), now);
        let marks = self.marks_read(req, token);
        if !marks.is_clean() {
            events.insert(0, BrainEvent::Marks(marks));
        }
        Ok(Box::new(Events {
            all: events.into_iter(),
            refused: refused_claim(&out, pick),
        }))
    }

    fn stop(&self, home: &Path) -> bool {
        self.procs.kill(&key_of(home))
    }
}

pub fn process_run(exe: PathBuf, timeout_secs: u64) -> Run {
    Arc::new(move |args: &[String], started: &(dyn Fn(u32) + Sync)| {
        run_process(&exe, args, timeout_secs, started)
    })
}

fn run_process(
    exe: &Path,
    args: &[String],
    timeout_secs: u64,
    started: &(dyn Fn(u32) + Sync),
) -> Result<String, String> {
    let mut command = std::process::Command::new(exe);
    command
        .args(args)
        .env(BOT_VARIABLE, "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    started(pid);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut out = String::new();
            let _ = stdout.read_to_string(&mut out);
            let _ = tx.send(out);
        });
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() >= deadline => {
                kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                return Err("brain_timeout".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(rx
        .recv_timeout(Duration::from_secs(OUTPUT_WAIT_SECS))
        .unwrap_or_default())
}

pub fn choices_of(picks: &Value, window: &dyn Fn(&str, &str) -> Option<u64>) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    for p in picks["picks"].as_array().into_iter().flatten() {
        let tool = p["tool"].as_str().unwrap_or("").to_string();
        let model = p["model"].as_str().unwrap_or("").to_string();
        if tool.is_empty() || model.is_empty() {
            continue;
        }
        let account = if claims_account(&tool) {
            AUTO
        } else {
            p["account"].as_str().unwrap_or(ACTIVE_ACCOUNT)
        };
        let c = Choice {
            account: account.to_string(),
            effort: p["effort"].as_str().unwrap_or("").to_string(),
            window: window(&tool, &model),
            tool,
            model,
        };
        if !out.iter().any(|x| x.key() == c.key()) {
            out.push(c);
        }
    }
    out
}

pub fn hold_of(tool: &str, account: &str, model: Option<&str>, expires_secs: f64) -> Hold {
    Hold {
        tool: tool.into(),
        account: account.into(),
        model: model.map(str::to_string),
        until: (expires_secs * 1000.0) as i64,
    }
}
