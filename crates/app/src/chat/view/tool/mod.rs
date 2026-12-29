use gpui::{App, Context};
use notchling_engine::contract::SessionAction;
use notchling_engine::sessions::AgentGroup;
use notchling_locale as t;
use std::path::PathBuf;

use super::limit_ring::Shown;
use super::ChatView;
use crate::accounts::menu::{AccountMenu, Target};
use crate::acting::Request;
use crate::chat::data::{Session, Tool};
use crate::chat::pickers::Menu;
use crate::tools::agy_hand_off::Words;

mod antigravity;
mod bot;
mod claude;
mod codex;
mod notchling;
mod shell_job;

pub(super) use shell_job::bar as shell_bar;

pub(super) struct AccountButton {
    pub text: String,
    pub tip: String,
}

pub(super) struct SessionState<'a> {
    pub session: &'a Session,
    pub open: bool,
    pub working: bool,
    pub elsewhere: bool,
    pub desktop: bool,
    pub job_over: bool,
    pub job_unsure: bool,
    pub job_continued: bool,
}

pub(super) fn session_defaults(action: SessionAction) -> Result<(), &'static str> {
    use SessionAction::*;
    Err(match action {
        Reload => t::chat::session_reload_unavailable(),
        Chrome => t::chat::session_chrome_unavailable(),
        Fork => t::chat::session_fork_unavailable(),
        Continue => t::chat::continue_unavailable(),
        McpAdd => t::chat::mcp_add_unavailable(),
        CopyId | Close | CloseAll | Stop | Interrupt | Resume | Remove | OpenFolder | Reveal
        | Rename => {
            return Ok(());
        }
    })
}

pub(super) trait ChatTool: Sync {
    fn session_support(&self, action: SessionAction) -> Result<(), &'static str> {
        session_defaults(action)
    }

    fn session_availability(
        &self,
        _action: SessionAction,
        _state: &SessionState<'_>,
    ) -> Result<(), &'static str> {
        Ok(())
    }

    fn close_all_label(&self) -> &'static str {
        t::chat::close_all_claude()
    }

    fn stop_session(&self, view: &mut ChatView, id: &str, cx: &mut Context<ChatView>) {
        view.stop_session(id, cx);
    }

    fn resume_session(&self, view: &mut ChatView, id: &str, cx: &mut Context<ChatView>) {
        view.resume_via_daemon(id, cx);
    }

    fn rename_session(&self, view: &mut ChatView, session: &Session, cx: &mut Context<ChatView>) {
        view.rename_open(session, cx);
    }

    fn fork_session(&self, _view: &mut ChatView, _session: &Session, _cx: &mut Context<ChatView>) {}

    fn remove_note(&self) -> &'static str {
        t::chat::remove_note()
    }

    fn placeholder(&self) -> &'static str;

    fn sends_pictures(&self, _view: &ChatView, _session: &Session) -> Option<bool> {
        None
    }

    fn refusal(&self, view: &ChatView, session: &Session) -> Option<&'static str>;

    fn working(&self, session: &Session) -> bool {
        session.agent.group == AgentGroup::Working
    }

    fn hand_off(&self, _view: &ChatView) -> Option<Words> {
        None
    }

    fn intercept(
        &self,
        _view: &mut ChatView,
        _session: &Session,
        _text: &str,
        _cx: &mut Context<ChatView>,
    ) -> bool {
        false
    }

    fn send(&self, view: &ChatView, session: &Session, text: &str) -> Request;

    fn queues(&self) -> bool {
        false
    }

    fn state_known(&self, _view: &ChatView, _session: &Session) -> bool {
        true
    }

    fn handles_here(&self, _view: &ChatView, _session: &Session, _text: &str) -> bool {
        false
    }

    fn stop(&self, id: &str) -> Request;

    fn menus(&self, view: &ChatView, session: &Session, cx: &App) -> Vec<Menu>;

    fn menu_opening(&self, _view: &mut ChatView, _cx: &mut Context<ChatView>) {}

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>);

    fn account(&self, view: &ChatView, session: &Session) -> Option<AccountButton>;

    fn account_click(&self, view: &mut ChatView, cx: &mut Context<ChatView>);

    fn account_menu(&self, _view: &ChatView, _session: &Session) -> Option<AccountMenu> {
        None
    }

    fn account_menu_opening(&self, _view: &mut ChatView) {}

    fn unwatched_file(&self, _view: &ChatView, _session: &Session) -> Option<PathBuf> {
        None
    }

    fn account_menu_note(&self, _view: &ChatView) -> Option<&'static str> {
        None
    }

    fn account_move(
        &self,
        _view: &mut ChatView,
        _id: String,
        _target: Target,
        _cx: &mut Context<ChatView>,
    ) {
    }

    fn account_provider(&self) -> Option<&'static str> {
        None
    }

    fn limits(&self, view: &ChatView, session: &Session) -> Option<Shown>;
}

pub(super) fn of(tool: Tool) -> &'static dyn ChatTool {
    match tool {
        Tool::Claude => &claude::Claude,
        Tool::Codex => &codex::Codex,
        Tool::Antigravity => &antigravity::Antigravity,
        Tool::Notchling => &notchling::Notchling,
    }
}

pub(super) fn adapter(session: &Session) -> &'static dyn ChatTool {
    if crate::chat::remote::is_shell(&session.agent) {
        return &shell_job::ShellJob;
    }
    if crate::chat::bot_list::is_row(&session.agent.id) {
        return &bot::Bot;
    }
    of(session.tool)
}

fn active_email(view: &ChatView, provider: &str) -> Option<String> {
    let s = view.accounts.snapshot();
    let p = s.providers.providers.iter().find(|p| p.id == provider)?;
    let active = p.active_id.as_ref()?;
    p.accounts
        .iter()
        .find(|acc| &acc.id == active)
        .map(|acc| acc.email.clone())
}

#[cfg(test)]
mod bot_tests;

#[cfg(test)]
mod shell_job_tests;

#[cfg(test)]
mod codex_remote_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_locale as t;

    const ALL: [Tool; 4] = [
        Tool::Claude,
        Tool::Codex,
        Tool::Antigravity,
        Tool::Notchling,
    ];

    #[test]
    fn every_tool_has_its_own_box_text_and_stop() {
        let texts: std::collections::HashSet<_> =
            ALL.iter().map(|t| of(*t).placeholder()).collect();
        assert_eq!(texts.len(), ALL.len());
        for t in ALL {
            assert!(!of(t).stop("row").op.is_empty(), "{t:?} has no Stop");
        }
    }

    #[test]
    fn only_codex_queues_through_the_daemon_so_far() {
        let queueing: Vec<_> = ALL.into_iter().filter(|t| of(*t).queues()).collect();
        assert_eq!(queueing, [Tool::Codex]);
    }

    #[test]
    fn a_notchling_agent_session_has_a_reply_box_of_its_own() {
        assert_eq!(
            of(Tool::Notchling).placeholder(),
            t::chat::message_notchling_placeholder()
        );
    }
}
