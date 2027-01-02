use super::book::words_in;
use super::world::{Crash, Moment, Shared, JOBS, ROWS};
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use crate::outbox_courier::ClaudeCourier;
use crate::outbox_ops::{Press, SendArgs};
use notchling_engine::outbox::{Row, State, Via};
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Names {
    Id,
    Shown,
    First,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Crash,
    Quit,
    Send(usize),
    TakeBack(usize),
    Remove(u8, Names),
    Edit(u8, Names),
    Hold(u8, bool),
    Press(u8),
    Discard(usize),
    Stop(usize),
    Dies(usize, bool),
    TurnEnds(usize),
    UserTypes(usize),
}

impl Shared {
    fn row(&self, pick: u8) -> Option<Row> {
        let mut book = self.book.lock().unwrap();
        book.notes_the_unsure(&self.store, &JOBS);
        drop(book);
        let rows = self.store.list(None).unwrap();
        let at = usize::from(pick).checked_rem(rows.len())?;
        rows.into_iter().nth(at)
    }

    pub(super) fn notes_the_words(&self) {
        let mut own = self.own.lock().unwrap();
        for row in self.store.list(None).unwrap() {
            if row.state != State::Sending {
                own.insert(row.id, row.text);
            }
        }
    }

    fn named(&self, row: &Row, names: Names) -> (Vec<String>, Option<String>) {
        let all = words_in(&row.text);
        let first = all[..1].to_vec();
        match names {
            Names::Id if row.state == State::Sending => {
                let own = self.own.lock().unwrap().get(&row.id).cloned();
                (own.map_or(first, |own| words_in(&own)), None)
            }
            Names::Id => (all, None),
            Names::Shown => (all, Some(row.text.clone())),
            Names::First => (first.clone(), first.into_iter().next()),
        }
    }

    fn at<T>(&self, job: &str, then: impl FnOnce() -> T) -> T {
        let n = JOBS.iter().position(|own| *own == job).unwrap();
        let before = self.on.swap(n, Ordering::SeqCst);
        let done = then();
        self.on.store(before, Ordering::SeqCst);
        done
    }

    fn calls(&self, job: &str, op: &str, args: &Value) -> Result<Value, ApiError> {
        self.at(job, || self.daemon().r.ops.call(&app(), op, args))
    }

    pub(super) fn user_sends(&self, n: usize) {
        let words = self.book.lock().unwrap().next_words();
        let sent = self.daemon().r.ops.send(&SendArgs {
            id: ROWS[n].into(),
            text: words.clone(),
            clear_box: false,
            options: None,
            via: Via::Chat,
        });
        let row = sent.unwrap();
        self.book.lock().unwrap().sent(n, &row, &words, false);
    }

    fn user_removes(&self, pick: u8, names: Names) {
        let Some(row) = self.row(pick) else {
            return;
        };
        let (named, from) = self.named(&row, names);
        let mut args = json!({"id": row.id});
        if let Some(from) = from {
            args["from"] = json!(from);
        }
        if self.calls(&row.session, ops::OUTBOX_REMOVE, &args).is_ok() {
            let n = JOBS.iter().position(|job| *job == row.session).unwrap();
            let inside = self.words_inside(n);
            let mut book = self.book.lock().unwrap();
            book.taken_away(&named, row.state, &inside);
        }
    }

    fn user_edits(&self, pick: u8, names: Names) {
        let Some(row) = self.row(pick) else {
            return;
        };
        let (named, from) = self.named(&row, names);
        let words = self.book.lock().unwrap().next_words();
        let mut args = json!({"id": row.id, "text": words});
        if let Some(from) = from {
            args["from"] = json!(from);
        }
        if self.calls(&row.session, ops::OUTBOX_EDIT, &args).is_ok() {
            let n = JOBS.iter().position(|job| *job == row.session).unwrap();
            let inside = self.words_inside(n);
            let mut book = self.book.lock().unwrap();
            book.taken_away(&named, row.state, &inside);
            book.sent(n, &row, &words, true);
        }
    }

    fn user_holds(&self, pick: u8, on: bool) {
        if let Some(row) = self.row(pick) {
            let args = json!({"id": row.id, "on": on});
            let _ = self.calls(&row.session, ops::OUTBOX_HOLD, &args);
        }
    }

    fn user_takes_back(&self, n: usize) {
        if self.taking.swap(true, Ordering::SeqCst) {
            return;
        }
        let in_queue = self.last_in_queue(n);
        let rows = self.store.list(Some(JOBS[n])).unwrap();
        let waits =
            |row: &Row| matches!(row.state, State::Queued | State::Waiting | State::Sending);
        let newest = rows.into_iter().rev().find(waits);
        let args = json!({"id": ROWS[n]});
        let acting = self.daemon().r.acting.clone();
        let answer = self.at(JOBS[n], || {
            acting.call(&app(), ops::SESSION_TAKE_BACK, &args)
        });
        self.taking.store(false, Ordering::SeqCst);
        if !answer.is_ok_and(|said| said["taken"] == json!(true)) {
            return;
        }
        let taken = match newest {
            Some(row) => Some((row.text, row.state)),
            None => in_queue.map(|text| (text, State::Queued)),
        };
        if let Some((text, state)) = taken {
            let inside = self.words_inside(n);
            let mut book = self.book.lock().unwrap();
            book.taken_away(&words_in(&text), state, &inside);
        }
    }

