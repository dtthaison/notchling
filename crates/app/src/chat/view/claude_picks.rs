use std::collections::HashMap;

use gpui::{App, Context};
use serde_json::Value;

use super::ChatView;
use crate::acting::Request;
use crate::chat::claude_picker::{self, Hint, Kind};
use crate::chat::data::Tool;
use crate::chat::prompts::is_dialog;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::phone::bridge::now_ms;
use crate::session_source::SessionSource;

impl ChatView {
    pub(super) fn claude_model(&self, cx: &App) -> Option<&str> {
        let hint = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.model_hints.get(id));
        Hint::shown(
            hint,
            self.conversation.facts.model.as_deref(),
            self.parts.conversation.read(cx).s.drawn_ms,
        )
    }

    pub(super) fn claude_effort(&self, cx: &App) -> Option<&str> {
        let hint = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.effort_hints.get(id));
        Hint::shown(
            hint,
            self.conversation.facts.effort.as_deref(),
            self.parts.conversation.read(cx).s.drawn_ms,
        )
    }

    pub(super) fn pick_claude(&mut self, kind: Kind, value: &str, cx: &mut Context<Self>) {
        self.tools.picker = None;
        if !self.composer_control(cx).enabled || self.refuse_selected(Action::Slash, cx) {
            cx.notify();
            return;
        }
        let Some(session) = self.selected_session().filter(|s| s.tool == Tool::Claude) else {
            return;
        };
        let id = session.agent.id.clone();
        if self
            .tools
            .gate
            .flying(&id, &[Job::Reply, Job::Pick, Job::Stop, Job::Retry])
            || self.tools.gate.removing(&id)
            || self.tools.gate.marked(&id)
        {
            cx.notify();
            return;
        }
        let (text, hints, fact) = match kind {
            Kind::Model => (
                claude_picker::model_text(value),
                &mut self.tools.model_hints,
                self.conversation.facts.model.as_deref(),
            ),
            Kind::Effort => (
                claude_picker::effort_text(value),
                &mut self.tools.effort_hints,
                self.conversation.facts.effort.as_deref(),
            ),
        };
        hints.insert(id.clone(), Hint::new(value, fact, now_ms()));
        self.spawn_send(
            &id.clone(),
            Job::Pick,
            Request::reply(&id, &text),
            move |view, result, cx| match result {
                Ok(reply) => {
                    view.await_claude_pick(kind, &id, &reply);
                    view.reload_now(cx);
                }
                Err(message) => {
                    match kind {
                        Kind::Model => view.tools.model_hints.remove(&id),
                        Kind::Effort => view.tools.effort_hints.remove(&id),
                    };
                    let asking = is_dialog(&message);
                    view.tools.error = Some(message);
                    if asking {
                        view.reload_now(cx);
                    }
                }
            },
            cx,
        );
    }

    fn await_claude_pick(&mut self, kind: Kind, id: &str, reply: &Value) {
        let Some(row) = reply.get("outboxId").and_then(Value::as_str) else {
            return;
        };
        let id = self.tools.resolved(id);
        let hints = match kind {
            Kind::Model => &mut self.tools.model_hints,
            Kind::Effort => &mut self.tools.effort_hints,
        };
        if let Some(hint) = hints.get_mut(&id) {
            hint.row = Some(row.to_owned());
            self.follow_claude_picks();
        }
    }

    pub(super) fn follow_claude_picks(&mut self) {
        let source = &self.source;
        follow(
            &mut self.tools.model_hints,
            source,
            claude_picker::model_text,
        );
        follow(
            &mut self.tools.effort_hints,
            source,
            claude_picker::effort_text,
        );
    }
}

fn follow(hints: &mut HashMap<String, Hint>, source: &SessionSource, command: fn(&str) -> String) {
    let now = now_ms();
    hints.retain(|_, hint| match hint.row.as_deref() {
        Some(row) => {
            let wait = source.outbox_wait(row, &command(&hint.picked));
            hint.follow(wait, now)
        }
        None => true,
    });
}
