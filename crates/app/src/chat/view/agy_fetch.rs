use std::sync::Arc;

use gpui::Context;

use super::ChatView;
use crate::tools::agy_options::{parse_app, parse_config};
use crate::tools::fetch_gate::Ask;
use crate::tools::requests::{agy_conversation, agy_state, parse_conversation};

impl ChatView {
    pub(super) fn fetch_agy(&mut self, id: String, cx: &mut Context<Self>) {
        if let Ask::Start(number) = self.tools.fetches.request(&id) {
            self.read_agy(id, number, cx);
        }
    }

    fn read_agy(&mut self, id: String, number: u64, cx: &mut Context<Self>) {
        let actions = self.acts(cx).actions;
        let asked = id.clone();
        let home = self.root.home.clone();
        cx.spawn(async move |this, cx| {
            let (conversation, state, context) = cx
                .background_executor()
                .spawn(async move {
                    let conversation = actions.read(&agy_conversation(&id, false)).ok();
                    let state = actions.read(&agy_state(&id)).ok();
                    let context = crate::tools::agy_context::found_log(&home, &id)
                        .as_deref()
                        .and_then(crate::tools::agy_context::context_tokens);
                    (conversation, state, context)
                })
                .await;
            this.update(cx, |view, cx| {
                let done = view.tools.fetches.finished(&asked, number);
                if done.apply && view.selected.as_deref() == Some(asked.as_str()) {
                    if let Some(c) = conversation.as_ref().and_then(parse_conversation) {
                        view.follow_content(false, cx);
                        let mut shown = c.conversation.clone();
                        if shown.facts.context_tokens == 0 {
                            shown.facts.context_tokens = context.unwrap_or(0);
                        }
                        view.conversation = Arc::new(shown);
                        view.refresh_shells(0);
                        view.loading = false;
                        view.tools.agy = Some(c);
                    }
                    if let Some(state) = state {
                        view.tools.agy_config = parse_config(&state);
                        view.tools.agy_app = parse_app(&state);
                    }
                }
                if let Some(next) = done.next {
                    view.read_agy(asked.clone(), next, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
