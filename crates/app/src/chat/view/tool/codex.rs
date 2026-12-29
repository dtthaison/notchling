use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::accounts::codex_menu;
use crate::accounts::menu::{AccountMenu, Target};
use crate::accounts::model::CODEX;
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::limit_ring as rules;
use crate::chat::pickers::{self, Menu, MODEL, RESET};
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::tools::live::parse_account_revision;
use crate::tools::requests::{codex_send_draft, codex_stop, is_draft};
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

    fn send(&self, view: &ChatView, session: &Session, text: &str) -> Request {
        let id = &session.agent.id;
        let pick = view.tools.picks.get(id).cloned().unwrap_or_default();
        if is_draft(id) {
            let mut request = codex_send_draft(id, &session.agent.cwd, text, &pick);
            request.args["start"] = serde_json::json!(notchling_engine::outbox::new_id());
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

    fn account(&self, view: &ChatView, session: &Session) -> Option<AccountButton> {
        let id = &session.agent.id;
        let s = view.accounts.snapshot();
        let text = codex_menu::account_label(&s, view.pinned_account(id, &s))?;
        let tip = if view.tools.moving_account.contains(id) {
            t::chat::codex_account_tip_moving()
        } else {
            t::chat::codex_account_tip()
        };
        Some(AccountButton {
            text,
            tip: tip.to_owned(),
        })
    }

    fn account_click(&self, view: &mut ChatView, cx: &mut Context<ChatView>) {
        let selected = view.selected.as_deref();
        if selected.is_some_and(|id| view.tools.moving_account.contains(id)) {
            return;
        }
        if view.menu().is_some() {
            view.toggle_account_menu(cx);
        } else {
            view.open_accounts_sheet(Some(CODEX), cx);
        }
    }

    fn account_menu(&self, view: &ChatView, session: &Session) -> Option<AccountMenu> {
        let id = &session.agent.id;
        if is_draft(id) {
            return None;
        }
        let running = view.turn_here(id) || self.working(session);
        let s = view.accounts.snapshot();
        let recorded = s.codex_sessions.get(id);
        let recorded = recorded.and_then(|held| held.organization.as_deref());
        codex_menu::account_menu(&s, view.pinned_account(id, &s), recorded, running)
    }

    fn account_move(
        &self,
        view: &mut ChatView,
        id: String,
        target: Target,
        cx: &mut Context<ChatView>,
    ) {
        if view.tools.moving_account.contains(&id) {
            return;
        }
        let Some(request) = codex_menu::move_request(&id, &target.place) else {
            return;
        };
        view.tools.moving_account.insert(id.clone());
        let acts = view.acts(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let reply = acts.actions.send(&request)?;
                    let account = codex_menu::parse_move_reply(&reply).map_err(str::to_owned)?;
                    Ok((account, parse_account_revision(&reply)))
                })
                .await;
            this.update(cx, |view, cx| view.finish_account_move(&id, result, cx))
                .ok();
        })
        .detach();
    }

    fn account_provider(&self) -> Option<&'static str> {
        Some(CODEX)
    }

    fn limits(&self, view: &ChatView, session: &Session) -> Option<Shown> {
        let s = view.accounts.snapshot();
        let pinned = view.pinned_account(&session.agent.id, &s);
        let (report, plan) = codex_menu::limits_for_session(&s, pinned)?;
        Some(Shown {
            pools: vec![rules::Pool::unnamed(rules::codex_limits(&report))],
            fetched: Some(report.fetched),
            plan,
            provider: CODEX,
        })
    }
}
