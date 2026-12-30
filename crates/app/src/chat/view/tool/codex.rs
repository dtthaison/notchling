use gpui::{App, Context};
use notchling_locale as t;

use super::super::outbox_rows::send_request;
use super::{AccountButton, ChatTool};
use crate::accounts::codex_folder::FolderOwner;
use crate::accounts::codex_menu;
use crate::accounts::menu::{AccountMenu, Place, Target};
use crate::accounts::model::CODEX;
use crate::accounts::store::Snapshot;
use crate::acting::Request;
use crate::chat::data::Session;
use crate::chat::limit_ring as rules;
use crate::chat::pickers::{self, Menu, MODEL, RESET};
use crate::chat::send_gate::Job;
use crate::chat::view::limit_ring::Shown;
use crate::chat::view::ChatView;
use crate::tools::live::{parse_account_revision, SessionAccount};
use crate::tools::requests::{codex_send_draft, codex_stop, is_draft};
use notchling_engine::tools::codex::models;
use std::path::PathBuf;

pub(super) struct Codex;

fn draft_locked(view: &ChatView, id: &str) -> bool {
    view.tools.first.contains_key(id)
        || view.tools.starting.contains_key(id)
        || view.tools.gate.flying(id, &[Job::Reply, Job::Retry])
}

fn draft_pinned(view: &ChatView, id: &str, s: &Snapshot) -> Option<SessionAccount> {
    let opaque = view.tools.draft_accounts.get(id)?;
    let label = s
        .codex_accounts
        .iter()
        .find(|a| a.opaque_id.as_deref() == Some(opaque.as_str()))
        .map(|a| a.label.clone())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| opaque.clone());
    Some(SessionAccount {
        id: opaque.clone(),
        label,
    })
}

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
            if let Some(account) = view.tools.draft_accounts.get(id) {
                request.args["account"] = serde_json::json!(account);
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
        let pinned = if is_draft(id) {
            draft_pinned(view, id, &s)
        } else {
            view.pinned_account(id, &s).cloned()
        };
        let text = codex_menu::account_label(&s, pinned.as_ref())?;
        let tip = if view.tools.moving_account.contains(id) {
            t::chat::codex_account_tip_moving()
        } else if is_draft(id) && draft_locked(view, id) {
            t::chat::codex_draft_starting()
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

    fn account_menu_opening(&self, view: &mut ChatView) {
        let session = view.selected_session().filter(|s| is_draft(&s.agent.id));
        let Some(folder) = session.map(|s| s.agent.cwd.clone()) else {
            return;
        };
        if view.root.fixture.is_none() {
            let owner = FolderOwner::of(&view.root.data_dir, &view.root.home, &folder);
            view.tools.folder_owners.insert(folder, owner);
        }
    }

    fn unwatched_file(&self, view: &ChatView, session: &Session) -> Option<PathBuf> {
        let file = session.transcript.as_ref()?;
        let here = session.agent.node.is_none();
        let watched = file.starts_with(view.root.codex_dir.join("sessions"));
        (here && !watched).then(|| file.clone())
    }

    fn account_menu(&self, view: &ChatView, session: &Session) -> Option<AccountMenu> {
        let id = &session.agent.id;
        let s = view.accounts.snapshot();
        if is_draft(id) {
            if draft_locked(view, id) {
                return None;
            }
            let owner = view.tools.folder_owners.get(&session.agent.cwd);
            return codex_menu::draft_account_menu(&s, draft_pinned(view, id, &s).as_ref(), owner);
        }
        let running = view.turn_here(id) || self.working(session);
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
        if is_draft(&id) {
            if draft_locked(view, &id) {
                return;
            }
            match target.place {
                Place::Active => {
                    view.tools.draft_accounts.remove(&id);
                }
                Place::Account(opaque) if !opaque.is_empty() => {
                    view.tools.draft_accounts.insert(id, opaque);
                }
                _ => return,
            }
            view.redraw_all_but_conversation(cx);
            cx.notify();
            return;
        }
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
        let id = &session.agent.id;
        let s = view.accounts.snapshot();
        let pinned = if is_draft(id) {
            draft_pinned(view, id, &s)
        } else {
            view.pinned_account(id, &s).cloned()
        };
        let (report, plan) = codex_menu::limits_for_session(&s, pinned.as_ref())?;
        Some(Shown {
            pools: vec![rules::Pool::unnamed(rules::codex_limits(&report))],
            fetched: Some(report.fetched),
            plan,
            provider: CODEX,
        })
    }
}
