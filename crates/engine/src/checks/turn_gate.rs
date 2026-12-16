use super::gate::{GateBook, Outcome, ProjectGate};
use super::runner::RunResult;
use super::turn_end::TurnTool;
use crate::contract::Tool;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const METHOD: &str = "_notchling/gate";
pub const META: &str = "turnGate";

pub fn offered(params: &serde_json::Value) -> bool {
    params
        .get("_meta")
        .and_then(|meta| meta.get(META))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}
pub const MAX_CHANGED: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateTool {
    Claude,
    Codex,
    Antigravity,
    Notchling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateMode {
    Blocking,
    AfterTurn,
    None,
}

impl GateMode {
    pub fn as_str(self) -> &'static str {
        match self {
            GateMode::Blocking => "blocking",
            GateMode::AfterTurn => "after_turn",
            GateMode::None => "none",
        }
    }
}

impl GateTool {
    pub const ALL: [GateTool; 4] = [
        GateTool::Claude,
        GateTool::Codex,
        GateTool::Antigravity,
        GateTool::Notchling,
    ];

    pub fn of(row_id: &str) -> Option<GateTool> {
        Tool::of_row(row_id).map(|tool| match tool {
            Tool::Claude => GateTool::Claude,
            Tool::Codex => GateTool::Codex,
            Tool::Antigravity => GateTool::Antigravity,
            Tool::Notchling => GateTool::Notchling,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GateTool::Claude => "claude",
            GateTool::Codex => "codex",
            GateTool::Antigravity => "antigravity",
            GateTool::Notchling => "notchling",
        }
    }

    pub fn row_prefix(self) -> &'static str {
        match self {
            GateTool::Claude => Tool::Claude.row_prefix(),
            GateTool::Codex => Tool::Codex.row_prefix(),
            GateTool::Antigravity => Tool::Antigravity.row_prefix(),
            GateTool::Notchling => Tool::Notchling.row_prefix(),
        }
    }

    pub fn turn_tool(self) -> Option<TurnTool> {
        match self {
            GateTool::Codex => Some(TurnTool::Codex),
            GateTool::Antigravity => Some(TurnTool::Antigravity),
            GateTool::Claude | GateTool::Notchling => None,
        }
    }

    pub fn mode(self) -> GateMode {
        match self {
            GateTool::Claude | GateTool::Notchling => GateMode::Blocking,
            GateTool::Codex | GateTool::Antigravity => GateMode::AfterTurn,
        }
    }

    pub fn mode_in(self, gate: &ProjectGate) -> GateMode {
        match self.turn_tool() {
            Some(tool) if !gate.feedback.contains(&tool) => GateMode::None,
            _ => self.mode(),
        }
    }
}

pub fn modes(gate: Option<&ProjectGate>) -> Value {
    let mut out = Map::new();
    for tool in GateTool::ALL {
        let mode = gate.map_or(tool.mode(), |g| tool.mode_in(g));
        out.insert(tool.as_str().to_string(), Value::from(mode.as_str()));
    }
    Value::Object(out)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEnd {
    pub provider: GateTool,
    pub session: String,
    pub project: String,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub retry: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum TurnVerdict {
    Pass,
    Fail {
        feedback: String,
        attempt: u32,
        max: u32,
    },
}

impl TurnVerdict {
    pub fn of(outcome: &Outcome, max: u32) -> TurnVerdict {
        match outcome {
            Outcome::Block {
                reason, attempt, ..
            } => TurnVerdict::Fail {
                feedback: reason.clone(),
                attempt: *attempt,
                max,
            },
            Outcome::Pass(_) | Outcome::GaveUp { .. } => TurnVerdict::Pass,
        }
    }

    pub fn again(&self) -> Option<&str> {
        match self {
            TurnVerdict::Fail {
                feedback,
                attempt,
                max,
            } if attempt < max && !feedback.trim().is_empty() => Some(feedback),
            _ => None,
        }
    }

    pub fn parse(value: &Value) -> TurnVerdict {
        serde_json::from_value(value.clone()).unwrap_or(TurnVerdict::Pass)
    }
}

pub trait TurnGate: Send + Sync {
    fn ended(&self, end: &TurnEnd) -> TurnVerdict;
}

pub fn judge(
    book: &mut GateBook,
    end: &TurnEnd,
    result: &RunResult,
    max: u32,
) -> (Outcome, TurnVerdict) {
    let outcome = match book.begin(&end.session, end.retry, max) {
        Some(why) => Outcome::Pass(why),
        None => book.record(&end.session, result, max),
    };
    let verdict = TurnVerdict::of(&outcome, max);
    (outcome, verdict)
}

#[cfg(test)]
#[path = "turn_gate_tests.rs"]
mod turn_gate_tests;
