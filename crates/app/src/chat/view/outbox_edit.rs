use gpui::{ClipboardItem, Context};
use notchling_engine::outbox::{CHANGED, NO_MESSAGE};
use notchling_engine::sessions::Agent;
use notchling_locale as t;
use serde_json::Value;

use super::outbox_rows::{
    both, hold_due, holds_words, may_have_gone_in, settle_edit, EditEnd, Editing,
};
use super::ChatView;
use crate::acting::{Acting, Request};
use crate::actions::SendFailure;
use crate::chat::drafts::KeptEdit;
use crate::chat::outbox::Button;
use crate::chat::send_gate::Job;

impl ChatView {
    pub(super) fn outbox_press(
        &mut self,
        id: &str,
        button: Button,
        shown: &str,
        cx: &mut Context<Self>,
    ) {
        if button == Button::Edit {
            self.begin_edit(id, cx);
            return;
        }
        if button == Button::StopCommand {
            self.stop(cx);
            return;
        }
        if button == Button::ShowTerminal {
            self.open_session_terminal(cx);
            return;
        }
        if button == Button::CopyAttach {
            self.copy_attach_command(cx);
            return;
        }
        if button == Button::Dismiss {
            self.dismiss_session_dialog(cx);
            return;
        }
        if button == Button::TrustFolder {
            self.trust_wake_folder(id, cx);
            return;
        }
        let Some(session) = self.selected_session().map(|s| s.agent.outbox_key()) else {
            return;
        };
        if button == Button::Steer {
            self.steer_queued(id, &session, shown, cx);
            return;
        }
        let Some(request) = button.request(id, &session, shown) else {
            return;
        };
        if self
            .tools
            .editing
            .as_ref()
            .is_some_and(|e| e.outbox_id == id)
        {
            self.cancel_edit(cx);
        }
        if matches!(
            button,
            Button::Remove | Button::MarkAsSent | Button::TakeBack
        ) {
            self.tools.forget_outbox(id);
        }
        let row = self.selected.clone().unwrap_or_default();
        let taken = (button == Button::TakeBack).then(|| shown.to_owned());
        self.spawn_send(
            &row.clone(),
            Job::Outbox,
            request,
            move |view, result, cx| match (result, taken) {
                (Err(message), _) => view.tools.error = Some(message),
                (Ok(_), Some(text)) => view.box_taken(&row, text, cx),
                (Ok(_), None) => {}
            },
            cx,
        );
    }

    fn box_taken(&mut self, chat_row: &str, text: String, cx: &mut Context<Self>) {
        let row = self.tools.resolved(chat_row);
        let open = self.tools.editing.as_mut();
        match open.filter(|open| open.chat_row == row) {
            Some(open) => {
                open.before = both(&text, &open.before);
                self.keep_edit(cx);
            }
            None => self.put_text_back(&row, text, cx),
        }
    }

