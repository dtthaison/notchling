use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::home::BotHome;
use super::Pins;

pub const RESTART_LINE: &str =
    "Notchling restarted. Check whether your last action finished; do not repeat it.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    BeforeAccept,
    AfterAccept,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TurnState {
    Running,
    Answered,
    Refused,
    Interrupted,
    Parked,
    Failed,
}

impl TurnState {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnState::Running => "running",
            TurnState::Answered => "answered",
            TurnState::Refused => "refused",
            TurnState::Interrupted => "interrupted",
            TurnState::Parked => "parked",
            TurnState::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub text: String,
    pub sent: String,
    pub phase: Phase,
    pub state: TurnState,
    pub active: bool,
    #[serde(default)]
    pub reply: String,
    pub started: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub config_hash: String,
    pub soul_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_until: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<super::brain::Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<String>,
}

impl Turn {
    pub fn shown(&self) -> bool {
        self.active
    }

    pub fn visible_reply(&self) -> &str {
        if self.active {
            &self.reply
        } else {
            ""
        }
    }

    pub fn replayable(&self) -> bool {
        self.phase == Phase::BeforeAccept
            && self.state != TurnState::Running
            && self.state != TurnState::Answered
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrainEvent {
    Accepted { session: Option<String> },
    Activity,
    Text(String),
    Limit { reset_at: Option<i64> },
    Usage { context_tokens: u64 },
    Refused { reason: String },
    Lost,
    Done,
    Failed { reason: String },
}

pub struct TurnRequest<'a> {
    pub bot: &'a str,
    pub home: &'a Path,
    pub prompt: &'a str,
    pub resume: Option<&'a str>,
    pub config_hash: &'a str,
    pub pick: Option<&'a super::brain::Choice>,
    pub owner: bool,
}

pub trait BrainRun {
    fn next(&mut self) -> Option<BrainEvent>;
}

pub trait Spawner: Send + Sync {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String>;

