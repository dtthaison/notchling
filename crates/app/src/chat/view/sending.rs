use gpui::Context;
use serde_json::Value;

use super::ChatView;
use crate::acting::{Control, Request};
use crate::actions::SendFailure;
use crate::chat::data::Session;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use notchling_locale as t;

impl ChatView {
    pub(super) fn sending_here(&self) -> bool {
        self.tools.preview_sending
            || self
                .selected
                .as_deref()
                .is_some_and(|row| self.tools.gate.busy(row))
    }

    pub(super) fn is_open_row(&self, row: &str) -> bool {
        self.selected
            .as_deref()
            .is_some_and(|open| self.tools.resolved(open) == row)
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
        if job == Job::Stop {
            self.tools.gate.unmark(row);
        }
        let asked = row.to_owned();
        let ticket = self.tools.gate.start(row, job);
        self.tools.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.tools.gate.end(ticket);
                let changes = matches!(job, Job::Pick | Job::Stop | Job::Resume | Job::NewChat);
                if changes && result.is_err() {
                    let held = view.tools.resolved(&asked);
                    view.tools.gate.unmark(&held);
                }
                done(view, result, cx);
                if job.goes_first() {
                    view.send_marked(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn composer_control(&self, cx: &mut Context<Self>) -> Control {
        match self.selected_session() {
            Some(session) => self.control_for(session, cx),
            None => Control {
                enabled: false,
                tooltip: None,
            },
        }
    }

    pub(super) fn control_for(&self, session: &Session, cx: &mut Context<Self>) -> Control {
        let gate = self.acting(cx).control();
        if let Some(control) = self.remote_control(&session.agent.id, Action::Reply) {
            return control;
        }
        if super::tool::adapter(session).hand_off(self).is_some() {
            return Control {
                enabled: true,
                tooltip: None,
            };
        }
        match super::tool::adapter(session).refusal(self, session) {
            Some(why) if why == t::chat::agy_reply_in_app() && !gate.enabled => gate,
            Some(why) => Control {
                enabled: false,
                tooltip: Some(why),
            },
            None => gate,
        }
    }

    pub(super) fn send_text(&mut self, cx: &mut Context<Self>) {
        if !self.composer_control(cx).enabled {
            return;
        }
        let Some(session) = self.selected_session().cloned() else {
            return;
        };
        let id = session.agent.id.clone();
        let files = self.reply_files(&id);
        let text = crate::chat::drops::with_attachments(self.tools.editor.read(cx).text(), &files);
        if text.is_empty() {
            return;
        }
        if self.tools.gate.removing(&id) {
            self.keep_in_box(&id, t::chat::session_action_busy(), cx);
            return;
        }
        if self.tools.starting.contains_key(&id) {
            self.mark_reply(&id, cx);
            return;
        }
        self.dispatch(session, text, true, false, cx);
    }

    pub(super) fn replace_box(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            self.tools
                .editor
                .update(cx, |editor, cx| editor.set_text(&text, cx));
            return;
        };
        self.tools.unknown_slash = None;
        self.slash_typed(&text, cx);
        self.put_draft(&id, text, cx);
        self.redraw_chrome(cx);
    }

    pub(super) fn keep_in_box(&mut self, row: &str, why: &'static str, cx: &mut Context<Self>) {
        self.tools.error = None;
        self.tools.agy_note = Some((row.to_owned(), why));
        cx.notify();
    }

    pub(super) fn mark_reply(&mut self, row: &str, cx: &mut Context<Self>) {
        let typed = self.tools.editor.read(cx).text().to_owned();
        self.put_draft(row, typed, cx);
        self.tools.error = None;
        self.tools.agy_note.take_if(|(of, _)| of == row);
        let chosen = self
            .tools
            .unknown_slash
            .as_ref()
            .is_some_and(|(of, _, anyway)| *anyway && of == row);
        if chosen {
            self.tools.gate.mark_anyway(row);
        } else {
            self.tools.gate.mark(row);
        }
        cx.notify();
    }

    pub(super) fn send_marked(&mut self, cx: &mut Context<Self>) {
        for row in self.tools.gate.free() {
            if !self.tools.starting.contains_key(&row) {
                self.send_marked_row(&row, cx);
            }
        }
    }

    fn send_marked_row(&mut self, row: &str, cx: &mut Context<Self>) {
        let anyway = self.tools.gate.anyway(row);
        self.tools.gate.unmark(row);
        let found = self
            .sessions
            .iter()
            .find(|s| s.agent.id == row)
            .or_else(|| {
                self.sessions
                    .iter()
                    .find(|s| self.tools.resolved(&s.agent.id) == row)
            });
        let Some(mut session) = found.cloned() else {
            return;
        };
        session.agent.id = row.to_owned();
        let text =
            crate::chat::drops::with_attachments(self.tools.draft(row), &self.reply_files(row));
        if text.is_empty() {
            return;
        }
        if let Some(why) = self.refusal_for(&session, &text, cx) {
            self.tools.agy_note = why.map(|why| (row.to_owned(), why));
            return;
        }
        if !super::tool::adapter(&session).state_known(self, &session) {
            self.tools.agy_note = Some((row.to_owned(), t::chat::reply_not_sent()));
            return;
        }
        if !self.is_open_row(row) && self.handled_by_the_app(&session, &text, anyway) {
            return;
        }
        let said = self.tools.error.take();
        self.dispatch(session, text, true, anyway, cx);
        if self.tools.error.is_none() {
            self.tools.error = said;
        }
    }

    fn refusal_for(
        &self,
        session: &Session,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<Option<&'static str>> {
        if self.tools.gate.removing(&session.agent.id) {
            return Some(Some(notchling_locale::chat::session_action_busy()));
        }
        let control = self.control_for(session, cx);
        if !control.enabled {
            return Some(control.tooltip);
        }
        if !text.trim_start().starts_with('/') {
            return None;
        }
        self.remote_control(&session.agent.id, Action::Slash)
            .filter(|c| !c.enabled)
            .map(|c| c.tooltip)
    }

    fn handled_by_the_app(&self, session: &Session, text: &str, anyway: bool) -> bool {
        super::tool::adapter(session).handles_here(self, session, text)
            || (!anyway && self.unknown_slash_word(session, text).is_some())
            || self.command_note_for(session, text).is_some()
    }

    pub(super) fn reply_request(&self, session: &Session, text: &str) -> Request {
        let mut target = session.clone();
        if let Some(real) = self.pending_row(&session.agent.id) {
            target.agent.id = real;
        }
        super::tool::adapter(session).send(self, &target, text)
    }
}

#[cfg(test)]
#[path = "reply_order_tests.rs"]
mod reply_order_tests;
