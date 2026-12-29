use super::{run_error, AgyOps};
use crate::agy_app::NOT_SIDECAR;
use crate::outbox_ops::Pull;
use crate::outbox_runners::Delivery;
use notchling_engine::contract::channel::Ability;
use notchling_engine::tools::agy::RunError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub(super) struct Preparing(Mutex<HashMap<String, bool>>);

struct Entry<'a> {
    all: &'a Preparing,
    job: &'a str,
}

impl Preparing {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, bool>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn enter<'a>(&'a self, job: &'a str) -> Entry<'a> {
        self.lock().insert(job.to_owned(), false);
        Entry { all: self, job }
    }

    fn ask_back(&self, job: &str) -> bool {
        self.lock()
            .get_mut(job)
            .map(|asked| *asked = true)
            .is_some()
    }
}

impl Entry<'_> {
    fn asked_back(&self) -> bool {
        self.all.lock().get(self.job) == Some(&true)
    }

    fn hand_over(&self) -> bool {
        let mut all = self.all.lock();
        if all.get(self.job) == Some(&true) {
            return false;
        }
        all.remove(self.job);
        true
    }
}

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        self.all.lock().remove(self.job);
    }
}

impl AgyOps {
    pub(crate) fn deliver(&self, job: &str, session: &str, text: &str) -> Result<(), Delivery> {
        let before = crate::control_stops::stop_before_in(
            self.outbox.get().map(Arc::as_ref),
            &super::row_id(session),
        );
        let entry = self.preparing.enter(job);
        let sent = self.send_prepared(&entry, job, session, text);
        let outcome = match entry.asked_back() {
            true => Err(Delivery::Withdrawn),
            false => sent,
        };
        if matches!(outcome, Ok(()) | Err(Delivery::Cut)) {
            self.sent_to(session, before);
        }
        outcome
    }

    fn send_prepared(
        &self,
        entry: &Entry<'_>,
        job: &str,
        session: &str,
        text: &str,
    ) -> Result<(), Delivery> {
        if let Err(refused) = self.allow(Ability::Reply, false) {
            return Err(Delivery::Failed(refused.message));
        }
        if !self.acting.is_on() {
            return Err(Delivery::Busy);
        }
        if self.sidecar_chosen() {
            let link = self
                .sidecar_link()
                .map_err(|e| Delivery::Failed(e.message))?;
            return link.reply_unless(job, session, text, &|| entry.hand_over());
        }
        if self.app.is_app(session) {
            return Err(Delivery::Failed(NOT_SIDECAR.to_owned()));
        }
        let folder = self
            .folder_for(session)
            .map_err(|e| Delivery::Failed(e.message))?;
        if self.left_running(session) || self.elsewhere.check(session).is_some() {
            return Err(Delivery::Busy);
        }
        let wait = self.setup.dispatch_wait;
        let sent = self
            .runner
            .dispatch_tagged(job, session, text, &folder, wait, &|| entry.hand_over());
        let off = !self.acting.is_on();
        if off {
            self.acting_off();
        }
        match sent {
            Ok(()) if off => Err(Delivery::Cut),
            Ok(()) => Ok(()),
            Err(RunError::Pending) => Err(Delivery::Cut),
            Err(RunError::Busy | RunError::NotAllowed) => Err(Delivery::Busy),
            Err(_) if off => Err(Delivery::Busy),
            Err(RunError::TakenBack) => Err(Delivery::TakenBack),
            Err(RunError::Withdrawn) => Err(Delivery::Withdrawn),
            Err(other) => Err(Delivery::Failed(run_error(other).message)),
        }
    }

    pub(crate) fn withdraw(&self, job: &str, session: &str) -> Pull {
        if self.preparing.ask_back(job)
            || self.sidecar.get().is_some_and(|link| link.withdraw(job))
            || self.runner.withdraw(session, job)
        {
            return Pull::Done;
        }
        match self.pullable(job, session) {
            true => Pull::NotYet,
            false => Pull::Never,
        }
    }

    pub(crate) fn pullable(&self, job: &str, session: &str) -> bool {
        !self.has_prompt(job, session) && !self.sidecar.get().is_some_and(|link| link.taken(job))
    }

    pub(crate) fn picked_up(&self, jobs: &[String]) {
        if let Some(outbox) = self.outbox.get() {
            outbox.republish_picked(jobs);
        }
    }

    pub(crate) fn has_prompt(&self, job: &str, session: &str) -> bool {
        self.runner.has_prompt(session, job)
    }
}