    fn stop(&self, _home: &Path) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnError {
    Busy,
    NotFound,
    NotReplayable,
    Spawn(String),
    Io(String),
}

impl TurnError {
    pub fn code(&self) -> &'static str {
        match self {
            TurnError::Busy => "turn_running",
            TurnError::NotFound => "turn_not_found",
            TurnError::NotReplayable => "turn_not_replayable",
            TurnError::Spawn(_) => "brain_unavailable",
            TurnError::Io(_) => "io",
        }
    }
}

impl From<io::Error> for TurnError {
    fn from(e: io::Error) -> TurnError {
        TurnError::Io(e.to_string())
    }
}

pub struct Conversation {
    pub(super) path: PathBuf,
    pub(super) turns: Vec<Turn>,
    pub(super) cut: Option<usize>,
}

pub fn conversation_path(data: &Path, home: &BotHome) -> PathBuf {
    super::memory::history_dir(data, home).join("turns.jsonl")
}

impl Conversation {
    pub fn open(path: PathBuf, now: i64) -> Result<Conversation, TurnError> {
        let mut turns: Vec<Turn> = Vec::new();
        let mut cut: Option<usize> = None;
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    let Ok(t) = serde_json::from_str::<Turn>(line) else {
                        if serde_json::from_str::<super::session::CutLine>(line).is_ok() {
                            cut = Some(turns.len());
                        }
                        continue;
                    };
                    match turns.iter_mut().find(|x| x.id == t.id) {
                        Some(slot) => *slot = t,
                        None => turns.push(t),
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut c = Conversation { path, turns, cut };
        let stale: Vec<usize> = (0..c.turns.len())
            .filter(|&i| c.turns[i].state == TurnState::Running)
            .collect();
        for i in stale {
            c.turns[i].state = TurnState::Interrupted;
            c.turns[i].ended = Some(now);
            c.turns[i].reason = Some("restart".into());
            let t = c.turns[i].clone();
            c.append(&t)?;
        }
        Ok(c)
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn get(&self, id: &str) -> Option<&Turn> {
        self.turns.iter().find(|t| t.id == id)
    }

    pub fn counted_since(&self, since: i64) -> usize {
        self.turns
            .iter()
            .filter(|t| t.started >= since && t.state != TurnState::Refused)
            .count()
    }

    pub fn running(&self) -> Option<&Turn> {
        self.turns.iter().find(|t| t.state == TurnState::Running)
    }

    fn append(&self, t: &Turn) -> Result<(), TurnError> {
        let line = serde_json::to_string(t).map_err(|e| TurnError::Io(e.to_string()))?;
        self.append_line(line)
    }

    pub(super) fn append_line(&self, mut line: String) -> Result<(), TurnError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        line.push('\n');
        f.write_all(line.as_bytes())?;
        f.sync_data()?;
        Ok(())
    }

    pub(super) fn save(&mut self, t: Turn) -> Result<(), TurnError> {
        self.append(&t)?;
        self.keep(t);
        Ok(())
    }

    fn keep(&mut self, t: Turn) {
        match self.turns.iter_mut().find(|x| x.id == t.id) {
            Some(slot) => *slot = t,
            None => self.turns.push(t),
        }
    }

    pub fn begin(
        &mut self,
        id: &str,
        text: &str,
        pins: &Pins,
        now: i64,
    ) -> Result<Turn, TurnError> {
        self.begin_as(id, text, pins, now, None)
    }

    pub fn begin_as(
        &mut self,
        id: &str,
        text: &str,
        pins: &Pins,
        now: i64,
        initiator: Option<&str>,
    ) -> Result<Turn, TurnError> {
        if self.running().is_some() {
            return Err(TurnError::Busy);
        }
        let after_restart = self.turns.last().is_some_and(|t| {
            t.state == TurnState::Interrupted
                && t.phase != Phase::BeforeAccept
                && t.reason.as_deref() == Some("restart")
        });
        let sent = if after_restart {
            format!("{RESTART_LINE}\n\n{text}")
        } else {
            text.to_string()
        };
        let t = Turn {
            id: id.to_string(),
            text: text.to_string(),
            sent,
            phase: Phase::BeforeAccept,
            state: TurnState::Running,
            active: false,
            reply: String::new(),
            started: now,
            ended: None,
            session: None,
            config_hash: pins.config_hash.clone(),
            soul_version: pins.soul_version,
            reset_at: None,
            reason: None,
            initiator: initiator.map(str::to_string),
            note: None,
            brain: None,
            moved_from: None,
            moved_until: None,
            back: false,
            pick: None,
            context_tokens: None,
            media: Vec::new(),
        };
        self.save(t.clone())?;
        Ok(t)
    }

    pub fn feed(&mut self, id: &str, event: BrainEvent, now: i64) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        if t.state != TurnState::Running {
            return Ok(t);
        }
        let before = (t.phase, t.state, t.active, t.session.clone());
        match event {
            BrainEvent::Accepted { session } => {
                t.phase = Phase::AfterAccept;
                if session.is_some() {
                    t.session = session;
                }
            }
            BrainEvent::Activity => {
                if t.phase == Phase::BeforeAccept {
                    t.phase = Phase::Unknown;
                }
                t.active = true;
            }
            BrainEvent::Text(s) => {
                if t.phase == Phase::BeforeAccept {
                    t.phase = Phase::Unknown;
                }
                t.active = true;
                t.reply.push_str(&s);
            }
            BrainEvent::Usage { context_tokens } => {
                t.context_tokens = Some(context_tokens);
            }
            BrainEvent::Limit { reset_at } => {
                t.state = if t.active {
                    TurnState::Interrupted
                } else {
                    TurnState::Parked
                };
                t.reset_at = reset_at;
                t.reason = Some("limit".into());
                t.ended = Some(now);
            }
            BrainEvent::Refused { reason } => {
                t.state = if t.active {
                    TurnState::Failed
                } else {
                    TurnState::Refused
                };
                t.reason = Some(reason);
                t.ended = Some(now);
            }
            BrainEvent::Lost => {
                t.session = None;
                t.state = TurnState::Failed;
                t.reason = Some("session_lost".into());
                t.ended = Some(now);
            }
            BrainEvent::Failed { reason } => {
                t.state = TurnState::Failed;
                t.reason = Some(reason);
                t.ended = Some(now);
            }
            BrainEvent::Done => {
                t.state = TurnState::Answered;
                t.ended = Some(now);
            }
        }
        if before != (t.phase, t.state, t.active, t.session.clone()) || t.ended.is_some() {
            self.save(t.clone())?;
        } else {
            self.keep(t.clone());
        }
        Ok(t)
    }

    pub fn stop(&mut self, id: &str, now: i64) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        if t.state == TurnState::Running {
            t.state = TurnState::Interrupted;
            t.reason = Some("stopped".into());
            t.ended = Some(now);
            self.save(t.clone())?;
        }
        Ok(t)
    }

