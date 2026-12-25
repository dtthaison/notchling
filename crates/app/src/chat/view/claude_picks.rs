use std::collections::HashMap;

use gpui::Context;
use notchling_engine::transcript::model::SessionFacts;
use serde_json::Value;

use super::ChatView;
use crate::acting::Request;
use crate::chat::claude_picker::{self, Kind, Picks};
use crate::chat::data::Tool;
use crate::chat::prompts::is_dialog;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::phone::bridge::now_ms;
use crate::session_source::SessionSource;

impl ChatView {
    pub(super) fn claude_model(&self) -> Option<&str> {
        let picks = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.model_hints.get(id));
        Picks::shown(picks, self.conversation.facts.model.as_deref(), now_ms())
    }

    pub(super) fn claude_effort(&self) -> Option<&str> {
        let picks = self
            .selected
            .as_deref()
            .and_then(|id| self.tools.effort_hints.get(id));
        Picks::shown(picks, self.conversation.facts.effort.as_deref(), now_ms())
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
        hints.entry(id.clone()).or_default().add(kind, value, fact);
        self.spawn_send(
            &id.clone(),
            Job::Pick,
            Request::reply(&id, &text),
            move |view, result, cx| match result {
                Ok(reply) => {
                    view.claude_pick_answered(kind, &id, &reply);
                    view.reload_now(cx);
                }
                Err(message) => {
                    view.claude_pick_refused(kind, &id);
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

    fn claude_picks_of(&mut self, kind: Kind) -> &mut HashMap<String, Picks> {
        match kind {
            Kind::Model => &mut self.tools.model_hints,
            Kind::Effort => &mut self.tools.effort_hints,
        }
    }

    fn claude_pick_answered(&mut self, kind: Kind, id: &str, reply: &Value) {
        let row = reply.get("outboxId").and_then(Value::as_str);
        let id = self.tools.resolved(id);
        if let Some(picks) = self.claude_picks_of(kind).get_mut(&id) {
            picks.answered(row, now_ms());
            self.follow_claude_picks();
        }
    }

    fn claude_pick_refused(&mut self, kind: Kind, id: &str) {
        let id = self.tools.resolved(id);
        if let Some(picks) = self.claude_picks_of(kind).get_mut(&id) {
            picks.refused();
        }
    }

    pub(super) fn hear_claude_picks(&mut self, id: &str, facts: &SessionFacts) -> bool {
        let mut settled = false;
        for (kind, fact) in [
            (Kind::Model, facts.model.as_deref()),
            (Kind::Effort, facts.effort.as_deref()),
        ] {
            if let Some(picks) = self.claude_picks_of(kind).get_mut(id) {
                settled |= picks.heard(kind, fact);
            }
        }
        settled
    }

    pub(super) fn expire_claude_picks(&mut self) -> bool {
        let now = now_ms();
        let mut ran_out = false;
        for picks in self
            .tools
            .model_hints
            .values_mut()
            .chain(self.tools.effort_hints.values_mut())
        {
            ran_out |= picks.expire(now);
        }
        ran_out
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

fn follow(hints: &mut HashMap<String, Picks>, source: &SessionSource, command: fn(&str) -> String) {
    let now = now_ms();
    for picks in hints.values_mut() {
        picks.follow(now, |row, picked| source.outbox_wait(row, &command(picked)));
    }
}
