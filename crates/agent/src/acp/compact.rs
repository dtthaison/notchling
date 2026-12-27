use super::out::Out;
use super::server::{Front, Msg, FAILED};
use super::turns::Turns;
use super::wire;
use crate::run::{Session, Stop, NOTHING_EARLIER};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

impl Front {
    pub(super) fn compact(&self, id: &Value, params: &Value) {
        let mut guard = self.state.live();
        if self.matching(id, params, &mut guard).is_none() {
            return;
        }
        let claimed = self.state.claim_compaction(&self.out);
        drop(guard);
        match claimed {
            Ok(flag) => self.send(Msg::Request {
                id: id.clone(),
                method: "session/compact".into(),
                params: params.clone(),
                cancel: Some(flag),
                out: self.out.clone(),
            }),
            Err(reason) => self.refuse(id, reason),
        }
    }
}

impl Turns<'_> {
    pub(super) fn compact(
        &self,
        session: &mut Session,
        rpc: &Value,
        params: &Value,
        flag: &Arc<AtomicBool>,
        out: &Out,
    ) {
        self.state.begin();
        session.apply_pending();
        let focus = params.get("focus").and_then(Value::as_str);
        let result = session.compact_requested(focus.unwrap_or_default().trim(), flag, &mut |e| {
            (self.echo)(e);
            wire::event(&self.here(out), self.id, self.window, e)
        });
        let stopped = flag.load(Ordering::SeqCst);
        self.compaction_ended(
            session,
            &self.here(out),
            &result,
            stopped,
            || match &result {
                Ok(true) => out.respond(rpc, json!({"compacted": true})),
                Ok(false) => {
                    out.respond(rpc, json!({"compacted": false, "reason": NOTHING_EARLIER}))
                }
                Err(error) => out.respond_error(rpc, FAILED, error),
            },
        );
    }

    pub(super) fn compaction_ended(
        &self,
        session: &Session,
        heard: &Out,
        result: &Result<bool, String>,
        stopped: bool,
        answer: impl FnOnce(),
    ) {
        let compacted = matches!(result, Ok(true));
        if compacted {
            wire::context(heard, self.id, session.context_now().used, self.window);
        }
        let stop = match stopped && !compacted {
            true => Stop::Interrupted,
            false => Stop::Done,
        };
        let error = result.as_ref().err().filter(|_| !stopped);
        self.state.finish(
            || self.mailbox.has_pending(),
            json!({
                "sessionId": self.id,
                "kind": wire::COMPACTION,
                "stopReason": wire::stop_reason(stop),
                "compacted": compacted,
                "error": error,
            }),
            answer,
        );
    }
}
