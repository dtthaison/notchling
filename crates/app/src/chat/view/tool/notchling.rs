use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::pickers::{self, Menu};
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::tools::agent_state::Kept;
use crate::tools::requests::is_draft;

pub(super) struct Notchling;

impl ChatTool for Notchling {
    fn placeholder(&self) -> &'static str {
        t::chat::message_notchling_placeholder()
    }

    fn refusal(&self, view: &ChatView, _session: &Session) -> Option<&'static str> {
        view.notchling_host()
            .is_some_and(|host| host.terminal)
            .then_some(t::chat::notchling_in_terminal())
    }

    fn send(&self, _view: &ChatView, session: &Session, text: &str) -> Request {
        send_request(&session.agent.id, text, None)
    }

    fn stop(&self, id: &str) -> Request {
        Request::interrupt(id)
    }

    fn menus(&self, view: &ChatView, session: &Session, _cx: &App) -> Vec<Menu> {
        if is_draft(&session.agent.id) {
            return Vec::new();
        }
        let kept = Kept {
            model: view.conversation.facts.model.clone(),
            mode: view.conversation.facts.mode.clone(),
            effort: view.conversation.facts.effort.clone(),
        };
        let asked = view.tools.full_asked.as_deref() == Some(session.agent.id.as_str());
        pickers::notchling(view.notchling_host(), &kept, asked)
    }

    fn menu_opening(&self, view: &mut ChatView) {
        view.tools.notchling_seen = None;
    }

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>) {
        view.set_notchling_option(menu, value, cx);
    }

    fn account(&self, _view: &ChatView) -> Option<AccountButton> {
        None
    }

    fn account_click(&self, _view: &mut ChatView, _cx: &mut Context<ChatView>) {}

    fn limits(&self, _view: &ChatView, _session: &Session) -> Option<Shown> {
        None
    }
}
