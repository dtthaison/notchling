use std::path::Path;
use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyView, App, Context, Div, Entity, Window};
use notchling_engine::delegate::options::Tool as DelegateTool;
use notchling_engine::delegate::second_opinion::{codex_options, Subject};
use notchling_engine::tools::agy;
use notchling_engine::tools::codex::models;
use notchling_engine::tools::codex::plan::find_binary;
use notchling_kit::ui::{hsla, KitStyled};
use notchling_kit::{Appearance, Ink};
use serde_json::Value;

use super::ChatView;
use crate::accounts::menu::targets;
use crate::accounts::model::AGENT;
use crate::accounts::view::{AccountsView, NewSessionFor, NewSessionOn};
use crate::acting::Acting;
use crate::actions::Actions;
use crate::chat::data::{Session, Tool};
use crate::chat::remote_control::Action;
use crate::chat::sidebar::{is_claude_job, PendingTarget};
use crate::mac::shell::{AppActions, AppVault};
use crate::search::wire::SessionRef;
use crate::sheets::layout;
use crate::sheets::new_session::{
    accounts_with, claude_draft, draft_session, folders, LaneOwners, NewSession,
};
use crate::sheets::new_session_agent::{self, AgentDefaults};
use crate::sheets::run_on::RunOn;
use crate::sheets::second_opinion_view::SecondOpinionView;
use crate::sheets::settings_agent::{ENDPOINT_KEY, MODE_KEY};
use crate::sheets::settings_view::{
    FrameChanged, ManageEndpoints, OpenMcpAdd, SettingChanged, SettingsView,
};
use crate::sheets::view::{
    AccountsHandle, Acts, Dismiss, NewSessionView, OpenAccountsAgent, StartDraft, StartedAgent,
    StartedJob,
};
use crate::tools::requests::NOTCHLING_PREFIX;
use crate::tools::second_opinion::SecondOpinionSheet;
use crate::vault::store::Vault;
use crate::vault::view::VaultSheetView;
use crate::welcome::hooks::Hooks;
use notchling_engine::search::SessionTool;

#[cfg(test)]
#[path = "chat_issue_120_tests.rs"]
mod chat_issue_120_tests;

#[cfg(test)]
#[path = "agent_sheet_tests.rs"]
mod agent_sheet_tests;

pub struct Sheet {
    pub view: AnyView,
    pub fit: Option<f32>,
    pub height: Option<f32>,
    _closing: gpui::Subscription,
}

impl ChatView {
    pub(super) fn acts(&self, cx: &mut Context<Self>) -> Acts {
        self.acts_in(cx)
    }

    pub(super) fn acts_in(&self, cx: &App) -> Acts {
        let actions = cx
            .try_global::<AppActions>()
            .map(|a| a.0.clone())
            .unwrap_or_else(|| Arc::new(Actions::fixed(Acting::Detached)));
        Acts {
            actions,
            sessions: Some(self.source.clone()),
        }
    }

