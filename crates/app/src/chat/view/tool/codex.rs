use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{active_email, AccountButton, ChatTool};
use crate::accounts::model::CODEX;
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::limit_ring as rules;
use crate::chat::pickers::{self, Menu, MODEL, RESET};
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::tools::requests::{codex_send_draft, codex_stop, is_draft};
use notchling_engine::sessions::AgentGroup;
use notchling_engine::tools::codex::models;

pub(super) struct Codex;

use super::{session_defaults, SessionAction, SessionState};
impl ChatTool for Codex {
    fn session_support(&self, action: SessionAction) -> Result<(), &'static str> {
        match action {
            SessionAction::Rename
            | SessionAction::Fork
            | SessionAction::Continue
            | SessionAction::Chrome => Ok(()),
            _ => session_defaults(action),
        }
    }

    fn session_availability(
        &self,
        action: SessionAction,
        state: &SessionState<'_>,
    ) -> Result<(), &'static str> {
        use SessionAction::*;
        Err(match action {
            Chrome if !crate::chat::chrome::offered(state.session) => {
                t::chat::session_chrome_unavailable()
            }
            Stop | Remove | Resume | Fork | Continue if state.elsewhere => {
                t::chat::session_action_outside()
            }
            Stop if !state.working => t::chat::session_already_stopped(),
            Remove if state.working => t::chat::session_remove_running(),
            Resume if state.working => t::chat::session_already_open(),
            Fork if state.working => t::chat::session_action_busy(),
            _ => return Ok(()),
        })
    }

    fn close_all_label(&self) -> &'static str {
        t::chat::close_all_codex()
    }

    fn remove_note(&self) -> &'static str {
        t::chat::remove_codex_note()
    }

    fn placeholder(&self) -> &'static str {
        t::chat::message_codex_placeholder()
    }

    fn refusal(&self, _view: &ChatView, _session: &Session) -> Option<&'static str> {
        None
    }

    fn working(&self, session: &Session) -> bool {
        crate::chat::remote::is_remote(&session.agent) && session.agent.group == AgentGroup::Working
    }

    fn send(&self, view: &ChatView, session: &Session, text: &str) -> Request {
        let id = &session.agent.id;
        let pick = view.tools.picks.get(id).cloned().unwrap_or_default();
        if is_draft(id) {
            let mut request = codex_send_draft(id, &session.agent.cwd, text, &pick);
            if let Some(on) = view.tools.chrome.get(id) {
                request.args["chrome"] = serde_json::json!(on);
            }
            request
        } else {
            send_request(id, text, Some(&pick))
        }
    }

    fn queues(&self) -> bool {
        true
    }

    fn stop(&self, id: &str) -> Request {
        codex_stop(id)
    }

    fn menus(&self, view: &ChatView, _session: &Session, _cx: &App) -> Vec<Menu> {
        pickers::codex(&view.codex_picker())
    }

    fn menu_opening(&self, view: &mut ChatView, _cx: &mut Context<ChatView>) {
        view.tools.codex_models = Some(models::load(&view.root.codex_dir));
    }

    fn pick(&self, view: &mut ChatView, menu: &str, value: &str, cx: &mut Context<ChatView>) {
        let mut picker = view.codex_picker();
        match menu {
            MODEL if value == RESET => picker.reset(),
            MODEL => picker.choose_model(value),
            _ => {
                let model = picker
                    .pick
                    .model
                    .clone()
                    .or_else(|| picker.running_model.clone())
                    .unwrap_or_default();
                picker.choose_effort(&model, value);
            }
        }
        view.keep_pick(&picker);
        view.tools.picker = None;
        cx.notify();
    }

    fn account(&self, view: &ChatView) -> Option<AccountButton> {
        Some(AccountButton {
            text: active_email(view, CODEX)?,
            tip: t::chat::codex_account_tip().to_owned(),
        })
    }

    fn account_click(&self, view: &mut ChatView, cx: &mut Context<ChatView>) {
        view.open_accounts_sheet(Some(CODEX), cx);
    }

    fn limits(&self, view: &ChatView, _session: &Session) -> Option<Shown> {
        let s = view.accounts.snapshot();
        let codex = s.providers.providers.iter().find(|p| p.id == CODEX)?;
        let active = codex.active_id.as_ref()?;
        let report = s.usage.get(CODEX)?.get(active)?;
        Some(Shown {
            pools: vec![rules::Pool::unnamed(rules::codex_limits(report))],
            fetched: Some(report.fetched),
            plan: codex
                .accounts
                .iter()
                .find(|a| &a.id == active)
                .and_then(|a| a.plan.clone()),
            provider: CODEX,
        })
    }
}
