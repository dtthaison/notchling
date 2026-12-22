use gpui::Context;
use notchling_engine::sessions::Agent;

use super::{now_ms, ChatView};
use crate::tools::requests::is_draft;

impl ChatView {
    pub(super) fn shown_suggestion(&self, enabled: bool) -> Option<&str> {
        let session = self.selected_session()?;
        let text = session.agent.suggested_reply.as_deref()?;
        let id = self.selected.as_deref()?;
        let shown = enabled
            && !is_draft(id)
            && !self.editing_here()
            && !self.selected_working()
            && self.tools.draft(id).is_empty()
            && self.prompt.shown.is_none()
            && !self.message_in_flight(&session.agent)
            && super::tool::adapter(session).hand_off(self).is_none();
        crate::chat::composer::suggestion(text, shown)
    }

    pub(super) fn message_in_flight(&self, agent: &Agent) -> bool {
        let id = agent.id.as_str();
        let now = now_ms();
        self.tools.preview_sending
            || self.tools.gate.busy(id)
            || self.tools.gate.held(id) > 0
            || self.tools.starting.contains_key(id)
            || self.tools.live.waiting(id) > 0
            || !self.conversation.queued.is_empty()
            || self
                .tools
                .outgoing
                .get(id)
                .is_some_and(|list| list.iter().any(|o| o.keep(&self.conversation, now)))
            || !self.source.outbox_rows(agent).is_empty()
    }

    pub(super) fn take_suggestion(&mut self, cx: &mut Context<Self>) -> bool {
        let enabled = self.composer_control(cx).enabled;
        self.take_suggestion_when(enabled, cx)
    }

    pub(super) fn take_suggestion_when(&mut self, enabled: bool, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.shown_suggestion(enabled).map(str::to_owned) else {
            return false;
        };
        let Some(id) = self.selected.clone() else {
            return false;
        };
        self.put_draft(&id, text, cx);
        true
    }
}
