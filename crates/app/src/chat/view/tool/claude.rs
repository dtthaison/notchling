use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::accounts::menu::{account_menu, AccountMenu, Target};
use crate::accounts::model::CLAUDE_CODE;
use crate::acting::Request;
use crate::chat::claude_picker::Kind;
use crate::chat::data::Session;
use crate::chat::lane_limits;
use crate::chat::limit_ring as rules;
use crate::chat::markers;
use crate::chat::pickers::{self, Menu, EFFORT};
use crate::chat::terminal::{menu_route, MenuRoute};
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::switches::Switch;
use notchling_engine::sessions::AgentGroup;

pub(super) struct Claude;

use super::{session_defaults, SessionAction, SessionState};
use notchling_engine::sessions::AgentTarget;
impl ChatTool for Claude {
    fn session_support(&self, action: SessionAction) -> Result<(), &'static str> {
        match action {
            SessionAction::Reload
            | SessionAction::Chrome
            | SessionAction::Rename
            | SessionAction::Fork
            | SessionAction::Continue
            | SessionAction::McpAdd => Ok(()),
            _ => session_defaults(action),
        }
    }

    fn session_availability(
        &self,
        action: SessionAction,
        state: &SessionState<'_>,
    ) -> Result<(), &'static str> {
        use SessionAction::*;
        let session = state.session;
        let agent = &session.agent;
        let job = matches!(agent.target, AgentTarget::Job(_));
        let job_here = agent.can_reply() && !crate::chat::remote::is_remote(agent);
        Err(match action {
            Reload if crate::chat::session_reload::mode_of(agent).is_none() => {
                t::chat::session_reload_inactive()
            }
            Chrome if !crate::chat::chrome::offered(session) => t::chat::session_job_required(),
            Stop | Remove if !job => t::chat::session_job_required(),
            Stop if !state.open => t::chat::session_already_stopped(),
            Resume if job_here && state.job_over => return Ok(()),
            Resume if job_here && markers::FAILED_LABELS.contains(&agent.label.as_str()) => {
                t::chat::session_resume_failed()
            }
            Resume if job_here && state.job_unsure => t::chat::session_resume_unsure(),
            Resume if job_here && state.job_continued => t::chat::session_resume_elsewhere(),
            Resume if job_here => t::chat::session_resume_running(),
            Resume if !agent.can_resume() => t::chat::session_resume_ended(),
            Fork | Continue if agent.session_id().is_none() => t::chat::session_resume_ended(),
            _ => return Ok(()),
        })
    }

    fn placeholder(&self) -> &'static str {
        t::chat::reply_placeholder()
    }

    fn refusal(&self, _view: &ChatView, session: &Session) -> Option<&'static str> {
        if session.agent.label == markers::EXITED {
            Some(t::chat::session_exited())
        } else if !session.agent.can_reply() {
            Some(t::chat::read_only())
        } else {
            None
        }
    }

    fn working(&self, session: &Session) -> bool {
        session.agent.group == AgentGroup::Working
    }

    fn handles_here(&self, _view: &ChatView, session: &Session, text: &str) -> bool {
        notchling_engine::chrome::command::parse(text).is_some()
            || !matches!(menu_route(text, &session.agent.target), MenuRoute::Reply)
    }

    fn intercept(
        &self,
        view: &mut ChatView,
        session: &Session,
        text: &str,
        cx: &mut Context<ChatView>,
    ) -> bool {
        let id = &session.agent.id;
        if view.chrome_command(session, text, cx) {
            return true;
        }
        match menu_route(text, &session.agent.target) {
            MenuRoute::Reply => return false,
            MenuRoute::Attach { job } => {
                let opened = view.open_menu_command(
                    &job,
                    session.agent.config_dir.as_deref(),
                    &session.agent.cwd,
                    text,
                    cx,
                );
                match opened {
                    Ok(()) => {
                        view.put_draft(id, String::new(), cx);
                        view.set_attached(id, &[], cx);
                    }
                    Err(message) => view.tools.error = Some(message),
                }
            }
            MenuRoute::OwnTerminal => {
                view.tools.error = Some(t::chat::menu_opens(
                    text.split_whitespace()
                        .next()
                        .unwrap_or(t::chat::this_command()),
                ));
            }
        }
        cx.notify();
        true
    }

    fn send(&self, _view: &ChatView, session: &Session, text: &str) -> Request {
        send_request(&session.agent.id, text, None)
    }

    fn stop(&self, id: &str) -> Request {
        Request::interrupt(id)
    }

    fn menus(&self, view: &ChatView, _session: &Session, _cx: &App) -> Vec<Menu> {
        pickers::claude(
            view.claude_model(),
            view.claude_effort(),
            view.claude_catalog(),
        )
    }

    fn menu_opening(&self, view: &mut ChatView, _cx: &mut Context<ChatView>) {
        view.source.ask_catalog();
    }

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>) {
        let kind = if menu == EFFORT {
            Kind::Effort
        } else {
            Kind::Model
        };
        view.pick_claude(kind, value, cx);
    }

    fn account(&self, view: &ChatView, _session: &Session) -> Option<AccountButton> {
        let menu = view.menu()?;
        let text = match &menu.lane {
            Some(_) => t::chat::account_lane(&menu.label),
            None => menu.label.clone(),
        };
        Some(AccountButton {
            text,
            tip: menu.tooltip,
        })
    }

    fn account_click(&self, view: &mut ChatView, cx: &mut Context<ChatView>) {
        view.toggle_account_menu(cx);
    }

    fn account_menu(&self, view: &ChatView, session: &Session) -> Option<AccountMenu> {
        let agent = &session.agent;
        let movable = matches!(agent.target, AgentTarget::Job(_))
            && agent.command.is_none()
            && agent.transcript_path.is_some();
        Some(account_menu(
            &view.accounts.snapshot(),
            agent.config_dir.as_deref(),
            movable,
        ))
    }

    fn account_menu_note(&self, view: &ChatView) -> Option<&'static str> {
        view.switches.switches().message(Switch::Accounts)
    }

    fn account_move(
        &self,
        view: &mut ChatView,
        id: String,
        target: Target,
        cx: &mut Context<ChatView>,
    ) {
        view.move_claude_session(id, target, cx);
    }

    fn account_provider(&self) -> Option<&'static str> {
        Some(CLAUDE_CODE)
    }

    fn limits(&self, view: &ChatView, session: &Session) -> Option<Shown> {
        let s = view.accounts.snapshot();
        let active = match session.agent.config_dir.as_deref() {
            Some(dir) => lane_limits::limits_for(&s, dir),
            None => lane_limits::active_limits(&s),
        }?;
        Some(Shown {
            pools: vec![rules::Pool::unnamed(active.limits)],
            fetched: active.fetched,
            plan: active.plan,
            provider: CLAUDE_CODE,
        })
    }
}
