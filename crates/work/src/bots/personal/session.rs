use super::brain::Choice;
use super::turns::{Conversation, Turn, TurnError, TurnState};

pub use super::turn_log::{CutLine, IDLE_MS};

pub const REBUILD_BUDGET: usize = 200_000;
pub const REBUILD_CAP: usize = 512 * 1024;
pub const REBUILT_NOTE: &str = "rebuilt";
pub const RENEWED_NOTE: &str = "renewed";
pub const NEAR_PERCENT: u64 = 80;
pub const BYTES_PER_TOKEN: u64 = 4;
pub const REBUILD_HEAD: &str =
    "Earlier in this conversation (from Notchling's transcript; results of earlier tool calls did not carry over):";
pub const REBUILD_CUT: &str = "(Older turns were left out.)";
pub const OWNER_LABEL: &str = "Owner";
pub const BOT_LABEL: &str = "You";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionPlan {
    Fresh,
    Resume(String),
    Rebuild {
        prompt: String,
        kept: usize,
        left: usize,
        note: &'static str,
    },
}

impl Conversation {
    pub fn new_chat(&mut self, now: i64) -> Result<(), TurnError> {
        if self.running().is_some() {
            return Err(TurnError::Busy);
        }
        let line = serde_json::to_string(&CutLine { new_chat: now })
            .map_err(|e| TurnError::Io(e.to_string()))?;
        self.append_line(line)?;
        self.cut = Some(self.turns.len());
        Ok(())
    }

    pub fn forget_turns(&mut self, first: &str, count: usize) -> Result<usize, TurnError> {
        let Some(start) = self.turns.iter().position(|t| t.id == first) else {
            return Ok(0);
        };
        let end = (start + count.max(1)).min(self.turns.len());
        if self.turns[start..end]
            .iter()
            .any(|t| t.state == TurnState::Running)
        {
            return Err(TurnError::Busy);
        }
        let ids: std::collections::HashSet<String> = self.turns[start..end]
            .iter()
            .map(|t| t.id.clone())
            .collect();
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut kept = String::new();
        for line in text.lines() {
            let gone = serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|v| {
                    v.get("id")
                        .and_then(|i| i.as_str())
                        .map(|i| ids.contains(i))
                })
                .unwrap_or(false);
            if !gone {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        let tmp = self.path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, kept)?;
        std::fs::rename(&tmp, &self.path)?;
        self.turns.drain(start..end);
        if let Some(c) = self.cut {
            if c > start {
                self.cut = Some(c - (end.min(c) - start));
            }
        }
        Ok(end - start)
    }

    pub fn current(&self, now: i64) -> &[Turn] {
        let (start, last_end) = self.segment(self.turns.len());
        if last_end.is_some_and(|e| now - e >= IDLE_MS) {
            return &self.turns[self.turns.len()..];
        }
        &self.turns[start..]
    }

    fn segment(&self, upto: usize) -> (usize, Option<i64>) {
        let mut start = 0;
        let mut last_end: Option<i64> = None;
        for (i, t) in self.turns[..upto].iter().enumerate() {
            if self.cut.is_some_and(|c| i < c) {
                start = i + 1;
                last_end = None;
                continue;
            }
            if last_end.is_some_and(|e| t.started - e >= IDLE_MS) {
                start = i;
            }
            last_end = Some(t.ended.unwrap_or(t.started).max(t.started));
        }
        (start, last_end)
    }

    pub(super) fn prior(&self, turn: &Turn) -> &[Turn] {
        let idx = self
            .turns
            .iter()
            .position(|t| t.id == turn.id)
            .unwrap_or(self.turns.len());
        let (start, last_end) = self.segment(idx);
        if last_end.is_some_and(|e| turn.started - e >= IDLE_MS) {
            return &self.turns[idx..idx];
        }
        &self.turns[start..idx]
    }

    pub fn plan_in(&self, turn: &Turn, window: Option<u64>) -> SessionPlan {
        let budget = budget_of(window);
        let plan = self.plan(turn, budget);
        let SessionPlan::Resume(session) = &plan else {
            return plan;
        };
        let used = self
            .prior(turn)
            .iter()
            .rev()
            .find(|t| t.session.as_deref() == Some(session.as_str()))
            .and_then(|t| t.context_tokens);
        match (window, used) {
            (Some(w), Some(u)) if u.saturating_mul(100) >= w.saturating_mul(NEAR_PERCENT) => {
                rebuild(self.prior(turn), turn, budget, RENEWED_NOTE)
            }
            _ => plan,
        }
    }

    pub fn plan_afresh(&self, turn: &Turn, window: Option<u64>) -> SessionPlan {
        rebuild(self.prior(turn), turn, budget_of(window), REBUILT_NOTE)
    }

    pub fn plan(&self, turn: &Turn, budget: usize) -> SessionPlan {
        let prior = self.prior(turn);
        if prior.is_empty() {
            return SessionPlan::Fresh;
        }
        let resumable = prior
            .iter()
            .rev()
            .take_while(|t| t.reason.as_deref() != Some("session_lost"))
            .find(|t| t.session.is_some())
            .filter(|t| t.config_hash == turn.config_hash)
            .filter(|t| turn.brain.is_none() || t.brain == turn.brain)
            .and_then(|t| t.session.clone());
        if let Some(s) = resumable {
            return SessionPlan::Resume(s);
        }
        rebuild(prior, turn, budget, REBUILT_NOTE)
    }

