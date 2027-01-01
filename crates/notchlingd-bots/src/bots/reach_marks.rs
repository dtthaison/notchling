use notchling_work::bots::personal::brain::Choice;
use notchling_work::bots::personal::gateway::has_gate;
use notchling_work::bots::personal::reach::{event_json, told_marks};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::turns::{BrainEvent, TurnRequest};
use serde_json::{json, Value};

use crate::bots_checks::Fleet;
use crate::cluster_workspace::NODE_BOT_STATUS;

pub(crate) const MARKS_UNKNOWN: &str = "marks_unknown";
pub(super) const TIMED_OUT: &str = "brain_timeout";
const CRASHED: &str = "crashed";
const NOT_ASKED: &str = "not_asked";
const AFTER_THE_RUN: [&str; 4] = [TIMED_OUT, CRASHED, "brain_failed", "brain_output"];

fn gated(pick: Option<&Choice>) -> bool {
    pick.is_none_or(|pick| has_gate(&pick.tool))
}

pub(super) fn known_by(fleet: &dyn Fleet, node: &str, req: &TurnRequest<'_>) -> Result<(), String> {
    if req.guard.marks.is_clean() || !gated(req.pick) {
        return Ok(());
    }
    let known = match fleet.call(node, NODE_BOT_STATUS, json!({"marks": true})) {
        Ok(reply) if reply["marks"] == json!(true) => return Ok(()),
        Ok(_) => MARKS_UNKNOWN.to_string(),
        Err(e) => match e.data.as_ref().and_then(|d| d["reason"].as_str()) {
            Some("bad_job") => MARKS_UNKNOWN.to_string(),
            Some(reason) => reason.to_string(),
            None => NOT_ASKED.to_string(),
        },
    };
    Err(known)
}

pub(super) fn sent_with(args: &Value, pick: Option<&Choice>) -> RunMarks {
    match args.get("marks") {
        Some(marks) => told_marks(marks),
        None if pick.is_some_and(|pick| has_gate(&pick.tool)) => RunMarks::GUARDED,
        None => RunMarks::default(),
    }
}

pub(super) fn crashed(sent: RunMarks) -> [Value; 2] {
    let failed = BrainEvent::Failed {
        reason: CRASHED.to_string(),
    };
    [BrainEvent::Marks(sent.and(RunMarks::OUTSIDE)), failed].map(|event| event_json(&event))
}

fn may_have_read(event: &BrainEvent) -> bool {
    match event {
        BrainEvent::Limit { .. } | BrainEvent::Refused { .. } | BrainEvent::Lost => false,
        BrainEvent::Failed { reason } => AFTER_THE_RUN.contains(&reason.as_str()),
        _ => true,
    }
}

pub(super) enum Told {
    Pass,
    Skip,
    First(RunMarks),
}

pub(super) struct Teller {
    unknown: Option<RunMarks>,
    told: bool,
}

impl Teller {
    pub(super) fn new(pick: Option<&Choice>, sent: RunMarks) -> Teller {
        Teller {
            unknown: gated(pick).then_some(sent.and(RunMarks::OUTSIDE)),
            told: false,
        }
    }

    pub(super) fn hear(&mut self, event: &BrainEvent) -> Told {
        let first = !std::mem::replace(&mut self.told, true);
        match (event, self.unknown) {
            (BrainEvent::Marks(marks), _) if marks.is_clean() => Told::Skip,
            (BrainEvent::Marks(_), _) => Told::Pass,
            (_, Some(marks)) if first && may_have_read(event) => Told::First(marks),
            _ => Told::Pass,
        }
    }
}