    pub(super) fn accounts_sheet_entity(
        &mut self,
        provider: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Entity<AccountsView> {
        let (store, feed) = (self.accounts.clone(), self.switches.clone());
        let provider = provider.map(str::to_owned);
        let entity = cx.new(|cx| {
            let mut view = AccountsView::live(store, feed, true, cx);
            if let Some(p) = &provider {
                view.show_provider(p, cx);
            }
            view
        });
        cx.subscribe(&entity, |this, _, e: &NewSessionFor, cx| {
            this.open_new_session_for(Some(e.endpoint.clone()), cx)
        })
        .detach();
        cx.subscribe(&entity, |this, _, e: &NewSessionOn, cx| {
            this.open_new_session_on(&e.account, cx)
        })
        .detach();
        entity
    }

    pub(super) fn open_accounts_sheet(&mut self, provider: Option<&str>, cx: &mut Context<Self>) {
        let entity = self.accounts_sheet_entity(provider, cx);
        self.show_sized(entity, layout::THREE_PART, cx);
    }

    pub(super) fn open_vault_sheet(&mut self, cx: &mut Context<Self>) {
        let vault = cx
            .try_global::<AppVault>()
            .map(|v| v.0.clone())
            .unwrap_or_else(|| Arc::new(Vault::fixed(Vec::new())));
        let feed = self.switches.clone();
        let cluster = self.cluster.clone();
        let entity = cx.new(|cx| VaultSheetView::live(vault, feed, cluster, cx));
        self.show_sized(entity, layout::THREE_PART, cx);
    }

    pub fn show_bot_actions(&mut self, cx: &mut Context<Self>) {
        let actions = self.acts(cx).actions;
        let entity = cx.new(|cx| crate::bots::view::BotsView::live(actions, cx));
        entity.update(cx, |view, cx| view.open_actions(cx));
        self.show_sized(entity, layout::THREE_PART, cx);
    }

    pub(super) fn open_bots_sheet(&mut self, cx: &mut Context<Self>) {
        let actions = self.acts(cx).actions;
        let entity = cx.new(|cx| crate::bots::view::BotsView::live(actions, cx));
        self.show_sized(entity, layout::THREE_PART, cx);
    }

    pub fn show_secret(&mut self, name: &str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let vault = cx
            .try_global::<AppVault>()
            .map(|v| v.0.clone())
            .unwrap_or_else(|| Arc::new(Vault::fixed(Vec::new())));
        let feed = self.switches.clone();
        let cluster = self.cluster.clone();
        let entity = cx.new(|cx| VaultSheetView::live(vault, feed, cluster, cx));
        entity.update(cx, |sheet, cx| {
            if let Some(entry) = sheet.entry(name) {
                sheet.open_form(crate::vault::form::Form::edit(&entry), window, cx);
            }
        });
        self.show_sized(entity, layout::THREE_PART, cx);
    }

    pub(super) fn show_sheet<V: gpui::Render + gpui::EventEmitter<Dismiss>>(
        &mut self,
        entity: Entity<V>,
        cx: &mut Context<Self>,
    ) {
        self.show(entity, cx);
    }

    pub(super) fn show_fitted<V: gpui::Render + gpui::EventEmitter<Dismiss>>(
        &mut self,
        entity: Entity<V>,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        self.show_in(entity, Some(width), None, cx);
    }

    pub(super) fn show_sized<V: gpui::Render + gpui::EventEmitter<Dismiss>>(
        &mut self,
        entity: Entity<V>,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.show_in(entity, Some(size.0), Some(size.1), cx);
    }

    fn show<V: gpui::Render + gpui::EventEmitter<Dismiss>>(
        &mut self,
        entity: Entity<V>,
        cx: &mut Context<Self>,
    ) {
        self.show_in(entity, None, None, cx);
    }

    fn show_in<V: gpui::Render + gpui::EventEmitter<Dismiss>>(
        &mut self,
        entity: Entity<V>,
        fit: Option<f32>,
        height: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.new_session_seq += 1;
        let closing = cx.subscribe(&entity, |this, _, _: &Dismiss, cx| {
            this.close_sheet();
            cx.notify();
        });
        self.sheet = Some(Sheet {
            view: entity.into(),
            fit,
            height,
            _closing: closing,
        });
        cx.notify();
    }

    pub(super) fn close_sheet(&mut self) {
        self.new_session_seq += 1;
        self.sheet = None;
    }

    pub(super) fn open_new_session(&mut self, cx: &mut Context<Self>) {
        self.open_new_session_for(None, cx);
    }

    pub(super) fn open_new_session_for(
        &mut self,
        endpoint: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let token = self.begin_new_session();
        if !self.accounts.is_live() {
            self.finish_new_session(token, endpoint, cx);
            return;
        }
        let store = self.accounts.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { store.refresh_endpoints() })
                .await;
            this.update(cx, |view, cx| view.finish_new_session(token, endpoint, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn open_new_session_on(&mut self, account: &str, cx: &mut Context<Self>) {
        self.begin_new_session();
        let pick = crate::accounts::paused::pick(&self.accounts.snapshot(), account);
        self.build_new_session_with(None, Some(pick), cx);
    }

    pub(super) fn begin_new_session(&mut self) -> u64 {
        self.new_session_seq += 1;
        self.new_session_seq
    }

    pub(super) fn finish_new_session(
        &mut self,
        token: u64,
        endpoint: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if token == self.new_session_seq {
            self.build_new_session(endpoint, cx);
        }
    }

    fn build_new_session(&mut self, endpoint: Option<String>, cx: &mut Context<Self>) {
        self.build_new_session_with(endpoint, None, cx);
    }

    fn build_new_session_with(
        &mut self,
        endpoint: Option<String>,
        pick: Option<crate::sheets::new_session::Pick>,
        cx: &mut Context<Self>,
    ) {
        let agents: Vec<_> = self
            .sessions
            .iter()
            .filter(|s| s.tool == Tool::Claude)
            .map(|s| s.agent.clone())
            .collect();
        let home = self.root.home.to_string_lossy().into_owned();
        let snapshot = self.accounts.snapshot();
        let choices = accounts_with(
            &targets(&snapshot),
            &agents,
            &snapshot.providers.providers,
            &crate::accounts::codex_menu::tool_lanes(&snapshot),
        );
        let settings = (self.root.fixture.is_none())
            .then(|| {
                notchling_engine::settings::Settings::open(
                    &self.root.data_dir.join("settings.json"),
                )
                .ok()
            })
            .flatten();
        let chrome_default = |tool: notchling_engine::contract::Tool| {
            notchling_engine::contract::chrome::adapter(tool)
                .and_then(|a| a.setting)
                .and_then(|key| settings.as_ref().and_then(|s| s.get_bool(key)))
                .unwrap_or(false)
        };
        let chrome = chrome_default(notchling_engine::contract::Tool::Claude);
        let chrome_defaults: Vec<(String, bool)> = notchling_engine::contract::Tool::PROVIDERS
            .into_iter()
            .map(|tool| (tool.name().to_owned(), chrome_default(tool)))
            .collect();
        let (default_endpoint, default_mode) = if self.root.fixture.is_none() {
            let store = notchling_engine::settings::Settings::open(
                &self.root.data_dir.join("settings.json"),
            )
            .ok();
            (
                store.as_ref().and_then(|s| s.get_str(ENDPOINT_KEY)),
                store.as_ref().and_then(|s| s.get_str(MODE_KEY)),
            )
        } else {
            (None, None)
        };
        let agent_home = self.root.fixture.is_none().then(|| {
            notchling_engine::tools::notchling_agent::list::home(
                &self.root.data_dir,
                std::env::var_os(notchling_engine::tools::notchling_agent::list::ENV).as_deref(),
            )
        });
        let defaults = AgentDefaults {
            endpoint: default_endpoint.filter(|e| !e.trim().is_empty()),
            mode: default_mode,
            picked: endpoint,
        };
        let model = NewSession::new(choices, folders(&[], &agents), &home)
            .with_run_on(RunOn::from_cluster(&self.cluster.snapshot()))
            .with_chrome(chrome)
            .with_chrome_defaults(chrome_defaults)
            .with_lane_owners(LaneOwners {
                place: self
                    .root
                    .fixture
                    .is_none()
                    .then(|| (self.root.data_dir.clone(), self.root.home.clone())),
                organizations: crate::accounts::codex_menu::lane_organizations(&snapshot),
                folders: Default::default(),
            })
            .with_agent(&snapshot.endpoints, &defaults, agent_home)
            .with_pick(pick.as_ref());
        let acts = self.acts(cx);
        let handle = self.accounts.is_live().then(|| AccountsHandle {
            store: self.accounts.clone(),
            feed: self.switches.clone(),
        });
        let entity = cx.new(|cx| NewSessionView::new(model, acts, handle, cx));
        cx.subscribe(&entity, |this, _, e: &StartDraft, cx| {
            this.open_draft_with_account(&e.provider, &e.folder, e.chrome, e.account.clone(), cx)
        })
        .detach();
        cx.subscribe(&entity, |this, _, e: &StartedJob, cx| {
            this.show_started_job(&e.job, &e.folder, e.config_dir.as_deref(), cx)
        })
        .detach();
        cx.subscribe(&entity, |this, _, e: &StartedAgent, cx| {
            this.show_started_agent(&e.session, &e.folder, cx)
        })
        .detach();
        cx.subscribe(&entity, |this, _, _: &OpenAccountsAgent, cx| {
            this.open_accounts_sheet(Some(AGENT), cx)
        })
        .detach();
        self.show(entity, cx);
    }

    pub(super) fn show_started_agent(
        &mut self,
        session: &str,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        let bare = session.strip_prefix(NOTCHLING_PREFIX).unwrap_or(session);
        self.show_started_draft(
            new_session_agent::draft(folder, super::now_ms()),
            PendingTarget::Session(SessionRef {
                tool: SessionTool::Notchling,
                session_id: bare.to_owned(),
            }),
            cx,
        );
    }

    pub(super) fn show_started_job(
        &mut self,
        job: &str,
        folder: &str,
        config_dir: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let draft = claude_draft(job, folder, config_dir, super::now_ms());
        if self.new_drafts.iter().any(|d| d.agent.id == draft.agent.id) {
            self.select(&draft.agent.id, cx);
            return;
        }
        self.sessions.retain(|s| !is_claude_job(&s.agent, job));
        self.show_started_draft(draft, PendingTarget::ClaudeJob(job.to_owned()), cx);
    }

    fn show_started_draft(
        &mut self,
        draft: Session,
        target: PendingTarget,
        cx: &mut Context<Self>,
    ) {
        let id = draft.agent.id.clone();
        self.new_drafts.push(draft.clone());
        self.sessions.insert(0, draft);
        let wait = target.wait_ms();
        self.track_agent_draft(&id, target);
        self.select(&id, cx);
        self.wake_pending_drafts(wait, cx);
    }

    #[cfg(test)]
    pub(super) fn open_draft(
        &mut self,
        provider: &str,
        folder: &str,
        chrome: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.open_draft_with_account(provider, folder, chrome, None, cx);
    }

    pub(super) fn open_draft_with_account(
        &mut self,
        provider: &str,
        folder: &str,
        chrome: Option<bool>,
        account: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = draft_session(provider, folder, super::now_ms()) else {
            return;
        };
        let id = draft.agent.id.clone();
        if let Some(on) = chrome {
            self.tools.chrome.insert(id.clone(), on);
        }
        if let Some(account) = account {
            self.tools.draft_accounts.insert(id.clone(), account);
        }
        self.new_drafts.push(draft.clone());
        self.sessions.insert(0, draft);
        self.select(&id, cx);
    }

    pub(super) fn open_second_opinion(
        &mut self,
        subject: Subject,
        anchor: &str,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_selected(Action::Opinion, cx) {
            return;
        }
        let Some(session) = self.selected_session() else {
            return;
        };
        let (row, folder) = (session.agent.id.clone(), session.agent.cwd.clone());
        let home = &self.root.home;
        let mut tools = Vec::new();
        if find_binary(
            home,
            &std::env::var("PATH").unwrap_or_default(),
            Path::is_file,
        )
        .is_some()
        {
            tools.push(DelegateTool::Codex);
        }
        if agy::find_binary(home).is_some() {
            tools.push(DelegateTool::Agy);
        }
        let mut model = SecondOpinionSheet::new(subject, &row, anchor, &folder, tools);
        model.codex_models = codex_options(&models::load(&self.root.codex_dir));
        let acts = self.acts(cx);
        let store = super::opinions::store(cx);
        let entity = cx.new(|cx| SecondOpinionView::new(model, acts, store, cx));
        self.show(entity, cx);
    }

    pub fn show_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
    }

    pub fn show_settings_agents(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        let open = self
            .sheet
            .as_ref()
            .and_then(|s| s.view.clone().downcast::<SettingsView>().ok());
        if let Some(sheet) = open {
            sheet.update(cx, |view, cx| view.show_agents(cx));
        }
    }

    pub fn show_settings_at(&mut self, key: &str, cx: &mut Context<Self>) {
        let open = self
            .sheet
            .as_ref()
            .and_then(|s| s.view.clone().downcast::<SettingsView>().ok());
        let sheet = match open {
            Some(sheet) => Some(sheet),
            None => {
                self.open_settings(cx);
                self.sheet
                    .as_ref()
                    .and_then(|s| s.view.clone().downcast::<SettingsView>().ok())
            }
        };
        if let Some(sheet) = sheet {
            sheet.update(cx, |view, cx| view.open_at(key, cx));
        }
    }

    pub fn applied_setting(&mut self, key: &str, value: &Value, cx: &mut Context<Self>) {
        crate::mac::settings_live::app_wide(key, value, cx);
        if self.tools.take_channel(key, value) {
            cx.notify();
        }
        let history_changed = crate::chat::history::on_change(key, value);
        if history_changed || crate::chat::keep_finished::chosen(key, value).is_some() {
            self.reload_now(cx);
        }
    }

    pub fn show_setting(&mut self, key: &str, value: &Value, cx: &mut Context<Self>) {
        let open = self
            .sheet
            .as_ref()
            .and_then(|s| s.view.clone().downcast::<SettingsView>().ok());
        if let Some(sheet) = open {
            sheet.update(cx, |view, cx| view.show_value(key, value.clone(), cx));
        }
    }

    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let data_dir = self
            .root
            .fixture
            .is_none()
            .then(|| self.root.data_dir.clone());
        let acts = self.acts(cx);
        let hooks = Arc::new(Hooks::for_run(Some(&self.root)));
        let claude_dir = self
            .root
            .fixture
            .is_none()
            .then(|| self.root.claude_dir.clone());
        let entity = cx.new(|_| {
            SettingsView::new(data_dir.as_deref(), acts)
                .with_claude_dir(claude_dir)
                .in_sheet()
        });
        cx.subscribe(&entity, |_, _, _: &FrameChanged, cx| cx.notify())
            .detach();
        cx.subscribe(&entity, |this, _, e: &SettingChanged, cx| {
            this.applied_setting(&e.key, &e.value, cx);
        })
        .detach();
        cx.subscribe(&entity, |this, _, e: &ManageEndpoints, cx| {
            this.open_accounts_sheet(Some(e.provider), cx);
        })
        .detach();
        cx.subscribe(&entity, |this, _, _: &OpenMcpAdd, cx| {
            this.mcp_add_open(None, cx);
        })
        .detach();
        entity.update(cx, |view, cx| {
            view.ask_hooks(hooks, cx);
            view.ask_client(cx);
            view.ask_endpoints(cx);
            view.ask_sidecar(cx);
            view.watch_cluster(cx);
            view.watch_semantic(cx);
        });
        self.show(entity, cx);
    }
}

pub fn render(view: &ChatView, a: Appearance, window: &Window, cx: &App) -> Option<Div> {
    let sheet = view.sheet.as_ref()?;
    let whole = window.viewport_size();
    let framed = sheet
        .view
        .clone()
        .downcast::<SettingsView>()
        .ok()
        .and_then(|v| {
            v.read(cx)
                .sheet_size((f32::from(whole.width), f32::from(whole.height)))
        });
    let (width, height) = match framed {
        Some((width, height)) => (width, Some(height)),
        None => (
            sheet.fit.unwrap_or(680.0),
            sheet.height.or(sheet.fit.is_none().then_some(560.0)),
        ),
    };
    Some(
        div()
            .absolute()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(Ink::Shadow.color(a)))
            .child(
                div()
                    .w(px(width))
                    .max_w(gpui::relative(1.0))
                    .when_some(height, |d, height| d.h(px(height)))
                    .rounded(px(14.0))
                    .border(px(1.0))
                    .border_color(hsla(Ink::Hairline.color(a)))
                    .fill(Ink::Window, a)
                    .overflow_hidden()
                    .child(sheet.view.clone()),
            ),
    )
}
