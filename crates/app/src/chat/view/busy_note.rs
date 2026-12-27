use std::path::PathBuf;

use gpui::Context;
use notchling_engine::sessions::AgentGroup;

use super::ChatView;
use crate::chat::busy::{self, read_in_flight, Reading};
use crate::chat::outbox::Bubble;
use crate::chat::running::{self, Running};
use crate::phone::bridge::now_ms;

impl ChatView {
    pub(super) fn explain_busy(&self, bubbles: &mut [Bubble]) {
        if self.outbox_preview.is_some() {
            return;
        }
        let Some(session) = self.selected_session() else {
            return;
        };
        let flight = self.busy.of(&session.agent);
        let mut facts = busy::facts(&session.agent, flight);
        facts.compacting = self.selected_compacting();
        busy::explain(bubbles, &facts);
        running::explain(bubbles, self.running_command().as_ref());
    }

    pub(super) fn running_command(&self) -> Option<Running> {
        let agent = &self.selected_session()?.agent;
        if self.loading || agent.group != AgentGroup::Working {
            return None;
        }
        busy::job_of(agent)?;
        self.source.running_command(agent, &self.conversation)
    }

    pub(super) fn read_busy(&mut self, cx: &mut Context<Self>) {
        if self.outbox_preview.is_some() || self.root.fixture.is_some() {
            return;
        }
        let Some(session) = self.selected_session() else {
            return;
        };
        let agent = session.agent.clone();
        let Some(key) = Reading::key_of(&agent) else {
            return;
        };
        if agent.group != AgentGroup::Working || !self.busy.due(&key, now_ms()) {
            return;
        }
        let waiting = self.source.outbox_bubbles(&agent, &self.conversation);
        if !busy::wants_read(&agent, &waiting) {
            return;
        }
        let Some(job) = busy::job_of(&agent) else {
            return;
        };
        let dir = agent
            .config_dir
            .as_deref()
            .map_or_else(|| self.root.claude_dir.clone(), PathBuf::from);
        let file = dir.join("jobs").join(job).join("state.json");
        self.busy.begin(&key, now_ms());
        cx.spawn(async move |this, cx| {
            let flight = cx
                .background_executor()
                .spawn(async move { read_in_flight(&file) })
                .await;
            this.update(cx, |view, cx| {
                view.busy.finish(&key, flight);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
