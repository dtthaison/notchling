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
}

#[derive(Debug, Default)]
pub struct TurnWatch {
    working: BTreeMap<String, bool>,
    primed: bool,
}

impl TurnWatch {
    pub fn step(&mut self, agents: &[Agent]) -> Vec<Ended> {
        let mut ended = Vec::new();
        let mut next = BTreeMap::new();
        for agent in agents {
            let Some(tool) = TurnTool::of(&agent.id) else {
                continue;
            };
            let working = agent.group == AgentGroup::Working;
            let was_working = self.working.get(&agent.id) == Some(&true);
            if self.primed
                && was_working
                && agent.group == AgentGroup::Completed
                && !agent.cwd.is_empty()
            {
                ended.push(Ended {
                    row: agent.id.clone(),
                    tool,
                    cwd: agent.cwd.clone(),
                });
            }
            let held = was_working && agent.group == AgentGroup::NeedsInput;
            if next.len() < MAX_WATCHED {
                next.insert(agent.id.clone(), working || held);
            }
        }
        self.working = next;
        self.primed = true;
        ended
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

pub fn codex_turn_tokens(rollout_tail: &str) -> Option<u64> {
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
    Some(in_turn?.saturating_sub(at_start.unwrap_or(0)))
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
