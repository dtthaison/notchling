use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, Context, Div, Entity, EventEmitter, Render, ScrollHandle, SharedString,
    Stateful, Subscription, Window,
};
use notchling_engine::settings::Settings;
use notchling_kit::metric::{RADIUS_CARD, RADIUS_MD, RADIUS_SM, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, hsla, icon, icon_button, label, sheet_columns, window_appearance, KitStyled,
    MenuItem, SheetPart, TextEditor,
};
use notchling_kit::{sentence, Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;
use serde_json::{Map, Value};

use super::agents::{Page, Tool};
use super::banner::Banners;
use super::client_model::{self, ClientPart};
use super::client_view::ClientHandlers;
use super::header::sheet_header;
use super::hook_rows::HooksShown;
use super::models_rows::ModelsShown;
use super::settings::{change, sections, Daemon, Field, Press, Row, Section, Unit};
use super::settings_pages::{about, extras, paged, reset_value};
use super::skills_rows::SkillsShown;
use super::view::{Acts, Dismiss};
use crate::activity::view::ActivityView;

const TITLE_MIN: f32 = 140.0;

type Paged = Vec<(Page, Section)>;

mod agent;
mod autonomy;
mod checks;
mod chrome;
mod cluster;
mod costs;
mod delegation;
mod delivery;
mod frame;
mod mcp;
mod organizations;
mod semantic;
mod shortcut;
pub use shortcut::take_hot_key;
mod sidebar;
mod sidecar;
mod skills;
use crate::mac::shell::{AppAccounts, AppActions, AppBridge, AppSwitchFeed};
use crate::search::panel::AppSearch;
use crate::switches::restart::{Area, LiveTurnOn};
use crate::switches::Switch;
use crate::welcome::hooks::Hooks;
pub use frame::FrameChanged;

pub struct SettingsView {
    store: Option<Settings>,
    values: Map<String, Value>,
    acts: Acts,
    error: Option<String>,
    busy: Option<Area>,
    hooks: HooksShown,
    skills: SkillsShown,
    models: ModelsShown,
    skills_busy: bool,
    skills_result: Option<(String, bool)>,
    skill_preview: Option<(String, String)>,
    models_refreshing: bool,
    models_result: Option<(String, bool)>,
    client: Option<ClientPart>,
    watching: bool,
    confirming_back: bool,
    page: Page,
    tool: Tool,
    activity: Option<Entity<ActivityView>>,
    shortcut: shortcut::ShortcutState,
    cluster: Option<Arc<crate::cluster::feed::ClusterFeed>>,
    organizations: Option<Entity<crate::organizations::view::OrganizationsView>>,
    costs: Option<Entity<crate::costs::view::CostsView>>,
    costs_setup: Option<Entity<crate::costs::setup_view::SetupView>>,
    delivery: Option<Entity<crate::delivery::view::DeliveryView>>,
    checks: Option<Entity<crate::checks::view::ChecksView>>,
    autonomy: Option<Entity<crate::autonomy::view::AutonomyView>>,
    claude_dir: Option<std::path::PathBuf>,
    sidecar: sidecar::SidecarUi,
    semantic: Option<Value>,
    mcp: mcp::McpUi,
    query: String,
    search: Option<(Entity<TextEditor>, Subscription)>,
    highlight: Option<String>,
    scroll: ScrollHandle,
    reveal: Rc<Cell<bool>>,
    pages_open: bool,
    frame: frame::Frame,
}

pub struct SettingChanged {
    pub key: String,
    pub value: Value,
}

impl EventEmitter<Dismiss> for SettingsView {}

impl EventEmitter<SettingChanged> for SettingsView {}

pub struct ManageEndpoints {
    pub provider: &'static str,
}

impl EventEmitter<ManageEndpoints> for SettingsView {}

pub struct OpenMcpAdd;

impl EventEmitter<OpenMcpAdd> for SettingsView {}

impl SettingsView {
    pub fn new(data_dir: Option<&Path>, acts: Acts) -> SettingsView {
        let store = data_dir.and_then(|d| Settings::open(&d.join("settings.json")).ok());
        let values = store
            .as_ref()
            .map(|s| s.values().clone())
            .unwrap_or_default();
        SettingsView {
            store,
            values,
            acts,
            error: None,
            busy: None,
            hooks: HooksShown::Checking,
            skills: SkillsShown::Checking,
            models: ModelsShown::Checking,
            skills_busy: false,
            skills_result: None,
            skill_preview: None,
            models_refreshing: false,
            models_result: None,
            client: None,
            watching: false,
            confirming_back: false,
            page: Page::General,
            tool: Tool::ClaudeCode,
            activity: None,
            shortcut: shortcut::ShortcutState::default(),
            cluster: None,
            organizations: None,
            costs: None,
            costs_setup: None,
            delivery: None,
            checks: None,
            autonomy: None,
            claude_dir: None,
            sidecar: sidecar::SidecarUi::default(),
            semantic: None,
            mcp: mcp::McpUi::default(),
            query: String::new(),
            search: None,
            highlight: None,
            scroll: ScrollHandle::new(),
            reveal: Rc::new(Cell::new(false)),
            pages_open: false,
            frame: frame::Frame::default(),
        }
    }

    pub fn show_value(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_owned(), value);
            cx.notify();
        }
    }

    pub fn with_hooks(mut self, hooks: HooksShown) -> SettingsView {
        self.hooks = hooks;
        self
    }

    pub fn with_skills(mut self, skills: SkillsShown, models: ModelsShown) -> SettingsView {
        self.skills = skills;
        self.models = models;
        self
    }

    pub fn with_models_result(mut self, result: Option<(String, bool)>) -> SettingsView {
        self.models_result = result;
        self
    }

    pub fn with_client(mut self, client: ClientPart) -> SettingsView {
        self.client = Some(client);
        self
    }

    pub fn with_page(mut self, page: Page) -> SettingsView {
        self.page = page;
        self
    }

    pub fn with_tool(mut self, tool: Tool) -> SettingsView {
        self.tool = tool;
        if matches!(self.page, Page::Agent(_)) {
            self.page = Page::Agent(tool);
        }
        self
    }

    pub fn with_values(mut self, values: Map<String, Value>) -> SettingsView {
        self.values.extend(values);
        self
    }

    pub fn with_sidecar(mut self, shown: Option<super::sidecar_rows::Shown>) -> SettingsView {
        self.sidecar_shown(shown);
        self
    }

    pub fn with_activity(mut self, activity: Entity<ActivityView>) -> SettingsView {
        self.activity = Some(activity);
        self
    }

    pub fn show_agents(&mut self, cx: &mut Context<Self>) {
        self.show_page(Page::Agent(self.tool), cx);
    }

    fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.shortcut.end_recording();
        self.page = page;
        if let Page::Agent(tool) = page {
            self.tool = tool;
            self.ask_client(cx);
            if tool == Tool::NotchlingAgent {
                self.ask_endpoints(cx);
            }
        }
        if page == Page::Organizations {
            self.show_organizations(cx);
        }
        if page == Page::Costs {
            self.show_costs(cx);
            self.ask_skills(cx);
        }
        if page == Page::Delivery {
            self.show_delivery(cx);
        }
        if page == Page::Checks {
            self.show_checks(cx);
        }
        if page == Page::Autonomy {
            self.show_autonomy(cx);
        }
        if page == Page::Activity {
            match &self.activity {
                Some(view) => view.update(cx, |view, cx| view.refresh(cx)),
                None => {
                    let actions = self.acts.actions.clone();
                    self.activity = Some(cx.new(|cx| ActivityView::live(actions, cx)));
                }
            }
        }
        cx.notify();
    }

    pub fn ask_client(&mut self, cx: &mut Context<Self>) {
        let actions = self.acts.actions.clone();
        let home = std::env::var("HOME").unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let part = cx
                .background_executor()
                .spawn(async move {
                    client_model::load(&actions, notchling_engine::versions::Tool::Claude, &home)
                })
                .await;
            this.update(cx, |view, cx| {
                view.client = Some(part);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn run_version_op(&mut self, op: &'static str, args: Value, cx: &mut Context<Self>) {
        let actions = self.acts.actions.clone();
        self.error = None;
        self.confirming_back = false;
        if let Some(part) = &mut self.client {
            part.busy = true;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move { actions.read(&crate::acting::Request { op, args }) })
                .await;
            this.update(cx, |view, cx| {
                if let Err(e) = sent {
                    view.error = Some(e);
                }
                view.watch_client(cx);
            })
            .ok();
        })
        .detach();
    }

    fn watch_client(&mut self, cx: &mut Context<Self>) {
        if self.watching {
            return;
        }
        self.watching = true;
        let actions = self.acts.actions.clone();
        let home = std::env::var("HOME").unwrap_or_default();
        cx.spawn(async move |this, cx| {
            for _ in 0..300 {
                let (actions, home) = (actions.clone(), home.clone());
                let part = cx
                    .background_executor()
                    .spawn(async move {
                        client_model::load(
                            &actions,
                            notchling_engine::versions::Tool::Claude,
                            &home,
                        )
                    })
                    .await;
                let busy = part.busy;
                let alive = this
                    .update(cx, |view, cx| {
                        view.client = Some(part);
                        cx.notify();
                    })
                    .is_ok();
                if !alive || !busy {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
            this.update(cx, |view, _| view.watching = false).ok();
        })
        .detach();
    }

    fn client_handlers(&self, cx: &mut Context<Self>) -> ClientHandlers {
        let tool = notchling_engine::versions::Tool::Claude.name();
        let go_back = self
            .client
            .as_ref()
            .and_then(|c| c.go_back.as_ref())
            .map(|g| g.to.clone());
        ClientHandlers {
            check: Rc::new(cx.listener(move |this, _, _, cx| {
                this.run_version_op(
                    notchling_local_api::ops::VERSIONS_CHECK,
                    serde_json::json!({ "tool": tool }),
                    cx,
                );
            })),
            update: Rc::new(cx.listener(move |this, _, _, cx| {
                this.run_version_op(
                    notchling_local_api::ops::VERSIONS_UPDATE_LOCAL,
                    serde_json::json!({ "tool": tool }),
                    cx,
                );
            })),
            ask_back: Rc::new(cx.listener(|this, _, _, cx| {
                this.confirming_back = true;
                cx.notify();
            })),
            confirm_back: Rc::new(cx.listener(move |this, _, _, cx| {
                if let Some(to) = go_back.clone() {
                    this.run_version_op(
                        notchling_local_api::ops::VERSIONS_UPDATE_LOCAL,
                        serde_json::json!({ "tool": tool, "to": to }),
                        cx,
                    );
                }
            })),
            cancel_back: Rc::new(cx.listener(|this, _, _, cx| {
                this.confirming_back = false;
                cx.notify();
            })),
            confirming: self.confirming_back,
        }
    }

    pub fn ask_hooks(&mut self, hooks: Arc<Hooks>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let shown = cx
                .background_executor()
                .spawn(async move { HooksShown::from_plan(hooks.plan()) })
                .await;
            this.update(cx, |view, cx| {
                view.hooks = shown;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn indexed(&self, read: &dyn Fn(&str) -> Option<Value>, cx: &Context<Self>) -> (Paged, Paged) {
        let daemon = self.daemon(cx);
        let mut general = sections(read, &daemon);
        self.show_semantic(&mut general, cx);
        self.show_claude_accounts(read, &mut general, cx);
        let endpoints = self.endpoint_names(cx);
        let shown = paged(general, read, &endpoints);
        let mut all = shown.clone();
        all.extend(extras(read));
        (shown, all)
    }

    fn daemon(&self, cx: &Context<Self>) -> Daemon {
        let mut daemon = Daemon::detached();
        daemon.acting = self.acts.acting();
        if let Some(bridge) = cx.try_global::<AppBridge>() {
            let snapshot = bridge.0.snapshot();
            daemon.bridge = snapshot.attached.then(|| snapshot.state.is_on());
        }
        if let Some(feed) = cx.try_global::<AppSwitchFeed>() {
            let s = feed.0.switches();
            daemon.memory = feed.0.restart().memory();
            if s.attached {
                daemon.accounts = Some(s.is_on(Switch::Accounts));
                daemon.vault = Some(s.is_on(Switch::Vault));
                daemon.install = Some(s.is_on(Switch::Install));
                daemon.machines = Some(s.is_on(Switch::Machines));
                daemon.bots = Some(s.is_on(Switch::Bots));
            }
        }
        daemon
    }

    fn set_switch(&mut self, area: Area, on: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (Some(actions), Some(bridge), Some(feed)) = (
            cx.try_global::<AppActions>().map(|g| g.0.clone()),
            cx.try_global::<AppBridge>().map(|g| g.0.clone()),
            cx.try_global::<AppSwitchFeed>().map(|g| g.0.clone()),
        ) else {
            return;
        };
        let live = LiveTurnOn {
            actions,
            bridge,
            feed,
        };
        self.busy = Some(area);
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { live.set(area, on) })
                .await;
            this.update(cx, |view, cx| {
                view.busy = None;
                if let Err(e) = result {
                    view.error = Some(e);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn refresh_search(cx: &mut Context<Self>) {
        if let Some(search) = cx.try_global::<AppSearch>().map(|g| g.0.clone()) {
            cx.background_executor()
                .spawn(async move {
                    search.refresh().ok();
                })
                .detach();
        }
    }

    pub(super) fn apply(&mut self, row: &Row, option: &str, cx: &mut Context<Self>) {
        let Some((key, value)) = change(row, option) else {
            return;
        };
        self.write(key, value, cx);
    }

    fn reset(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(value) = reset_value(key) else {
            return;
        };
        self.write(key, value, cx);
    }

    fn write(&mut self, key: &'static str, value: Value, cx: &mut Context<Self>) {
        if let Some(store) = &mut self.store {
            if let Err(e) = store.set(key, value.clone()) {
                self.error = Some(e.to_string());
                cx.notify();
                return;
            }
        }
        self.error = None;
        if let Some(accounts) = cx.try_global::<AppAccounts>().map(|g| g.0.clone()) {
            let (key, sent) = (key.to_owned(), value.clone());
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = accounts.send_limit_setting(&key, &sent) {
                        eprintln!("settings: {key} didn't reach the daemon ({e})");
                    }
                })
                .detach();
        }
        if super::search_rows::is_search_key(key) || super::semantic::is_semantic_key(key) {
            Self::refresh_search(cx);
        }
        self.values.insert(key.to_owned(), value.clone());
        if key == super::sidecar_rows::CHANNEL_KEY {
            self.ask_sidecar(cx);
        }
        cx.emit(SettingChanged {
            key: key.to_owned(),
            value,
        });
        cx.notify();
    }

    fn choice_list(
        &self,
        row: &Row,
        options: &[(&'static str, &'static str)],
        selected: &str,
        i: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .min_w(px(0.0))
            .pb(px(4.0))
            .children(options.iter().map(|(value, title)| {
                let r = row.clone();
                let value = (*value).to_owned();
                MenuItem::new(format!("setting-{i}-{value}"), *title)
                    .checked(selected == value)
                    .build(a)
                    .on_click(cx.listener(move |this, _, _, cx| this.apply(&r, &value, cx)))
            }))
    }

    fn section_view(
        &self,
        section: &Section,
        n: &mut usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut rows = card(a).flex().flex_col().min_w(px(0.0));
        for (k, row) in section.rows.iter().enumerate() {
            *n += 1;
            let note = match &row.field {
                Field::ReadOnly {
                    note: Some(note), ..
                } => Some(label(&sentence(note), TypeRole::Meta, Ink::TextFaint, a)),
                Field::Shortcut(slot, _) => self.shortcut_note(*slot, a, cx),
                Field::List { options, selected } => {
                    Some(self.choice_list(row, options, selected, *n, a, cx))
                }
                Field::Categories(rows) => Some(super::search_rows_view::categories_block(
                    row, rows, *n, a, cx,
                )),
                Field::ClaudeAccounts(rows) => Some(super::delegate_rows_view::accounts_block(
                    row, rows, *n, a, cx,
                )),
                Field::PoolAccounts(rows) => Some(super::delegate_pool_rows_view::accounts_block(
                    row, rows, *n, a, cx,
                )),
                Field::Semantic(model) => Some(super::semantic_view::block(row, model, *n, a, cx)),
                _ => None,
            };
            let resets =
                self.page == Page::Changed && self.query.trim().is_empty() && !row.key.is_empty();
            let reset = resets.then(|| {
                let key = row.key;
                button(
                    SharedString::from(format!("setting-{}-reset", *n)),
                    t::settings::reset(),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.reset(key, cx)))
            });
            let marked = self.marks(row.key);
            let title_name = format!("setting-title-{}", row.key);
            let title = if !self.query.trim().is_empty() && !row.key.is_empty() {
                let key = row.key;
                div().flex_1().min_w(px(TITLE_MIN)).child(
                    div()
                        .id(SharedString::from(format!("setting-{}-open", *n)))
                        .cursor_pointer()
                        .child(label(row.title, TypeRole::Body, Ink::Accent, a))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_at(key, cx))),
                )
            } else {
                label(row.title, TypeRole::Body, Ink::Text, a)
                    .flex_1()
                    .min_w(px(TITLE_MIN))
            };
            rows = rows.child(
                div()
                    .when(marked, |r| {
                        r.rounded(px(RADIUS_MD))
                            .fill(Ink::AccentWash, a)
                            .child(self.reveal_probe())
                    })
                    .relative()
                    .min_w(px(0.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when(k > 0, |r| {
                        r.border_t(px(1.0))
                            .border_color(hsla(Ink::Hairline.color(a)))
                    })
                    .child(
                        div()
                            .min_h(px(24.0))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(12.0))
                            .gap_y(px(6.0))
                            .child(title.debug_selector(move || title_name))
                            .child(self.field(row, *n, a, cx).flex_shrink_0())
                            .children(reset),
                    )
                    .children(about(row).map(|text| label(text, TypeRole::Meta, Ink::TextFaint, a)))
                    .children(note),
            );
        }
        div()
            .flex()
            .flex_col()
            .min_w(px(0.0))
            .gap(px(6.0))
            .child(label(section.title, TypeRole::Section, Ink::TextFaint, a))
            .child(rows)
            .children(
                section
                    .footer
                    .map(|f| label(f, TypeRole::Meta, Ink::TextFaint, a)),
            )
    }

    fn press(&mut self, press: Press, cx: &mut Context<Self>) {
        match press {
            Press::PlaySound => {
                #[cfg(target_os = "macos")]
                crate::mac::sound::play();
            }
            Press::OpenNotificationSettings => {
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
                    .spawn();
            }
            Press::ManageEndpoints => self.manage_endpoints(cx),
        }
        cx.notify();
    }

    fn field(&self, row: &Row, i: usize, a: Appearance, cx: &mut Context<Self>) -> Div {
        let id = |part: &str| SharedString::from(format!("setting-{i}-{part}"));
        match &row.field {
            Field::Semantic(model) => {
                let r = row.clone();
                div().child(
                    switch(id("switch"), model.on, a)
                        .on_click(cx.listener(move |this, _, _, cx| this.apply(&r, "", cx))),
                )
            }
            Field::Toggle { on, .. } => {
                let r = row.clone();
                div().child(
                    switch(id("switch"), *on, a)
                        .on_click(cx.listener(move |this, _, _, cx| this.apply(&r, "", cx))),
                )
            }
            Field::Choice { options, selected } => div()
                .flex()
                .p(px(2.0))
                .gap(px(2.0))
                .rounded(px(RADIUS_SM))
                .fill(Ink::Raised, a)
                .children(options.iter().map(|(value, title)| {
                    let r = row.clone();
                    let value = (*value).to_owned();
                    let kind = if *selected == value {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    };
                    button(id(&value), title, kind, PartState::Rest, a)
                        .on_click(cx.listener(move |this, _, _, cx| this.apply(&r, &value, cx)))
                })),
            Field::Stepper { value, unit, .. } => {
                let shown = match unit {
                    Unit::Percent => t::settings::stepper_percent(*value),
                    Unit::Minutes => t::settings::stepper_minutes(*value),
                    Unit::Gigabytes => t::settings::stepper_gigabytes(*value),
                };
                let (down, up) = (row.clone(), row.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        icon_button(
                            id("down"),
                            Icon::Minus,
                            ButtonKind::Secondary,
                            PartState::Rest,
                            a,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.apply(&down, "-1", cx))),
                    )
                    .child(label(&shown, TypeRole::Label, Ink::Text, a))
                    .child(
                        icon_button(
                            id("up"),
                            Icon::Plus,
                            ButtonKind::Secondary,
                            PartState::Rest,
                            a,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.apply(&up, "+1", cx))),
                    )
            }
            Field::Daemon { area, on } => {
                let (area, on) = (*area, *on);
                match on {
                    Some(on) if self.busy != Some(area) => {
                        div().child(switch(id("daemon"), on, a).on_click(
                            cx.listener(move |this, _, _, cx| this.set_switch(area, !on, cx)),
                        ))
                    }
                    Some(on) => div().opacity(0.5).child(switch(id("daemon"), on, a)),
                    None => div().opacity(0.4).child(switch(id("daemon"), false, a)),
                }
            }
            Field::Shortcut(slot, setting) => self.shortcut_field(*slot, *setting, a, cx),
            Field::Press(press) => {
                let press = *press;
                let title = match press {
                    Press::PlaySound => t::settings::attention_play(),
                    Press::OpenNotificationSettings => t::settings::attention_open_settings(),
                    Press::ManageEndpoints => t::settings::agent_manage_in_accounts(),
                };
                div().child(
                    button(
                        id("press"),
                        title,
                        ButtonKind::Secondary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.press(press, cx))),
                )
            }
            Field::List { .. }
            | Field::Categories(_)
            | Field::ClaudeAccounts(_)
            | Field::PoolAccounts(_) => div(),
            Field::ReadOnly { value, .. } => div()
                .px(px(8.0))
                .h(px(20.0))
                .flex()
                .items_center()
                .rounded_full()
                .fill(Ink::Raised, a)
                .child(label(value, TypeRole::Label, Ink::TextMuted, a)),
        }
    }
}

pub(super) fn switch(id: SharedString, on: bool, a: Appearance) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(32.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .when(on, |s| s.justify_end())
        .fill(if on { Ink::Accent } else { Ink::Raised }, a)
        .cursor_pointer()
        .child(div().size(px(14.0)).rounded_full().bg(gpui::white()))
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame_settle(cx);
        let a = window_appearance(window);
        let values = self.values.clone();
        let read = move |key: &str| values.get(key).cloned();
        let (shown, all) = self.indexed(&read, cx);
        self.search_editor(cx);
        let width = self.frame_width(window);
        let sidebar = self.frame_sidebar(width).map(|width| SheetPart {
            width,
            body: self.sidebar_body(&all, &read, true, a, window, cx),
        });
        let divider = sidebar.as_ref().map(|part| part.width);
        let main = match sidebar {
            Some(_) => self.page_body(shown, all, &read, a, cx),
            None => self.narrow_body(shown, all, &read, a, window, cx),
        };
        let divider = divider.map(|x| self.frame_divider(x, a, cx));
        let body = sheet_columns(sidebar, main, None, a)
            .relative()
            .children(divider);
        Self::follow_frame_drags(div(), cx)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Settings,
                t::settings::title(),
                Vec::new(),
                a,
                cx,
            ))
            .child(body)
            .children(self.error.as_deref().map(|e| {
                label(e, TypeRole::Meta, Ink::Needs, a)
                    .px(px(SIDE_PADDING))
                    .pb(px(10.0))
            }))
            .children(self.costs_overlay())
            .children(self.checks_overlay(cx))
            .children(self.frame_overlays(cx))
    }
}

