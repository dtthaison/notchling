use crate::sessions::{Agent, AgentGroup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_WATCHED: usize = 512;
pub const MAX_FEEDBACK: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnTool {
    Codex,
    Antigravity,
}

impl TurnTool {
    pub const ALL: [TurnTool; 2] = [TurnTool::Codex, TurnTool::Antigravity];

    pub fn of(row_id: &str) -> Option<TurnTool> {
        if row_id.starts_with("codex:") {
            Some(TurnTool::Codex)
        } else if row_id.starts_with("agy:") || row_id.starts_with("antigravity:") {
            Some(TurnTool::Antigravity)
        } else {
            None
        }
    }

    pub fn parse(word: &str) -> Option<TurnTool> {
        match word {
            "codex" => Some(TurnTool::Codex),
            "antigravity" | "agy" => Some(TurnTool::Antigravity),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TurnTool::Codex => "codex",
            TurnTool::Antigravity => "antigravity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub row: String,
    pub tool: TurnTool,
    pub cwd: String,
    pub aborted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub at: u64,
    pub aborted: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Look {
    working: bool,
    mark: Option<u64>,
}

#[derive(Debug, Default)]
pub struct TurnWatch {
    rows: BTreeMap<String, Look>,
    primed: bool,
}

impl TurnWatch {
    pub fn step(&mut self, agents: &[Agent], marks: &BTreeMap<String, Mark>) -> Vec<Ended> {
        let mut ended = Vec::new();
        let mut working_rows = BTreeMap::new();
        let mut idle_rows = BTreeMap::new();
        for agent in agents {
            let Some(tool) = TurnTool::of(&agent.id) else {
                continue;
            };
            if agent.node.is_some() {
                continue;
            }
            let before = self.rows.get(&agent.id).copied();
            let was_working = before.is_some_and(|b| b.working);
            let mark = marks.get(&agent.id).copied();
            let advanced = match (before.and_then(|b| b.mark), mark) {
                (Some(old), Some(new)) => new.at > old,
                (None, Some(_)) => before.is_some(),
                _ => false,
            };
            if self.primed
                && (was_working || advanced)
                && agent.group == AgentGroup::Completed
                && !agent.cwd.is_empty()
            {
                ended.push(Ended {
                    row: agent.id.clone(),
                    tool,
                    cwd: agent.cwd.clone(),
                    aborted: mark.is_some_and(|m| advanced && m.aborted),
                });
            }
            let held = was_working && agent.group == AgentGroup::NeedsInput;
            let look = Look {
                working: agent.group == AgentGroup::Working || held,
                mark: mark.map(|m| m.at),
            };
            if look.working {
                working_rows.insert(agent.id.clone(), look);
            } else {
                idle_rows.insert(agent.id.clone(), look);
            }
        }
        let room = MAX_WATCHED.saturating_sub(working_rows.len());
        working_rows.extend(idle_rows.into_iter().take(room));
        self.rows = working_rows;
        self.primed = true;
        ended
    }
}

pub fn last_turn_end(bytes: &[u8]) -> Option<(usize, bool)> {
    let find = |word: &str| -> Option<usize> {
        let needle = format!("\"type\":\"{word}\"");
        let n = needle.as_bytes();
        bytes.windows(n.len()).rposition(|w| w == n)
    };
    match (find("task_complete"), find("turn_aborted")) {
        (Some(done), Some(stop)) if stop > done => Some((stop, true)),
        (Some(done), _) => Some((done, false)),
        (None, Some(stop)) => Some((stop, true)),
        (None, None) => None,
    }
}

fn total_tokens(line: &serde_json::Value) -> Option<u64> {
    let payload = line.get("payload")?;
    if payload.get("type")?.as_str()? != "token_count" {
        return None;
    }
    payload
        .get("info")?
        .get("total_token_usage")?
        .get("total_tokens")?
        .as_u64()
}

pub fn codex_turn_tokens(rollout_tail: &str, from_file_start: bool) -> Option<u64> {
    let mut latest: Option<u64> = None;
    let mut at_start: Option<u64> = None;
    let mut in_turn: Option<u64> = None;
    let mut started = false;
    for raw in rollout_tail.lines() {
        let Ok(line) = serde_json::from_str::<serde_json::Value>(raw) else {
            continue;
        };
        if let Some(total) = total_tokens(&line) {
            latest = Some(total);
            in_turn = Some(total);
            continue;
        }
        if line["payload"]["type"].as_str() == Some("task_started") {
            started = true;
            at_start = latest;
            in_turn = None;
        }
    }
    if !started {
        return None;
    }
    let start = match at_start {
        Some(start) => start,
        None if from_file_start => 0,
        None => return None,
    };
    Some(in_turn?.saturating_sub(start))
}

pub fn feedback_text(summary: &str) -> String {
    let mut text = notchling_locale::inbox::checks_gate_feedback(summary);
    if text.len() > MAX_FEEDBACK {
        let mut cut = MAX_FEEDBACK;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text
}

#[cfg(test)]
#[path = "turn_end_tests.rs"]
mod turn_end_tests;
