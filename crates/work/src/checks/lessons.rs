use super::catalogue::item_def;
use super::model::{ItemState, Scorecard, Stack};
use super::upgrades::{first_rev, item_state, jobs, stack_of, unsure, Job};
use crate::bots::verify::plain;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub const FILE: &str = "checks/lessons.json";
pub const MAX_REASON: usize = 200;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Off {
    pub project: String,
    pub lesson: String,
    #[serde(default = "first_rev")]
    pub rev: u32,
    pub reason: String,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_agent: bool,
}

impl Off {
    pub fn holds(&self, job: &Job) -> bool {
        self.rev >= job.rev
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    On,
    Offered,
    Off,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    pub job: &'static Job,
    pub state: State,
    pub off: Option<Off>,
    pub unread: Option<String>,
}

pub fn reason(text: &str) -> Option<String> {
    Some(plain(text, MAX_REASON)).filter(|reason| !reason.is_empty())
}

pub fn state(job: &Job, card: &Scorecard, off: Option<&Off>) -> Option<State> {
    let found = item_state(job, card);
    let whole = !card.files_cut || item_def(&job.item).is_some_and(|def| def.repo);
    Some(match found {
        ItemState::NotApplicable => return None,
        ItemState::Present if whole => State::On,
        _ if off.is_some_and(|off| off.holds(job)) => State::Off,
        _ if card.files_cut || unsure(job, card).is_some() => State::Unknown,
        _ => State::Offered,
    })
}

fn lesson(job: &'static Job, state: State, off: Option<&Off>) -> Lesson {
    Lesson {
        job,
        state,
        off: off.filter(|_| state != State::On).cloned(),
        unread: None,
    }
}

pub fn of_card(card: &Scorecard, offs: &[Off]) -> Vec<Lesson> {
    let row = |job: &'static Job| {
        let off = offs.iter().find(|off| off.lesson == job.id);
        let state = state(job, card, off)?;
        let unread = unsure(job, card).filter(|_| state == State::Unknown);
        Some(Lesson {
            unread: unread.map(str::to_string),
            ..lesson(job, state, off)
        })
    };
    jobs().iter().filter_map(row).collect()
}

pub fn unread(stacks: &[Stack], offs: &[Off]) -> Vec<Lesson> {
    let fits = |job: &&Job| match stack_of(job) {
        Some(Some(stack)) => stacks.contains(&stack),
        any => any.is_some(),
    };
    let row = |job: &'static Job| {
        let off = offs.iter().find(|off| off.lesson == job.id);
        let state = match off.is_some_and(|off| off.holds(job)) {
            true => State::Off,
            false => State::Unknown,
        };
        lesson(job, state, off)
    };
    jobs().iter().filter(fits).map(row).collect()
}

pub struct Offs {
    path: PathBuf,
}

impl Offs {
    pub fn new(data_dir: &Path) -> Offs {
        Offs {
            path: data_dir.join(FILE),
        }
    }

    fn hold(&self) -> MutexGuard<'_, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self) -> Result<Vec<Off>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))
    }

    fn write(&self, rows: &[Off]) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for lessons".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn of(&self, project: &str) -> Result<Vec<Off>, String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        rows.retain(|off| off.project == project);
        Ok(rows)
    }

    pub fn set(&self, off: Off) -> Result<Option<Off>, String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        let this = |was: &Off| was.project == off.project && was.lesson == off.lesson;
        let was = rows.iter().find(|was| this(was)).cloned();
        rows.retain(|was| !this(was));
        rows.push(off);
        self.write(&rows)?;
        Ok(was)
    }

    pub fn remove(&self, project: &str, lesson: &str) -> Result<Option<Off>, String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        let this = |off: &Off| off.project == project && off.lesson == lesson;
        let Some(at) = rows.iter().position(this) else {
            return Ok(None);
        };
        let was = rows.remove(at);
        self.write(&rows)?;
        Ok(Some(was))
    }
}

#[cfg(test)]
#[path = "lessons_tests.rs"]
mod lessons_tests;
