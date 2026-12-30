use super::gate::{GateBook, Outcome, ProjectGate};
use super::runner::RunResult;
use super::turn_end::TurnTool;
use super::turn_gate::{GateMode, GateTool, TurnEnd, TurnVerdict};
use serde_json::{Map, Value};

pub fn mode_in(tool: GateTool, gate: &ProjectGate) -> GateMode {
    match tool.turn_tool() {
        Some(turn) if !gate.feedback.contains(&turn) => GateMode::None,
        _ => tool.mode(),
    }
}

pub fn feedback_tools() -> Vec<TurnTool> {
    GateTool::ALL
        .into_iter()
        .filter(|tool| tool.mode() == GateMode::AfterTurn)
        .filter_map(GateTool::turn_tool)
        .collect()
}

pub fn missing_feedback(gate: &ProjectGate) -> Vec<TurnTool> {
    feedback_tools()
        .into_iter()
        .filter(|tool| !gate.feedback.contains(tool))
        .collect()
}

pub fn modes(gate: Option<&ProjectGate>) -> Value {
    let mut out = Map::new();
    for tool in GateTool::ALL {
        let mode = gate.map_or(tool.mode(), |g| mode_in(tool, g));
        out.insert(tool.as_str().to_string(), Value::from(mode.as_str()));
    }
    Value::Object(out)
}

pub fn verdict_of(outcome: &Outcome, max: u32) -> TurnVerdict {
    match outcome {
        Outcome::Block {
            reason, attempt, ..
        } => TurnVerdict::Fail {
            feedback: reason.clone(),
            attempt: *attempt,
            max,
        },
        Outcome::Pass(_) | Outcome::GaveUp { .. } | Outcome::NotRun { .. } => TurnVerdict::Pass,
    }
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
    let verdict = verdict_of(&outcome, max);
    (outcome, verdict)
}

#[cfg(test)]
#[path = "turn_gate_tests.rs"]
mod turn_gate_tests;
