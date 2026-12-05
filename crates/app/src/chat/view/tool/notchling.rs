use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::pickers::Menu;
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;

pub(super) struct Notchling;

impl ChatTool for Notchling {
    fn placeholder(&self) -> &'static str {
        t::chat::message_notchling_placeholder()
    }

    fn refusal(&self, _view: &ChatView, _session: &Session) -> Option<&'static str> {
        Some(t::chat::notchling_reply_later())
    }

    fn send(&self, _view: &ChatView, session: &Session, text: &str) -> Request {
        send_request(&session.agent.id, text, None)
    }

    fn stop(&self, id: &str) -> Request {
        Request::interrupt(id)
    }

    fn menus(&self, _view: &ChatView, _session: &Session, _cx: &App) -> Vec<Menu> {
        Vec::new()
    }

    fn pick(&self, _view: &mut ChatView, _menu: &str, _value: &str, _cx: &mut Context<ChatView>) {}

    fn account(&self, _view: &ChatView) -> Option<AccountButton> {
        None
    }

    fn account_click(&self, _view: &mut ChatView, _cx: &mut Context<ChatView>) {}

    fn limits(&self, _view: &ChatView, _session: &Session) -> Option<Shown> {
        None
    }
}