pub struct BannersView {
    pub banners: Banners,
}

impl Render for BannersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let rows = self.banners.all().iter().enumerate().map(|(i, b)| {
            let dismiss = icon_button(
                SharedString::from(format!("banner-dismiss-{i}")),
                Icon::Close,
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.banners.dismiss(i);
                cx.notify();
            }));
            let fill = match b.kind {
                super::banner::Kind::Error => Ink::Card,
                _ => Ink::AccentWash,
            };
            div()
                .w_full()
                .pl(px(14.0))
                .pr(px(6.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(RADIUS_MD))
                .fill(fill, a)
                .border(px(1.0))
                .border_color(hsla(Ink::Hairline.color(a)))
                .child(
                    icon(b.icon(), TypeRole::Label.spec().size, b.ink(), a)
                        .w(px(16.0))
                        .flex_shrink_0()
                        .flex()
                        .justify_center(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(
                            b.title
                                .as_deref()
                                .map(|t| label(t, TypeRole::Heading, Ink::Text, a)),
                        )
                        .child(label(&b.text, TypeRole::Label, Ink::Text, a)),
                )
                .child(dismiss)
        });
        div()
            .size_full()
            .p(px(SIDE_PADDING))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .fill(Ink::Window, a)
            .children(rows)
    }
}

#[cfg(test)]
#[path = "settings_marks_tests.rs"]
mod marks_tests;

#[cfg(test)]
#[path = "settings_fit_tests.rs"]
mod fit_tests;