    fn trust_wake_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(agent) = self.selected_session().map(|s| s.agent.clone()) else {
            return;
        };
        let Some(folder) = self
            .source
            .outbox_rows(&agent)
            .into_iter()
            .find(|row| row.id == id)
            .and_then(|row| row.folder)
        else {
            return;
        };
        let request = Request::trust_folder(&folder, agent.config_dir.as_deref());
        self.spawn_send(
            &agent.id,
            Job::Other,
            request,
            |view, result, _| {
                if let Err(message) = result {
                    view.tools.error = Some(message);
                }
            },
            cx,
        );
    }

    fn steer_queued(&mut self, id: &str, session: &str, shown: &str, cx: &mut Context<Self>) {
        let Some(row) = self.selected_session().map(|s| s.agent.id.clone()) else {
            return;
        };
        self.steer_text(id, session, &row, shown.to_owned(), cx);
    }

    pub(super) fn steer_text(
        &mut self,
        id: &str,
        session: &str,
        chat_row: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self.tools.gate.flying(chat_row, &[Job::Outbox]) || self.tools.gate.removing(chat_row) {
            return;
        }
        if self
            .tools
            .editing
            .as_ref()
            .is_some_and(|editing| editing.chat_row == chat_row)
        {
            self.tools.error = Some(t::chat::steer_while_editing().to_owned());
            cx.notify();
            return;
        }
        let chat_row = chat_row.to_owned();
        self.tools.forget_outbox(id);
        self.spawn_send(
            &chat_row.clone(),
            Job::Outbox,
            Request::outbox_remove(id, session, &text),
            move |view, result, cx| match result {
                Ok(_) => {
                    let steer = Request::send(&chat_row, &text).with_delivery("steer");
                    view.spawn_send(
                        &chat_row.clone(),
                        Job::Outbox,
                        steer,
                        move |view, result, cx| {
                            if let Err(message) = result {
                                let typed = view.tools.drafts.remove(&chat_row).unwrap_or_default();
                                let back = if typed.is_empty() {
                                    text
                                } else {
                                    format!("{text}\n\n{typed}")
                                };
                                view.put_draft(&chat_row, back, cx);
                                view.tools.error = Some(message);
                            }
                        },
                        cx,
                    );
                }
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }

    fn copy_attach_command(&mut self, cx: &mut Context<Self>) {
        let Some(attach) = self
            .selected_session()
            .and_then(|s| s.agent.blocker.as_ref().map(|b| b.attach.clone()))
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(attach));
    }

    fn begin_edit(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(session) = self.selected_session().map(|s| s.agent.clone()) else {
            return;
        };
        self.resume_edit(&session, cx);
        if self.tools.editing.as_ref().is_some_and(|open| open.sending) {
            self.keep_in_box(&session.id, t::chat::session_action_busy(), cx);
            return;
        }
        if self
            .tools
            .gate
            .flying(&session.id, &[Job::Outbox, Job::Reply])
            || self.tools.gate.removing(&session.id)
        {
            return;
        }
        let Some(row) = self
            .source
            .outbox_rows(&session)
            .into_iter()
            .find(|row| row.id == id)
        else {
            return;
        };
        let chat_row = session.id.clone();
        if self
            .tools
            .editing
            .as_ref()
            .is_some_and(|open| open.chat_row == chat_row && open.outbox_id == row.id)
        {
            return;
        }
        let mut before = match &self.tools.editing {
            Some(open) if open.chat_row == chat_row => open.left(self.tools.draft(&chat_row)),
            _ => self.tools.draft(&chat_row).to_owned(),
        };
        let mut shown = row.text.clone();
        let mut unheard = None;
        if let Some(kept) = self.tools.kept.remove(&chat_row).filter(KeptEdit::changed) {
            match kept.outbox_id == row.id {
                true => (shown, unheard) = (kept.text, kept.unheard),
                false => before = both(&kept.text, &before),
            }
        }
        self.tools.edit_round += 1;
        if let Some(open) = self.tools.editing.take() {
            self.hold_row(&open.outbox_id, &open.session, false, cx);
            if open.chat_row != chat_row {
                let left = open.left(self.tools.draft(&open.chat_row));
                self.put_draft(&open.chat_row, left, cx);
            }
        }
        let editing = Editing {
            chat_row: chat_row.clone(),
            outbox_id: row.id,
            session: row.session,
            before,
            was: row.text.clone(),
            round: self.tools.edit_round,
            sending: false,
            unheard,
        };
        self.tools.editing = Some(editing.clone());
        self.tools.gate.unmark(&chat_row);
        self.hold_open(editing, cx);
        self.put_draft(&chat_row, shown, cx);
        cx.notify();
    }

    pub(super) fn hold_open(&mut self, editing: Editing, cx: &mut Context<Self>) {
        self.tools.hold_sent_ms = super::now_ms();
        let actions = self.acts(cx).actions;
        let request = Request::outbox_hold(&editing.outbox_id, &editing.session, true);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            if let Err(failure) = result {
                this.update(cx, |view, cx| {
                    let open = view.tools.editing.clone();
                    let Some(open) = open.filter(|o| o.same_edit(&editing) && !o.sending) else {
                        return;
                    };
                    let typed = view.tools.draft(&open.chat_row).to_owned();
                    let end = open.hold_refused(&failure, &typed);
                    view.end_edit(&open, end, cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn renew_hold(&mut self, cx: &mut Context<Self>) {
        let now = super::now_ms();
        if !hold_due(self.tools.editing.as_ref(), self.tools.hold_sent_ms, now) {
            return;
        }
        if let Some(editing) = self.tools.editing.clone() {
            self.hold_open(editing, cx);
        }
    }

    pub(super) fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.tools.editing.take() else {
            return;
        };
        self.hold_row(&editing.outbox_id, &editing.session, false, cx);
        self.put_draft(&editing.chat_row, editing.cancelled(), cx);
        cx.notify();
    }

    pub(super) fn hold_row(&mut self, id: &str, session: &str, on: bool, cx: &mut Context<Self>) {
        let actions = self.acts(cx).actions;
        let request = Request::outbox_hold(id, session, on);
        cx.background_executor()
            .spawn(async move {
                let _ = actions.send_full(&request);
            })
            .detach();
    }

    pub(super) fn outbox_clock(&mut self, cx: &mut Context<Self>) {
        self.renew_hold(cx);
        let holding = self
            .selected_session()
            .and_then(|session| self.source.outbox_holding_until(&session.agent));
        let ticks = holding.is_some() || self.running_command().is_some();
        let second = ticks.then(|| super::now_ms().div_euclid(1000));
        if second != self.outbox_second {
            self.outbox_second = second;
            cx.notify();
        }
    }

    pub(super) fn editing_here(&self) -> bool {
        self.tools
            .editing
            .as_ref()
            .is_some_and(|e| self.selected.as_deref() == Some(e.chat_row.as_str()))
    }

    pub(super) fn submit_edit(
        &mut self,
        editing: Editing,
        request: Request,
        cx: &mut Context<Self>,
    ) {
        let sent = self.tools.draft(&editing.chat_row).to_owned();
        if let Some(open) = self.tools.editing.as_mut() {
            open.sending = true;
            open.unheard = Some(sent.clone());
        }
        self.keep_edit(cx);
        self.spawn_send_full(
            &editing.chat_row.clone(),
            Job::Outbox,
            request,
            move |view, result, cx| view.save_answered(&editing, &sent, result, cx),
            cx,
        );
    }

    fn save_answered(
        &mut self,
        editing: &Editing,
        sent: &str,
        result: Result<Value, SendFailure>,
        cx: &mut Context<Self>,
    ) {
        let open = self.tools.editing.clone();
        let Some(mut open) = open.filter(|open| open.same_edit(editing)) else {
            if let Err(failure) = result {
                self.bring_refused_back(editing, sent, &failure, cx);
            }
            return;
        };
        let refused = result
            .as_ref()
            .is_err_and(|failure| !may_have_gone_in(failure, &open.session));
        if refused {
            open.unheard = editing.unheard.clone();
            if let Some(now) = self.tools.editing.as_mut() {
                now.unheard = editing.unheard.clone();
            }
            self.keep_edit(cx);
        }
        let mut typed = self.tools.draft(&open.chat_row).to_owned();
        let end = match &result {
            Ok(_) => open.saved(sent, &typed),
            Err(failure) => {
                if open.own(sent) && !holds_words(&typed, sent) {
                    self.put_text_back(&open.chat_row, sent.to_owned(), cx);
                    typed = self.tools.draft(&open.chat_row).to_owned();
                }
                open.refused(failure, &typed)
            }
        };
        self.end_edit(&open, end, cx);
    }

    fn bring_refused_back(
        &mut self,
        editing: &Editing,
        sent: &str,
        failure: &SendFailure,
        cx: &mut Context<Self>,
    ) {
        if !editing.own(sent) {
            return;
        }
        let row = self.tools.resolved(&editing.chat_row);
        self.put_text_back(&row, sent.to_owned(), cx);
        let note = match failure.message.as_str() {
            CHANGED => Some(failure.message.clone()),
            _ => editing.refused(failure, sent).note,
        };
        self.edit_note(&row, note);
    }

    fn edit_note(&mut self, row: &str, note: Option<String>) {
        if self.is_open_row(row) {
            self.tools.error = note;
            return;
        }
        match note {
            Some(note) => self.tools.edit_notes.insert(row.to_owned(), note),
            None => self.tools.edit_notes.remove(row),
        };
    }

    fn end_edit(&mut self, editing: &Editing, end: EditEnd, cx: &mut Context<Self>) {
        let Some(end) = settle_edit(self.tools.editing.as_ref(), editing, end) else {
            return;
        };
        if end.leave {
            self.tools.editing = None;
            self.tools.forget_outbox(&editing.outbox_id);
        } else if let Some(open) = self.tools.editing.as_mut() {
            open.sending = false;
        }
        let shown = end
            .refresh
            .then(|| self.show_current_text(editing, cx))
            .flatten();
        if let Some(draft) = end.draft {
            self.put_draft(&editing.chat_row, draft, cx);
        }
        self.edit_note(&editing.chat_row, shown.map(str::to_owned).or(end.note));
    }

    fn show_current_text(
        &mut self,
        editing: &Editing,
        cx: &mut Context<Self>,
    ) -> Option<&'static str> {
        let agent = self
            .sessions
            .iter()
            .map(|s| &s.agent)
            .find(|agent| agent.id == editing.chat_row)?;
        let rows = self.source.outbox_rows(agent);
        let current = editing.current_text(&rows)?.to_owned();
        if let Some(open) = self.tools.editing.as_mut() {
            open.was = current.clone();
        }
        let typed = self.tools.draft(&editing.chat_row);
        let (text, note) = if editing.own(typed) && typed.trim() != current.trim() {
            (both(typed, &current), t::chat::outbox_changed_both())
        } else {
            (current, t::chat::outbox_changed_shown())
        };
        self.put_draft(&editing.chat_row, text, cx);
        Some(note)
    }

    pub(super) fn leave_lost_edit(&mut self, agent: &Agent, cx: &mut Context<Self>) {
        if self.acting(cx) != Acting::On {
            return;
        }
        let rows = self.source.outbox_rows(agent);
        let Some(editing) = self
            .tools
            .editing
            .clone()
            .filter(|e| e.lost(&agent.id, &rows) && self.source.outbox_removed(&e.outbox_id))
        else {
            return;
        };
        let typed = self.tools.draft(&editing.chat_row).to_owned();
        let end = editing.finished(Err(NO_MESSAGE), &typed);
        self.end_edit(&editing, end, cx);
    }
}
