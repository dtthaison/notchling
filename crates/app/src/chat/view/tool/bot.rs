use gpui::{App, Context};
use notchling_locale as t;

use super::{AccountButton, ChatTool, SessionAction, SessionState};
use crate::acting::Request;
use crate::bots::assistant::{new_chat_request, say_request, stop_request, BotRow};
use crate::chat::bot_list::bot_of;
use crate::chat::data::Session;
use crate::chat::pickers::{Glyph, Menu, Row};
use crate::chat::send_gate::Job;
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;

pub(super) struct Bot;

pub const MENU: &str = "bot-conversation";
pub const NEW_CHAT: &str = "new-chat";

pub fn bot_row(id: &str) -> BotRow {
    let (organization, bot) = bot_of(id).unwrap_or_default();
    BotRow {
        bot,
        organization,
        ..BotRow::default()
    }
}

pub fn menu() -> Menu {
    Menu {
        id: MENU.to_owned(),
        glyph: Glyph::Other,
        label: t::chat::bot_conversation().to_owned(),
        tip: t::chat::bot_conversation_tip().to_owned(),
        rows: vec![Row {
            value: NEW_CHAT.to_owned(),
            title: t::chat::bot_new_chat().to_owned(),
            detail: t::chat::bot_new_chat_detail().to_owned(),
            selected: false,
        }],
        more: Vec::new(),
        note: None,
        empty: None,
        enabled: true,
    }
}

impl ChatTool for Bot {
    fn session_availability(
        &self,
        action: SessionAction,
        state: &SessionState<'_>,
    ) -> Result<(), &'static str> {
        use SessionAction::*;
        Err(match action {
            Stop if !state.working => t::chat::session_already_stopped(),
            Resume => t::chat::session_already_open(),
            Remove => t::chat::session_remove_running(),
            _ => return Ok(()),
        })
    }

    fn stop_session(&self, view: &mut ChatView, id: &str, cx: &mut Context<ChatView>) {
        view.spawn_send(
            id,
            Job::Stop,
            stop_request(&bot_row(id)),
            |view, result, cx| match result {
                Ok(_) => view.reload_now(cx),
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }

    fn resume_session(&self, _view: &mut ChatView, _id: &str, _cx: &mut Context<ChatView>) {}

    fn placeholder(&self) -> &'static str {
        t::chat::message_bot_placeholder()
    }

    fn refusal(&self, _view: &ChatView, session: &Session) -> Option<&'static str> {
        (!session.agent.at_prompt
            && session.agent.group != notchling_engine::sessions::AgentGroup::Working)
            .then_some(t::chat::bot_older())
    }

    fn working(&self, session: &Session) -> bool {
        session.agent.group == notchling_engine::sessions::AgentGroup::Working
    }

    fn send(&self, _view: &ChatView, session: &Session, text: &str) -> Request {
        say_request(&bot_row(&session.agent.id), text)
    }

    fn stop(&self, id: &str) -> Request {
        stop_request(&bot_row(id))
    }

    fn menus(&self, _view: &ChatView, _session: &Session, _cx: &App) -> Vec<Menu> {
        vec![menu()]
    }

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>) {
        if menu != MENU || value != NEW_CHAT {
            return;
        }
        let Some(id) = view.selected.clone() else {
            return;
        };
        if view.tools.gate.flying(&id, &[Job::Reply, Job::NewChat]) {
            view.keep_in_box(&id, t::chat::session_action_busy(), cx);
            return;
        }
        view.tools.gate.unmark(&id);
        view.spawn_send(
            &id,
            Job::NewChat,
            new_chat_request(&bot_row(&id)),
            |view, result, cx| match result {
                Ok(_) => view.reload_now(cx),
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }

    fn account(&self, _view: &ChatView, _session: &Session) -> Option<AccountButton> {
        None
    }

    fn account_click(&self, _view: &mut ChatView, _cx: &mut Context<ChatView>) {}

    fn limits(&self, _view: &ChatView, _session: &Session) -> Option<Shown> {
        None
    }
}