    pub fn resume_for(&self, turn: &Turn) -> Option<String> {
        self.turns
            .iter()
            .rev()
            .filter(|t| t.id != turn.id)
            .take_while(|t| t.reason.as_deref() != Some("session_lost"))
            .find(|t| t.session.is_some())
            .filter(|t| t.config_hash == turn.config_hash)
            .and_then(|t| t.session.clone())
    }

    pub fn fail(&mut self, id: &str, reason: &str, now: i64) -> Result<Turn, TurnError> {
        self.feed(
            id,
            BrainEvent::Failed {
                reason: reason.to_string(),
            },
            now,
        )
    }

    pub fn drive(
        &mut self,
        spawner: &dyn Spawner,
        home: &BotHome,
        bot: &str,
        turn: &Turn,
        clock: &dyn Fn() -> i64,
    ) -> Result<Turn, TurnError> {
        self.drive_within(
            spawner,
            home,
            bot,
            turn,
            super::session::REBUILD_BUDGET,
            clock,
        )
    }

    pub fn drive_within(
        &mut self,
        spawner: &dyn Spawner,
        home: &BotHome,
        bot: &str,
        turn: &Turn,
        budget: usize,
        clock: &dyn Fn() -> i64,
    ) -> Result<Turn, TurnError> {
        let plan = match turn.pick.as_ref().and_then(|p| p.window) {
            Some(w) => self.plan_in(turn, Some(w)),
            None => self.plan(turn, budget),
        };
        let (prompt, resume) = match &plan {
            super::session::SessionPlan::Resume(s) => (turn.sent.clone(), Some(s.clone())),
            super::session::SessionPlan::Fresh => (turn.sent.clone(), None),
            super::session::SessionPlan::Rebuild { prompt, note, .. } => {
                self.mark(&turn.id, note)?;
                (prompt.clone(), None)
            }
        };
        let req = TurnRequest {
            bot,
            home: home.root(),
            prompt: &prompt,
            resume: resume.as_deref(),
            config_hash: &turn.config_hash,
            pick: turn.pick.as_ref(),
            owner: turn.initiator.is_none(),
        };
        let mut run = match spawner.start(&req) {
            Ok(r) => r,
            Err(e) => {
                self.fail(&turn.id, "brain_unavailable", clock())?;
                return Err(TurnError::Spawn(e));
            }
        };
        while let Some(event) = run.next() {
            let last = self.feed(&turn.id, event, clock())?;
            if last.state != TurnState::Running {
                return Ok(last);
            }
        }
        self.fail(&turn.id, "brain_exited", clock())
    }

    pub fn replay(
        &mut self,
        id: &str,
        new_id: &str,
        pins: &Pins,
        now: i64,
    ) -> Result<Turn, TurnError> {
        let old = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        if !old.replayable() {
            return Err(TurnError::NotReplayable);
        }
        self.begin(new_id, &old.text, pins, now)
    }
}

pub struct FakeSpawner {
    script: std::sync::Mutex<Vec<Vec<BrainEvent>>>,
    pub prompts: std::sync::Mutex<Vec<(String, Option<String>)>>,
}

impl FakeSpawner {
    pub fn new(script: Vec<Vec<BrainEvent>>) -> FakeSpawner {
        FakeSpawner {
            script: std::sync::Mutex::new(script),
            prompts: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn sent(&self) -> Vec<(String, Option<String>)> {
        self.prompts.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

struct FakeRun(std::vec::IntoIter<BrainEvent>);

impl BrainRun for FakeRun {
    fn next(&mut self) -> Option<BrainEvent> {
        self.0.next()
    }
}

impl Spawner for FakeSpawner {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        if let Ok(mut p) = self.prompts.lock() {
            p.push((req.prompt.to_string(), req.resume.map(str::to_string)));
        }
        let mut script = self.script.lock().map_err(|_| "poisoned".to_string())?;
        if script.is_empty() {
            return Err("no script".into());
        }
        let events = script.remove(0);
        Ok(Box::new(FakeRun(events.into_iter())))
    }
}

pub struct NoBrain;

impl Spawner for NoBrain {
    fn start(&self, _req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        Ok(Box::new(FakeRun(
            vec![BrainEvent::Limit { reset_at: None }].into_iter(),
        )))
    }
}
