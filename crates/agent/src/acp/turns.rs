use super::out::Out;
use super::server::{Msg, State, FAILED, INVALID_PARAMS};
use super::wire;
use crate::run::{Event, Mailbox, Outcome, Session};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) struct Turns<'a> {
    pub(super) state: &'a Arc<State>,
    pub(super) id: &'a str,
    pub(super) mailbox: &'a Mailbox,
    pub(super) window: u64,
    pub(super) echo: &'a dyn Fn(Event<'_>),
    pub(super) roaming: bool,
}

impl Turns<'_> {
    pub(super) fn handle(&self, session: &mut Session, msg: Msg) -> bool {
        let Msg::Request {
            id: rpc,
            method,
            params,
            cancel,
            out,
        } = msg
        else {
            return !matches!(msg, Msg::Exit);
        };
        match (method.as_str(), cancel) {
            ("session/prompt", Some(flag)) => {
                self.state.begin();
                let text = wire::prompt_text(&params);
                let outbox = wire::outbox_of(&params).map(str::to_string);
                if let Some(outbox) = &outbox {
                    if let Some(live) = self.state.live().as_mut() {
                        live.seen
                            .insert(outbox.clone(), format!("u{}", session.turns() + 1));
                    }
                }
                let outcome = session.run_with_outbox(&text, outbox.as_deref(), &flag, &mut |e| {
                    (self.echo)(e);
                    wire::event(&self.here(&out), self.id, self.window, e)
                });
                self.state.finish(
                    || self.mailbox.has_pending(),
                    self.ended_note(Some(&outcome)),
                    || answer(&out, &rpc, &outcome),
                );
            }
            ("session/compact", Some(flag)) => self.compact(session, &rpc, &params, &flag, &out),
            ("initialize", _) => out.respond(&rpc, wire::initialize()),
            _ => out.respond_error(
                &rpc,
                INVALID_PARAMS,
                "One session runs in this process: it is already open.",
            ),
        }
        true
    }

    pub(super) fn drain(&self, session: &mut Session, out: &Out) -> bool {
        let mut ran = false;
        while let Some(flag) = self.state.begin_queued() {
            ran = true;
            let outcome = session.run_next(&flag, &mut |e| {
                (self.echo)(e);
                wire::event(&self.here(out), self.id, self.window, e)
            });
            self.ended(outcome.as_ref());
        }
        ran
    }

    pub(super) fn here(&self, out: &Out) -> Out {
        match self.roaming {
            true => self.state.listener().unwrap_or_else(Out::silent),
            false => out.clone(),
        }
    }

    fn ended_note(&self, outcome: Option<&Outcome>) -> Value {
        match outcome {
            Some(outcome) => json!({
                "sessionId": self.id,
                "stopReason": wire::stop_reason(outcome.stop),
                "error": outcome.error,
                "usage": wire::usage(outcome),
            }),
            None => json!({"sessionId": self.id, "stopReason": "cancelled", "error": null}),
        }
    }

    pub(super) fn ended(&self, outcome: Option<&Outcome>) {
        self.state.finish(
            || self.mailbox.has_pending(),
            self.ended_note(outcome),
            || {},
        );
    }
}

fn answer(out: &Out, rpc: &Value, outcome: &Outcome) {
    match outcome.stop {
        crate::run::Stop::Error => out.respond_error(
            rpc,
            FAILED,
            outcome.error.as_deref().unwrap_or("The turn failed."),
        ),
        _ => out.respond(
            rpc,
            json!({
                "stopReason": wire::stop_reason(outcome.stop),
                "usage": wire::usage(outcome),
            }),
        ),
    }
}
