use gpui::{AppContext, Context};
use notchling_locale as t;

use super::ChatView;
use crate::chat::session_continue::{accounts_of, models_of, tool_of, Card};
use crate::sheets::continue_view::{ContinueView, Continued, WIDTH};

impl ChatView {
    pub(super) fn continue_offered(&self, id: &str) -> bool {
        self.sessions
            .iter()
            .find(|s| s.agent.id == id)
            .is_some_and(|s| tool_of(s.tool).is_some())
    }

    pub(super) fn continue_open(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        let Some(session) = self.sessions.iter().find(|s| s.agent.id == id) else {
            cx.notify();
            return;
        };
        let Some(from) = tool_of(session.tool) else {
            self.tools.error = Some(t::chat::continue_unavailable().to_owned());
            cx.notify();
            return;
        };
        let card = Card::open(
            id,
            &session.agent.name,
            from,
            accounts_of(&self.accounts.snapshot()),
            models_of(self.claude_catalog()),
        );
        let acts = self.acts(cx);
        let entity = cx.new(|_| ContinueView::new(card, acts));
        cx.subscribe(&entity, |this, _, _: &Continued, cx| this.reload_now(cx))
            .detach();
        self.show_fitted(entity, WIDTH, cx);
    }
}
