use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::pickers::{self, Menu};
use crate::chat::slash_menu::compacts;
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::tools::agent_state;
use crate::tools::requests::is_draft;
use notchling_engine::contract::Tool as Contract;
use notchling_engine::sessions::AgentGroup;
use notchling_engine::transcript::agent;

pub(super) struct Notchling;

fn kept(view: &ChatView, session: &Session) -> agent_state::Kept {
    session
        .transcript
        .as_deref()
        .and_then(|path| path.to_str())
        .and_then(|path| Some((path, agent::meta(path)?)))
        .map(|(path, meta)| agent_state::in_force(path, &meta, Some(&view.conversation.facts)))
        .unwrap_or_default()
}

use super::{SessionAction, SessionState};
impl ChatTool for Notchling {
    fn session_availability(
        &self,
        action: SessionAction,
        state: &SessionState<'_>,
    ) -> Result<(), &'static str> {
        use SessionAction::*;
        Err(match action {
            Stop | Remove | Resume if state.elsewhere => t::chat::session_action_outside(),
            Stop if !state.open => t::chat::session_already_stopped(),
            Remove if state.open => t::chat::session_remove_running(),
            Resume if state.open => t::chat::session_already_open(),
            _ => return Ok(()),
        })
    }

    fn stop_session(&self, view: &mut ChatView, id: &str, cx: &mut Context<ChatView>) {
        view.stop_host_session(id, cx);
    }

    fn close_all_label(&self) -> &'static str {
        t::chat::close_all_notchling()
    }

    fn remove_note(&self) -> &'static str {
        t::chat::remove_notchling_note()
    }

    fn placeholder(&self) -> &'static str {
        t::chat::message_notchling_placeholder()
    }

    fn sends_pictures(&self, view: &ChatView, session: &Session) -> Option<bool> {
        if self.refusal(view, session).is_some() {
            return None;
        }
        let chosen = view
            .notchling_host()
            .and_then(|host| host.options.iter().find(|option| option.id == "model"))
            .map(|option| option.current.clone());
        let model = chosen.or_else(|| kept(view, session).model)?;
        Some(notchling_agent::model_options::supports_images(&model))
    }

    fn refusal(&self, view: &ChatView, session: &Session) -> Option<&'static str> {
        view.tools
            .notchling
            .as_ref()
            .is_some_and(|(row, host)| *row == session.agent.id && host.terminal)
            .then_some(t::chat::notchling_in_terminal())
    }

    fn state_known(&self, view: &ChatView, session: &Session) -> bool {
        is_draft(&session.agent.id) || view.is_open_row(&session.agent.id)
    }

    fn working(&self, session: &Session) -> bool {
        session.agent.group == AgentGroup::Working
    }

    fn handles_here(&self, _view: &ChatView, _session: &Session, text: &str) -> bool {
        compacts(Contract::Notchling, text)
    }

    fn intercept(
        &self,
        view: &mut ChatView,
        session: &Session,
        text: &str,
        cx: &mut Context<ChatView>,
    ) -> bool {
        compacts(Contract::Notchling, text) && view.compact_agent(&session.agent.id, text, cx)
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
        pickers::notchling(view.notchling_host(), &kept(view, session))
    }

    fn menu_opening(&self, view: &mut ChatView, cx: &mut Context<ChatView>) {
        if let Some(id) = view.selected.clone() {
            view.refresh_notchling(&id, cx);
        }
    }

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>) {
        view.set_notchling_option(menu, value, cx);
    }

    fn account(&self, _view: &ChatView, _session: &Session) -> Option<AccountButton> {
        None
    }

    fn account_click(&self, _view: &mut ChatView, _cx: &mut Context<ChatView>) {}

    fn limits(&self, _view: &ChatView, _session: &Session) -> Option<Shown> {
        None
    }
}
