use std::path::Path;
use std::sync::Arc;

use notchling_events::kinds::bots::GuardStep;
use notchling_work::bots::personal::recall::Recall;
use notchling_work::bots::personal::session_marks::{LoggedTurn, MarkKey, SessionMarks};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::turns::Turn;
use notchling_work::bots::personal::BotHome;

use super::super::PersonalOps;
use crate::bots_broker::Broker;

pub(crate) struct Unsaved;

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
        from: &[MarkKey],
        resume: Option<&str>,
    ) -> Result<RunMarks, Unsaved> {
        let marks = self.marks.of(from);
        let outside = RunMarks {
            private: false,
            ..marks
        };
        let read = || Recall::new(&self.home).note_read(&turn.id, &outside.marks(), turn.started);
        if self.marks.start(&turn.id, resume, marks).is_ok() && read().is_ok() {
            return Ok(marks);
        }
        self.log(GuardStep::StartRefused);
        Err(Unsaved)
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
