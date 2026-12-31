use std::collections::HashSet;

use notchling_local_api::{ApiError, Caller, Tier};
use notchling_work::bots::personal::memory::Entry;
use notchling_work::bots::personal::recall::Recall;
use notchling_work::bots::personal::session_marks::keys_of;
use notchling_work::bots::personal::taint::{RunMarks, GUARD_UNSAVED};
use notchling_work::bots::personal::threads::Threads;
use notchling_work::bots::personal::turns::{Conversation, Turn};
use notchling_work::bots::personal::BotHome;
use serde_json::{json, Value};

use super::{mem_refused, runner, turn_json, PersonalOps};

const MARKS: &str = "marks";

pub(super) fn with_marks(caller: &Caller, mut out: Value, marks: RunMarks) -> Value {
    if caller.tier != Tier::App {
        out[MARKS] = json!(marks.marks());
    }
    out
}

pub(super) fn noted(marks: Option<&[String]>) -> RunMarks {
    marks.map_or(RunMarks::GUARDED, RunMarks::from_marks)
}

fn named(list: &[Value]) -> RunMarks {
    let names: Vec<String> = list
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    RunMarks::from_marks(&names)
}

fn marks_in(out: &Value) -> RunMarks {
    let all = |marks: RunMarks, more: RunMarks| marks.and(more);
    match out {
        Value::Array(rows) => rows.iter().map(marks_in).fold(RunMarks::default(), all),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| match value.as_array() {
                Some(list) if name == MARKS => named(list),
                _ => marks_in(value),
            })
            .fold(RunMarks::default(), all),
        _ => RunMarks::default(),
    }
}

fn row(e: &Entry) -> Value {
    json!({"id": e.id, "core": e.core, "text": e.text, "from": e.from, "at": e.at})
}

impl PersonalOps {
    pub(super) fn text_given(&self, caller: &Caller, out: Value) -> Result<Value, ApiError> {
        self.marks_given(caller, marks_in(&out))?;
        Ok(out)
    }

    pub(super) fn marks_given(&self, caller: &Caller, marks: RunMarks) -> Result<(), ApiError> {
        let reader = self.reader(caller).filter(|_| !marks.is_clean());
        let Some((organization, bot)) = reader else {
            return Ok(());
        };
        let marked = match self.broker.get() {
            Some(broker) => broker
                .text_given(&organization, &bot, marks)
                .map_err(|e| e.code),
            None => Err(GUARD_UNSAVED),
        };
        let noted = marked.and_then(|_| {
            self.mark_live_runs(&organization, &bot, marks)
                .then_some(())
                .ok_or(GUARD_UNSAVED)
        });
        noted.map_err(crate::bots_gateway::withheld)
    }

    pub(super) fn is_private(&self, home: &BotHome, c: &Conversation, now: i64) -> bool {
        let chat = c.current(now);
        let noted = chat.first().map(|t| Threads::new(home).marks(&t.id));
        let noted = RunMarks::from_marks(&noted.unwrap_or_default());
        noted.private || self.guard_of(home).of(&keys_of(chat)).private
    }

    fn marks_of_turns(&self, home: &BotHome, turns: &[Turn]) -> RunMarks {
        let ids: Vec<&str> = turns.iter().map(|t| t.id.as_str()).collect();
        let mut read = Recall::new(home).read_marks(&ids);
        let mut seen = HashSet::new();
        let replied: Vec<Turn> = turns
            .iter()
            .filter(|t| !t.reply.is_empty() && seen.insert(t.session.clone()))
            .cloned()
            .collect();
        read.extend(runner::marks_of(self.fetched.get(), home, &replied));
        let saved = self.guard_of(home).of(&keys_of(turns));
        saved.and(RunMarks::from_marks(&read))
    }

    pub(super) fn turns(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .min(500) as usize;
        let (turns, current) = {
            let conv = self.conversation(&home)?;
            let c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            let from = c.turns().len().saturating_sub(limit);
            let current = c.current((self.now)()).first().map(|t| t.id.clone());
            (c.turns()[from..].to_vec(), current)
        };
        let rows: Vec<Value> = turns.iter().map(turn_json).collect();
        let marks = match caller.tier {
            Tier::App => RunMarks::default(),
            _ => self.marks_of_turns(&home, &turns),
        };
        let out = json!({"turns": rows, "currentFrom": current});
        Ok(with_marks(caller, out, marks))
    }

    pub(super) fn memory_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let mut mem = self.memory_of(&home)?;
        self.sweep(&mut mem)?;
        let foreign = mem.reconcile().map_err(|e| mem_refused(&e))?;
        let approved = |e: &Entry| with_marks(caller, row(e), e.approved_marks());
        let entries: Vec<Value> = mem.store.entries.iter().map(approved).collect();
        let waiting = |e: &Entry| with_marks(caller, row(e), noted(e.marks.as_deref()));
        let staged: Vec<Value> = mem.store.staged.iter().map(waiting).collect();
        let unknown = match foreign.is_empty() {
            true => RunMarks::default(),
            false => RunMarks::GUARDED,
        };
        let lines = entries.iter().chain(&staged);
        let marks = lines.map(marks_in).fold(unknown, RunMarks::and);
        let out =
            json!({"bot": home.bot(), "entries": entries, "staged": staged, "foreign": foreign});
        Ok(with_marks(caller, out, marks))
    }
}
