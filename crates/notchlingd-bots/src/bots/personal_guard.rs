use std::path::Path;
use std::sync::Arc;

use notchling_events::kinds::bots::GuardStep;
use notchling_work::bots::personal::brain::Choice;
use notchling_work::bots::personal::gateway;
use notchling_work::bots::personal::recall::Recall;
use notchling_work::bots::personal::session_marks::{LoggedTurn, MarkKey, SessionMarks};
use notchling_work::bots::personal::taint::{RunMarks, GUARD_NO_TOOL};
use notchling_work::bots::personal::turns::{BrainEvent, BrainRun, Spawner, Turn, TurnRequest};
use notchling_work::bots::personal::BotHome;

use super::super::PersonalOps;
use crate::bots_broker::Broker;

pub(crate) struct Unsaved;

struct NoGate;

impl BrainRun for NoGate {
    fn next(&mut self) -> Option<BrainEvent> {
        None
    }

    fn refused(&self) -> Option<BrainEvent> {
        Some(BrainEvent::Refused {
            reason: GUARD_NO_TOOL.to_string(),
        })
    }
}

pub(crate) fn has_no_gate(pick: Option<&Choice>) -> bool {
    pick.is_some_and(|pick| !gateway::has_gate(&pick.tool))
}

pub(super) fn begin(
    spawner: &dyn Spawner,
    req: &TurnRequest<'_>,
) -> Result<Box<dyn BrainRun>, String> {
    if req.guard.marks.private && has_no_gate(req.pick) {
        return Ok(Box::new(NoGate));
    }
    spawner.start(req)
}

pub(crate) struct Guard {
    home: BotHome,
    marks: SessionMarks,
    broker: Option<Arc<Broker>>,
}

impl Guard {
    fn new(data: &Path, home: &BotHome, broker: Option<Arc<Broker>>) -> Guard {
        Guard {
            home: home.clone(),
            marks: SessionMarks::new(&data.join("bots"), home.organization(), home.bot()),
            broker,
        }
    }

    fn log(&self, step: GuardStep) {
        if let Some(broker) = &self.broker {
            broker.guard_unsaved(step);
        }
    }

    pub(super) fn tidy(&self, log: &[LoggedTurn], running: &str) {
        if self.marks.tidy(log, running).is_err() {
            self.log(GuardStep::CleanUpFailed);
        }
    }

    pub(super) fn start(
        &self,
        turn: &Turn,
        (from, notes): (&[MarkKey], RunMarks),
        resume: Option<&str>,
    ) -> Result<RunMarks, Unsaved> {
        let marks = self.marks.of(from).and(notes);
        let saved = if has_no_gate(turn.pick.as_ref()) {
            marks.and(RunMarks::OUTSIDE)
        } else {
            marks
        };
        let kept = self.marks.start(&turn.id, resume, saved).is_ok();
        if kept && self.note_read(turn, marks) {
            return Ok(marks);
        }
        self.log(GuardStep::StartRefused);
        Err(Unsaved)
    }

    pub(super) fn not_taken(&self, turn: &str) {
        let unmarked = self.marks.start(turn, None, RunMarks::default()).is_ok();
        let unread = Recall::new(&self.home).forget_reads(&[turn]).is_ok();
        if !(unmarked && unread) {
            self.log(GuardStep::CleanUpFailed);
        }
    }

    pub(super) fn told(
        &self,
        turn: &Turn,
        resume: Option<&str>,
        marks: RunMarks,
    ) -> Result<(), Unsaved> {
        if marks.is_clean() {
            return Ok(());
        }
        let kept = self.marks.start(&turn.id, resume, marks).is_ok();
        if kept && self.note_read(turn, marks) {
            return Ok(());
        }
        self.log(GuardStep::TextWithheld);
        Err(Unsaved)
    }

    fn note_read(&self, turn: &Turn, marks: RunMarks) -> bool {
        Recall::new(&self.home)
            .note_read(&turn.id, &marks.marks(), turn.started)
            .is_ok()
    }

    pub(crate) fn leaves(&self, turn: &str, resume: Option<&str>) -> Result<(), Unsaved> {
        self.marks.leave(turn, resume).map_err(|_| {
            self.log(GuardStep::StartRefused);
            Unsaved
        })
    }

    pub(crate) fn is_back(&self, turn: &str, resume: Option<&str>) {
        if self.marks.back(turn, resume).is_err() {
            self.log(GuardStep::CleanUpFailed);
        }
    }

    pub(crate) fn is_lost(&self, turn: &str, resume: Option<&str>) {
        let session = resume.map(|s| MarkKey::Session(s.to_string()));
        let kept = session.is_none_or(|key| self.marks.add(&key, RunMarks::OUTSIDE).is_ok());
        if kept {
            self.is_back(turn, resume);
        }
    }

    pub(super) fn opened(&self, turn: &str, session: &str) {
        if self.marks.bind(turn, session).is_err() {
            self.log(GuardStep::SessionUnmarked);
        }
    }

    pub(crate) fn of(&self, keys: &[MarkKey]) -> RunMarks {
        self.marks.of(keys)
    }
}

impl PersonalOps {
    pub(crate) fn guard_of(&self, home: &BotHome) -> Guard {
        Guard::new(&self.data, home, self.broker.get().cloned())
    }
}