    pub fn chat_of(&self, turn: &Turn) -> String {
        self.prior(turn)
            .first()
            .map(|t| t.id.clone())
            .unwrap_or_else(|| turn.id.clone())
    }

    pub fn preface(&mut self, id: &str, text: &str) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        if text.trim().is_empty() {
            return Ok(t);
        }
        t.sent = format!("{text}\n{}", t.sent);
        self.save(t.clone())?;
        Ok(t)
    }

    pub fn scrub(&mut self, matches: &dyn Fn(&str) -> bool) -> Result<usize, TurnError> {
        let all: Vec<Turn> = self.turns.clone();
        let mut gone = 0;
        let mut plain: std::collections::HashMap<String, Turn> = std::collections::HashMap::new();
        for t in all {
            let running = t.state == TurnState::Running;
            if !running && (matches(&t.text) || matches(&t.reply)) {
                gone += self.forget_turns(&t.id, 1)?;
            } else if t.sent != t.text && matches(&t.sent) {
                let mut p = t.clone();
                p.sent = p.text.clone();
                plain.insert(p.id.clone(), p);
            }
        }
        if plain.is_empty() {
            return Ok(gone);
        }
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut kept = String::new();
        let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
        for line in text.lines() {
            let id = serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string));
            match id.and_then(|i| plain.get(&i)) {
                Some(p) => {
                    if done.insert(p.id.clone()) {
                        kept.push_str(
                            &serde_json::to_string(p).map_err(|e| TurnError::Io(e.to_string()))?,
                        );
                        kept.push('\n');
                    }
                }
                None => {
                    kept.push_str(line);
                    kept.push('\n');
                }
            }
        }
        let tmp = self.path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, kept)?;
        std::fs::rename(&tmp, &self.path)?;
        for t in self.turns.iter_mut() {
            if let Some(p) = plain.get(&t.id) {
                *t = p.clone();
            }
        }
        Ok(gone)
    }

    pub fn mark(&mut self, id: &str, note: &str) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        t.note = Some(note.to_string());
        self.save(t.clone())?;
        Ok(t)
    }

    pub fn set_media(&mut self, id: &str, media: &[String], bot: &str) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        t.media = media.to_vec();
        t.sent = super::media::with_markers(&t.sent, bot, media);
        self.save(t.clone())?;
        Ok(t)
    }

    pub fn set_brain(
        &mut self,
        id: &str,
        pick: &Choice,
        moved: Option<(String, Option<i64>)>,
    ) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        t.brain = Some(pick.key());
        t.pick = Some(pick.clone());
        match moved {
            Some((from, Some(until))) => {
                t.moved_from = Some(from);
                t.moved_until = Some(until);
            }
            Some((_, None)) => t.back = true,
            None => {}
        }
        self.note(t.clone());
        Ok(t)
    }

    pub fn pass_on(&mut self, id: &str, pick: &Choice) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        t.brain = Some(pick.key());
        t.pick = Some(pick.clone());
        t.back = false;
        t.note = None;
        self.note(t.clone());
        Ok(t)
    }

    pub fn set_signed_out(&mut self, id: &str, accounts: Vec<String>) -> Result<Turn, TurnError> {
        let mut t = self.get(id).cloned().ok_or(TurnError::NotFound)?;
        t.signed_out = accounts;
        self.save(t.clone())?;
        Ok(t)
    }

    pub fn moved_brain(&self, now: i64) -> Option<&str> {
        let shown: Vec<&Turn> = self
            .current(now)
            .iter()
            .filter(|t| t.state != TurnState::Refused)
            .collect();
        let moved = shown.iter().rposition(|t| t.moved_from.is_some())?;
        if shown[moved..].iter().any(|t| t.back) {
            return None;
        }
        shown.iter().rev().find_map(|t| t.brain.as_deref())
    }

    pub fn last_brain(&self) -> Option<&str> {
        self.turns
            .iter()
            .rev()
            .filter(|t| t.state != TurnState::Refused)
            .find_map(|t| t.brain.as_deref())
    }
}

fn entry(t: &Turn) -> Option<String> {
    if !t.active || t.reply.trim().is_empty() {
        return None;
    }
    Some(format!(
        "{OWNER_LABEL}: {}\n{BOT_LABEL}: {}\n",
        t.text.trim(),
        t.reply.trim()
    ))
}

pub fn budget_of(window: Option<u64>) -> usize {
    window
        .map(|w| (w.saturating_mul(BYTES_PER_TOKEN) / 2) as usize)
        .filter(|b| *b > 0)
        .unwrap_or(REBUILD_BUDGET)
        .min(REBUILD_CAP)
}

fn rebuild(prior: &[Turn], turn: &Turn, budget: usize, note: &'static str) -> SessionPlan {
    let entries: Vec<String> = prior.iter().filter_map(entry).collect();
    if entries.is_empty() {
        return SessionPlan::Fresh;
    }
    let mut used = 0usize;
    let mut kept: Vec<&str> = Vec::new();
    for e in entries.iter().rev() {
        if used + e.len() > budget {
            break;
        }
        used += e.len();
        kept.push(e);
    }
    kept.reverse();
    let left = entries.len() - kept.len();
    let mut prompt = String::from(REBUILD_HEAD);
    prompt.push_str("\n\n");
    if left > 0 {
        prompt.push_str(REBUILD_CUT);
        prompt.push_str("\n\n");
    }
    for e in &kept {
        prompt.push_str(e);
        prompt.push('\n');
    }
    prompt.push_str(&turn.sent);
    SessionPlan::Rebuild {
        prompt,
        kept: kept.len(),
        left,
        note,
    }
}
