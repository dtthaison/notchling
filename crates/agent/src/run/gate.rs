use super::{Event, Session};
use crate::permission::Prompter;
use crate::provider::{Message, Role};
use crate::transcript::Line;
use notchling_engine::checks::gate_limits::RETRIES_RANGE;
use notchling_engine::checks::turn_end::cap_feedback;
use notchling_engine::checks::turn_gate::{GateTool, TurnEnd, TurnGate, TurnVerdict};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const GATE_SOURCE: &str = "checks";

pub struct PrompterGate(pub Arc<dyn Prompter>);

impl TurnGate for PrompterGate {
    fn ended(&self, end: &TurnEnd) -> TurnVerdict {
        self.0.turn_gate(end).unwrap_or(TurnVerdict::Pass)
    }
}

impl<'a> Session<'a> {
    pub fn with_turn_gate(mut self, gate: Arc<dyn TurnGate>) -> Session<'a> {
        self.gate = Some(gate);
        self
    }

    pub(super) fn gate_again(
        &mut self,
        turn: u32,
        retries: &mut u32,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> bool {
        let Some(gate) = self.gate.clone() else {
            return false;
        };
        if *retries >= RETRIES_RANGE.1 {
            return false;
        }
        let end = TurnEnd {
            provider: GateTool::Notchling,
            session: self.id.clone(),
            project: self.cwd.display().to_string(),
            changed_files: Vec::new(),
            retry: *retries > 0,
        };
        let verdict = gate.ended(&end);
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let Some(feedback) = verdict.again() else {
            return false;
        };
        *retries += 1;
        let text = cap_feedback(notchling_locale::inbox::checks_gate_feedback(feedback));
        let id = format!("u{turn}-gate{retries}");
        self.log(Line::User {
            id: id.clone(),
            text: self.masker.mask(&text),
            attachments: Vec::new(),
            source: GATE_SOURCE.to_string(),
            outbox: None,
        });
        on(Event::Note {
            kind: "checks_gate",
            text: &text,
        });
        self.history
            .push(Message::new(Role::User, &text), Some(id), turn);
        true
    }
}
