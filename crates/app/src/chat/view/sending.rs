use gpui::{App, Context};
use serde_json::Value;

use super::ChatView;
use crate::acting::Request;
use crate::actions::SendFailure;
use crate::chat::data::Session;
use crate::chat::outgoing::Outgoing;
use crate::chat::send_gate::Job;
use crate::phone::bridge::now_ms;

pub struct HeldReply {
    session: Session,
    text: String,
    shown: Outgoing,
}

impl ChatView {
    pub(super) fn sending_here(&self) -> bool {
        self.tools.preview_sending
            || self
                .selected
                .as_deref()
                .is_some_and(|row| self.tools.gate.busy(row))
    }

    pub(super) fn spawn_send(
        &mut self,
        row: &str,
        job: Job,
        request: Request,
        done: impl FnOnce(&mut ChatView, Result<Value, String>, &mut Context<ChatView>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.spawn_send_full(
            row,
            job,
            request,
            move |view, result, cx| done(view, result.map_err(|failure| failure.message), cx),
            cx,
        );
    }

    pub(super) fn spawn_send_full(
        &mut self,
        row: &str,
        job: Job,
        request: Request,
        done: impl FnOnce(&mut ChatView, Result<Value, SendFailure>, &mut Context<ChatView>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let actions = self.acts(cx).actions;
        let ticket = self.tools.gate.start(row, job);
        self.tools.error = None;
        let outlives_the_window = job.goes_first().then(|| cx.entity());
        cx.spawn(async move |this, cx| {
            let _view = outlives_the_window;
            let result = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.tools.gate.end(ticket);
                done(view, result, cx);
                if job.goes_first() {
                    view.send_waiting(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn keep_in_box(&mut self, row: &str, why: &'static str, cx: &mut Context<Self>) {
        self.tools.error = None;
        self.tools.agy_note = Some((row.to_owned(), why));
        cx.notify();
    }

    pub(super) fn reply_request(&self, session: &Session, text: &str) -> Request {
        let mut target = session.clone();
        if let Some(real) = self.pending_row(&session.agent.id) {
            target.agent.id = real;
        }
        super::tool::adapter(session).send(self, &target, text)
    }

    pub(super) fn hold_reply(&mut self, session: Session, text: String, cx: &mut Context<Self>) {
        let id = session.agent.id.clone();
        let mut shown = Outgoing::new(&text, &self.conversation, now_ms());
        shown.seen += self
            .tools
            .outgoing
            .get(&id)
            .map_or(0, |list| list.iter().filter(|out| out.text == text).count());
        self.tools.error = None;
        self.put_draft(&id, String::new(), cx);
        self.set_attached(&id, &[], cx);
        self.tools.gate.hold(
            &id,
            HeldReply {
                session,
                text,
                shown,
            },
        );
        cx.notify();
    }

    fn send_waiting(&mut self, cx: &mut Context<Self>) {
        for row in self.tools.gate.waiting_rows() {
            self.send_held(&row, cx);
        }
    }

    pub(super) fn return_to_box(
        &mut self,
        row: &str,
        sent: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.tools.gate.take_held(row);
        if sent.is_none() && waiting.is_empty() {
            return;
        }
        let typed = self.tools.drafts.remove(row);
        self.put_draft(row, joined(sent, waiting, typed), cx);
    }

    pub(super) fn keep_waiting_in_drafts(&mut self, cx: &mut App) {
        let rows = self.tools.gate.waiting_rows();
        if rows.is_empty() {
            return;
        }
        for row in rows {
            let waiting = self.tools.gate.take_held(&row);
            let typed = self.tools.drafts.remove(&row);
            let back = joined(None, waiting, typed);
            self.save_draft(&row, &back);
            self.tools.drafts.insert(row, back);
        }
        self.share_drafts(cx);
    }

    pub(super) fn send_held(&mut self, row: &str, cx: &mut Context<Self>) {
        if self.tools.starting.contains_key(row) {
            return;
        }
        let Some(mut held) = self.tools.gate.release(row) else {
            return;
        };
        let mut session = self
            .sessions
            .iter()
            .find(|s| s.agent.id == row)
            .cloned()
            .unwrap_or(held.session);
        session.agent.id = row.to_owned();
        let request = self.reply_request(&session, &held.text);
        held.shown.sent_at = now_ms();
        let said = self.tools.error.take();
        self.post(&session, request, held.shown, true, cx);
        self.tools.error = said;
    }

    pub(super) fn post(
        &mut self,
        session: &Session,
        request: Request,
        shown: Outgoing,
        from_box: bool,
        cx: &mut Context<Self>,
    ) {
        let id = session.agent.id.clone();
        let text = shown.text.clone();
        let queues = super::tool::adapter(session).queues();
        self.tools
            .outgoing
            .entry(id.clone())
            .or_default()
            .push(shown);
        if self.selected.as_deref() == Some(id.as_str()) {
            self.follow_sent_now(cx);
        }
        self.spawn_send_full(
            &id.clone(),
            Job::Reply,
            request,
            move |view, result, cx| view.finish_send(id, text, from_box, queues, result, cx),
            cx,
        );
    }
}

fn joined(sent: Option<String>, waiting: Vec<HeldReply>, typed: Option<String>) -> String {
    sent.into_iter()
        .chain(waiting.into_iter().map(|held| held.text))
        .chain(typed)
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
#[path = "reply_order_tests.rs"]
mod reply_order_tests;