    fn user_discards(&self, n: usize) {
        let mut book = self.book.lock().unwrap();
        book.notes_the_unsure(&self.store, &JOBS);
        drop(book);
        let rows = self.store.list(Some(JOBS[n])).unwrap();
        let args = json!({"session": ROWS[n]});
        if self.calls(JOBS[n], ops::OUTBOX_DISCARD, &args).is_ok() {
            let inside = self.words_inside(n);
            let mut book = self.book.lock().unwrap();
            for row in rows.iter().filter(|row| row.state != State::Sending) {
                match row.earlier {
                    Some(_) => book.hidden(&words_in(&row.text), &inside),
                    None => book.taken_away(&words_in(&row.text), row.state, &inside),
                }
            }
        }
    }

    fn presses_on(&self, row: &Row) {
        let args = json!({"id": row.id, "clear_box": true, "resume": true});
        let before = self.presses.lock().unwrap().replace(row.id.clone());
        let done = self.calls(&row.session, ops::OUTBOX_RESEND, &args);
        *self.presses.lock().unwrap() = before;
        if done.is_ok() {
            let mut book = self.book.lock().unwrap();
            book.sent_again(&words_in(&row.text), row.state);
        }
    }

    pub(super) fn user_presses(&self, pick: u8, twice: bool) {
        let Some(row) = self.row(pick) else {
            return;
        };
        self.twice.store(twice, Ordering::SeqCst);
        self.presses_on(&row);
        if self.twice.swap(false, Ordering::SeqCst) {
            self.presses_on(&row);
        }
    }

    pub(super) fn user_sends_from_the_card(&self, pick: u8) {
        let Some(row) = self.row(pick) else {
            return;
        };
        let sent = self.at(&row.session, || {
            let press = crate::outbox_ops::Press::Card(None);
            let ops = self.daemon().r.ops.clone();
            ops.resend_row(&row.id, &row.digest(), press)
        });
        if sent.is_ok() {
            let mut book = self.book.lock().unwrap();
            book.sent_again(&words_in(&row.text), row.state);
        }
    }

    pub(super) fn user_resumes(
        &self,
        row: &Row,
        press: Press,
        courier: &Arc<ClaudeCourier>,
    ) -> Result<(), ApiError> {
        if self.twice.swap(false, Ordering::SeqCst) {
            self.presses_on(row);
        }
        let n = JOBS.iter().position(|job| *job == row.session).unwrap();
        if press == Press::Button {
            self.with(n, |life| life.pressed.insert(row.id.clone()));
        }
        courier.resume(row, press)
    }

    pub(super) fn user_stops(&self, n: usize) {
        let args = json!({"id": ROWS[n]});
        let acting = self.daemon().r.acting.clone();
        let _ = acting.call(&app(), ops::SESSION_STOP, &args);
    }

    fn the_session_is_resumed(&self, n: usize, args: &Value) {
        self.with(n, |life| life.resumed = true);
        let acting = self.daemon().r.acting.clone();
        let _ = acting.resume_session(args);
        self.with(n, |life| life.resumed = false);
    }

    pub(super) fn user_resumes_the_session(&self, n: usize) {
        self.the_session_is_resumed(n, &json!({"id": ROWS[n]}));
    }

    pub(super) fn user_moves_the_session(&self, n: usize) {
        self.the_session_is_resumed(n, &json!({"id": ROWS[n], "config_dir": null}));
    }

    pub(super) fn does(self: &Arc<Self>, deed: Deed, at: Moment) {
        match deed {
            Deed::Crash => std::panic::resume_unwind(Box::new(Crash)),
            Deed::Quit => {
                self.quits.store(true, Ordering::SeqCst);
                self.daemon().postmen.stop();
            }
            Deed::Send(n) => self.user_sends(n),
            Deed::TakeBack(n) => self.user_takes_back(n),
            Deed::Remove(pick, names) => self.user_removes(pick, names),
            Deed::Edit(pick, names) => self.user_edits(pick, names),
            Deed::Hold(pick, on) => self.user_holds(pick, on),
            Deed::Press(pick) if matches!(at, Moment::Typed | Moment::Proves) => {
                self.user_presses(pick, false)
            }
            Deed::Press(_) => {}
            Deed::Discard(n) => self.user_discards(n),
            Deed::Stop(n) if matches!(at, Moment::Looks | Moment::Wakes | Moment::Attaches) => {
                self.begins_to_stop(n)
            }
            Deed::Stop(n) => self.user_stops(n),
            Deed::Dies(n, serviced) => self.dies(n, None, serviced),
            Deed::TurnEnds(n) => self.ends_the_turn(n),
            Deed::UserTypes(n) => self.takes(n, "typed in the terminal"),
        }
    }
}
