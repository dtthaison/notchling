mod accounts;
mod adopt;
mod agy_fetch;
mod ask_cards;
mod blocked_strip;
mod branches;
mod branches_panel;
mod bring_back;
mod busy_note;
mod changes;
mod changes_panel;
mod chrome;
mod claude_picks;
#[cfg(test)]
mod claude_picks_tests;
mod cluster;
#[cfg(test)]
mod codex_account_tests;
mod completed;
mod composer;
mod composer_suggestion;
mod continue_on;
mod conversation;
mod conversation_list;
mod conversation_view;
mod copy;
mod copy_menu;
mod dialog_card;
mod diff_panel;
mod drop;
mod file_actions;
mod file_edit;
mod file_view;
mod first_turn;
mod folder_strip;
#[cfg(test)]
mod folder_strip_tests;
mod gate_line;
mod grants;
mod header;
mod html_panel;
#[cfg(test)]
mod image_shape_tests;
mod inbox;
mod inspector;
mod limit_ring;
pub mod list_probe;
mod list_probe_run;
mod load;
mod login_banner;
#[cfg(test)]
mod login_banner_tests;
mod markdown;
mod mcp_add;
pub mod mcp_section;
mod message_actions;
mod native_spin;
mod notchling_state;
mod occlusion;
mod opinions;
mod outbox_edit;
mod outbox_keep;
mod outbox_rows;
#[cfg(test)]
mod outbox_wake_tests;
mod page_panel;
mod paged_rows;
pub mod pane;
mod panels;
mod phone;
mod picture_note;
mod prompts;
mod reload;
mod rename;
mod render_map;
mod repo;
mod repo_section;
mod resume;
mod root;
mod row_blocks;
mod row_menu;
mod row_select;
pub mod scroll_probe;
mod select;
mod sending;
mod session_actions;
mod sheets;
mod shell_live;
mod shell_probe;
mod sidebar;
mod simulator;
mod slash_menu;
mod slash_unknown_row;
mod steps_view;
mod stopping;
mod subagent;
mod tasks;
mod terminal;
mod tool;
mod tools;
mod turn_failed;
#[cfg(test)]
mod turn_failed_view_tests;
mod unsure_note;
mod vault_cards;
mod whats_new;
mod worktrees_ask;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{div, prelude::*, px, Context, Entity, ExternalPaths, Render, Subscription, Window};
use notchling_engine::catalog::{ModelInfo, Tool as CatalogTool};
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::subagents::Subagent;
use notchling_kit::labels::Corner;
use notchling_kit::ui::{
    parts_on, resize_edges, set_parts, window_appearance, KitPart, KitStyled, TopBorder,
};
use notchling_kit::Ink;
use notchling_platform::watch::{Batch, Watcher};

use crate::chat::activity::{self, Activity};
use crate::chat::data::{DataRoot, Loaded, Loader, Session, Tool};
use crate::chat::log::Change;
use crate::chat::message_meta;
use crate::chat::pending_child::PendingChild;
use crate::chat::reload::{watch_config, ReloadGate};
use crate::chat::sidebar::{row_for, Pending, PendingSession};
use crate::inbox::feed::InboxFeed;
use crate::inbox::view::InboxPanelView;
use crate::phone::bridge::Bridge;
use crate::phone::view::PhonePanelView;
use crate::search::wire::SessionRef;
use crate::session_source::SessionSource;

const TICK: Duration = Duration::from_millis(500);

pub const EXPAND_ENV: &str = "NOTCHLING_RENDER_EXPAND";
pub const RUN_ENV: &str = "NOTCHLING_RENDER_RUN";
pub const PARTS_ENV: &str = "NOTCHLING_RENDER_PARTS";
pub const LATEST_ENV: &str = "NOTCHLING_RENDER_LATEST";
pub const TYPED_ENV: &str = "NOTCHLING_RENDER_TYPED";
pub const WORKING_ENV: &str = "NOTCHLING_RENDER_WORKING";
pub const ADD_ENV: &str = "NOTCHLING_RENDER_ADD";
pub const PICKER_ENV: &str = "NOTCHLING_RENDER_PICKER";
pub const LIMITS_ENV: &str = limit_ring::LIMITS_ENV;
pub const TASKS_OPEN_ENV: &str = "NOTCHLING_RENDER_TASKS_OPEN";
pub const SIDEBAR_HIDDEN_ENV: &str = "NOTCHLING_RENDER_SIDEBAR_HIDDEN";
pub const DETAILS_HIDDEN_ENV: &str = "NOTCHLING_RENDER_DETAILS_HIDDEN";
pub const ACTIONS_ENV: &str = "NOTCHLING_RENDER_ACTIONS";
pub const DROP_ENV: &str = drop::PREVIEW_ENV;
pub const PROMPT_ENV: &str = "NOTCHLING_RENDER_PROMPT";
pub const TERMINAL_ENV: &str = terminal::RENDER_ENV;
pub const SIMULATOR_ENV: &str = simulator::RENDER_ENV;
pub const SLASH_ENV: &str = "NOTCHLING_RENDER_SLASH";
pub const ROW_MENU_ENV: &str = "NOTCHLING_RENDER_ROW_MENU";
pub const COPY_MENU_ENV: &str = "NOTCHLING_RENDER_COPY_MENU";
pub const ACCOUNT_MENU_ENV: &str = "NOTCHLING_RENDER_ACCOUNT_MENU";
pub const PAGE_ENV: &str = page_panel::PAGE_ENV;
pub use page_panel::open_file_in_chat;
pub const INBOX_ENV: &str = "NOTCHLING_RENDER_INBOX";
pub const WHATS_NEW_ENV: &str = "NOTCHLING_RENDER_WHATS_NEW";
pub const REMOTE_ENV: &str = "NOTCHLING_RENDER_REMOTE";
pub const SENDING_ENV: &str = "NOTCHLING_RENDER_SENDING";
pub const OUTBOX_ENV: &str = "NOTCHLING_RENDER_OUTBOX";
pub const COMPLETED_ENV: &str = "NOTCHLING_RENDER_COMPLETED";
pub const COMPACT_FAILED_ENV: &str = "NOTCHLING_RENDER_COMPACT_FAILED";

fn switch(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "1")
}

pub fn bench_point(size: gpui::Size<gpui::Pixels>) -> gpui::Point<gpui::Pixels> {
    let sidebar = crate::chat::panels::SIDEBAR_DEFAULT;
    let column = (f32::from(size.width) - sidebar - inspector::WIDTH).max(0.0);
    gpui::point(px(sidebar + column / 2.0), size.height / 2.0)
}

pub struct ChatView {
    root: DataRoot,
    sessions: Vec<Session>,
    new_drafts: Vec<Session>,
    new_session_seq: u64,
    selected: Option<String>,
    blocked_preview: bool,
    gate_preview: Option<crate::chat::gate_feed::GateRow>,
    conversation: Arc<Conversation>,
    subagents: Vec<Subagent>,
    subagent_rows: Vec<crate::chat::inspector::SubagentRow>,
    subagent_counts: crate::chat::paging::Counts,
    more_subagents: usize,
    open_groups: HashSet<String>,
    more_under: HashMap<String, usize>,
    completed_open: bool,
    past: crate::chat::sidebar_completed::Past,
    shells: crate::chat::shell_list::Listing,
    fan_shells: Vec<notchling_engine::transcript::model::BackgroundShell>,
    shell_page: crate::chat::shell_list::ShellPage,
    open_subagent: Option<crate::chat::subagent_view::Open>,
    pictures_of: (Option<String>, Option<String>),
    now_ms: i64,
    loader: Option<Loader>,
    load_again: bool,
    loading: bool,
    gate: ReloadGate,
    outside: crate::chat::outside_file::OutsideFile,
    source: Arc<SessionSource>,
    seen_generation: u64,
    seen_catalog: u64,
    daemon_note: Option<&'static str>,
    daemon_held: Option<String>,
    catalog: HashMap<CatalogTool, Vec<ModelInfo>>,
    watch: Option<(Watcher, Receiver<Batch>)>,
    parts: pane::Parts,
    row_accounts: Vec<Option<(String, bool)>>,
    chrome: Entity<pane::Chrome>,
    tasks_open_preview: bool,
    drop_preview: bool,
    drop_open_preview: bool,
    outbox_preview: Option<Vec<crate::chat::outbox::Bubble>>,
    busy: crate::chat::busy::Reading,
    outbox_second: Option<i64>,
    overlay_open: bool,
    page_covered: bool,
    activity_drawn: std::cell::Cell<Option<i64>>,
    tools: tools::ChatTools,
    sheet: Option<sheets::Sheet>,
    bridge: Arc<Bridge>,
    phone: Option<Entity<PhonePanelView>>,
    phone_dot: bool,
    acting_shown: (crate::acting::Acting, bool),
    cluster: Arc<crate::cluster::feed::ClusterFeed>,
    seen_cluster: u64,
    followed: crate::chat::remote_follow::Follow,
    seen_nodes: crate::chat::sidebar_node::Nodes,
    remote_preview: bool,
    remote_shell: bool,
    inbox: Arc<InboxFeed>,
    inbox_panel: Option<Entity<InboxPanelView>>,
    inbox_return: Option<i32>,
    seen_inbox: u64,
    pending_session: Option<PendingSession>,
    pending_agents: Vec<load::PendingAgent>,
    pending_child: Option<PendingChild>,
    pending_ask: Option<crate::chat::pending_ask::PendingAsk>,
    closed: std::collections::HashMap<String, f64>,
    tasks_seen: std::collections::HashMap<String, crate::chat::tasks_bar::Seen>,
    used: std::collections::HashMap<String, f64>,
    delegated: std::collections::HashSet<String>,
    pruned: std::collections::HashSet<String>,
    job_parents: std::collections::HashSet<String>,
    folders_gone: std::collections::HashSet<String>,
    accounts: Arc<crate::accounts::store::Accounts>,
    switches: Arc<crate::switches::feed::SwitchFeed>,
    prompt: prompts::State,
    asks: ask_cards::State,
    vault: vault_cards::State,
    composer: composer::State,
    limit_ring: limit_ring::State,
    account_menu: bool,
    row_menu: Option<row_menu::RowMenu>,
    use_chrome: crate::chat::chrome::State,
    reload: crate::chat::session_reload::State,
    reload_view: Option<gpui::WeakEntity<crate::sheets::reload_view::ReloadView>>,
    copy_menu: Option<copy_menu::CopyMenu>,
    keys: copy::Keys,
    accounts_polled_ms: i64,
    sidebar_hidden: bool,
    details_hidden: bool,
    panels: panels::State,
    shell_probe: shell_probe::Probe,
    shell_live: crate::chat::shell_live::Live,
    page: page_panel::State,
    repo: repo::State,
    mcp: crate::chat::mcp_servers::State,
    access: crate::chat::say_grants::Access,
    terminal: terminal::State,
    simulator: simulator::State,
    slash: crate::chat::slash_menu::SlashMenu,
    slash_cache: crate::chat::slash_menu::CommandCache,
    slash_preview: Option<String>,
    _appearance_changes: Subscription,
    _parts_escape: Subscription,
    _activation: Subscription,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl ChatView {
    pub fn new(root: DataRoot, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = ChatView::with_source(root, Arc::new(SessionSource::files()), window, cx);
        view.parts.conversation.update(cx, |v, _| {
            v.s.expand_all = switch(EXPAND_ENV);
            v.s.latest_preview = switch(LATEST_ENV);
            v.s.actions_preview = switch(ACTIONS_ENV);
            v.s.run_preview = switch(RUN_ENV);
        });
        view.tasks_open_preview = switch(TASKS_OPEN_ENV);
        if switch(grants::ACCESS_ENV) {
            view.access
                .show_preview(crate::chat::say_grants::preview(now_ms()));
        }
        if let Some(mode) = std::env::var_os(COMPLETED_ENV) {
            view.preview_completed(mode == "more", cx);
        }
        view.drop_preview = switch(DROP_ENV);
        view.drop_open_preview = switch(drop::OPEN_ENV);
        view.limit_ring = limit_ring::State::preview(switch(LIMITS_ENV));
        view.preview_composer(
            composer::Preview {
                typed: switch(TYPED_ENV),
                working: switch(WORKING_ENV),
                menu: switch(ADD_ENV),
                picker: std::env::var(PICKER_ENV)
                    .ok()
                    .and_then(|v| crate::chat::claude_picker::Kind::parse(&v)),
            },
            cx,
        );
        if let Some(preview) = std::env::var(PROMPT_ENV)
            .ok()
            .and_then(|v| crate::chat::prompts::Preview::parse(&v))
        {
            view.prompt.apply_preview(preview);
        }
        if let Ok(state) = std::env::var(ask_cards::ASK_ENV) {
            view.asks = ask_cards::State::preview(&state);
        }
        if let Ok(kind) = std::env::var(vault_cards::VAULT_ENV) {
            view.vault = vault_cards::State::preview(&kind, cx);
        }
        view.tools.preview_sending = switch(SENDING_ENV);
        view.tools.preview_compact_failed = std::env::var(COMPACT_FAILED_ENV)
            .ok()
            .and_then(|how| crate::chat::renders::compact_failed_preview(&how));
        view.outbox_preview = std::env::var(OUTBOX_ENV)
            .ok()
            .and_then(|how| crate::chat::renders::outbox_preview(&how));
        view.sidebar_hidden = switch(SIDEBAR_HIDDEN_ENV);
        view.details_hidden = switch(DETAILS_HIDDEN_ENV);
        view.force_panel_widths();
        view.slash_preview = std::env::var(SLASH_ENV).ok();
        view.load_closed();
        if let Ok(how) = std::env::var(TERMINAL_ENV) {
            view.render_terminal(&how, cx);
        }
        if let Ok(how) = std::env::var(SIMULATOR_ENV) {
            view.render_simulator(&how, cx);
        }
        if let Ok(how) = std::env::var(ROW_MENU_ENV) {
            let job = ["job", "confirm", "keep", "chrome-on", "chrome-off"].contains(&how.as_str());
            if how.starts_with("chrome-") {
                view.use_chrome
                    .on
                    .insert("fix-the-bug".into(), how == "chrome-on");
            }
            if how == "keep" {
                view.cluster = Arc::new(crate::cluster::feed::ClusterFeed::fixed(
                    crate::cluster::renders::keep_model("fix-the-bug"),
                ));
            }
            view.row_menu = Some(row_menu::RowMenu {
                row_id: if job { "fix-the-bug" } else { "render-session" }.into(),
                at: gpui::point(px(120.0), px(110.0)),
                confirm_remove: how == "confirm",
            });
        }
        view.account_menu = switch(ACCOUNT_MENU_ENV);
        if let Ok(how) = std::env::var(COPY_MENU_ENV) {
            view.copy_menu = Some(copy_menu::CopyMenu {
                at: gpui::point(px(520.0), px(240.0)),
                enabled: how != "off",
                target: match how.as_str() {
                    "link" => Some(crate::chat::link_target::Target::Link(
                        "https://example.com/docs/a/long/page".into(),
                    )),
                    "path" => Some(crate::chat::link_target::Target::Path(
                        "/work/app/scripts/report-role-grants.ts".into(),
                    )),
                    _ => None,
                },
            });
        }
        if switch(INBOX_ENV) {
            view.preview_inbox(cx);
        }
        if switch(blocked_strip::BLOCKED_ENV) {
            view.blocked_preview = true;
        }
        if let Ok(kind) = std::env::var(gate_line::GATE_ENV) {
            view.gate_preview = gate_line::preview(&kind);
        }
        match std::env::var(REMOTE_ENV).as_deref() {
            Ok("1") => view.preview_remote(false),
            Ok("shell") => view.preview_remote(true),
            _ => {}
        }
        if let Ok(id) = std::env::var(PAGE_ENV) {
            view.page.preview(&id);
        }
        if let Ok(path) = std::env::var(page_panel::FILE_ENV) {
            view.page.preview_file(&path);
            if let Ok(rows) = std::env::var(page_panel::ROWS_ENV) {
                for number in rows.split(',').filter_map(|n| n.trim().parse().ok()) {
                    view.toggle_line(number, cx);
                }
            }
            if let Ok(how) = std::env::var(page_panel::HTML_ENV) {
                view.preview_html(&how, window, cx);
            }
        }
        view.page.render_only = true;
        if switch(PARTS_ENV) {
            set_parts(cx, true);
        }
        if switch(WHATS_NEW_ENV) {
            view.open_whats_new(cx);
        }
        view
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_hidden = !self.sidebar_hidden;
        self.panels_changed(cx);
        cx.notify();
    }

    pub(super) fn toggle_details(&mut self, cx: &mut Context<Self>) {
        use crate::chat::panels::{hide_step, HideStep};
        match hide_step(
            self.page.is_open(),
            self.repo.changes_shown,
            self.repo.branches_shown,
        ) {
            HideStep::ClosePage => return self.close_page(cx),
            HideStep::CloseChanges => return self.close_changes(cx),
            HideStep::CloseBranches => return self.close_branches(cx),
            HideStep::HideDetails => {}
        }
        self.details_hidden = !self.details_hidden;
        self.panels_changed(cx);
        self.git_ask(crate::chat::git::Why::Opened, cx);
        cx.notify();
    }

    pub fn with_source(
        root: DataRoot,
        source: Arc<SessionSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        let changes = window.observe_window_appearance(move |_, cx| {
            this.update(cx, |view, cx| {
                cx.notify();
                view.redraw_parts(cx);
            })
            .ok();
        });
        let watch = Watcher::start(root.watch_folders(), watch_config()).ok();
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.notchling_activated(cx);
                this.git_ask(crate::chat::git::Why::Opened, cx);
            } else {
                this.inbox_return = None;
            }
        });
        let parts_escape = cx.observe_keystrokes(|this, event, window, cx| {
            let keys = &event.keystroke;
            if keys.key == "s"
                && keys.modifiers.platform
                && keys.modifiers.control
                && window.is_window_active()
            {
                this.toggle_sidebar(cx);
                return;
            }
            if keys.key == "["
                && keys.modifiers.platform
                && window.is_window_active()
                && this.open_subagent.is_some()
            {
                this.close_subagent(cx);
                return;
            }
            if keys.key != "escape" || this.terminal_has_keys(window) {
                return;
            }
            let note_escape = this
                .inbox_panel
                .clone()
                .is_some_and(|panel| panel.update(cx, |view, _| view.took_escape()));
            if note_escape {
                return;
            }
            use crate::chat::escape::{escape, Escape, Open};
            let open = Open {
                parts: parts_on(cx),
                menu: this.composer.is_open() || this.tools.picker.is_some(),
                popup: this.sheet.is_some()
                    || this.phone.is_some()
                    || this.inbox_panel.is_some()
                    || this.account_menu
                    || this.row_menu.is_some()
                    || this.copy_menu.is_some(),
                subagent: this.open_subagent.is_some(),
                working: this.selected_can_stop(),
            };
            match escape(open) {
                Escape::HideParts => set_parts(cx, false),
                Escape::CloseMenu => {
                    this.composer.close_menu();
                    this.tools.picker = None;
                    cx.notify();
                }
                Escape::ClosePopup => {
                    this.close_sheet();
                    this.phone = None;
                    this.inbox_panel = None;
                    this.account_menu = false;
                    this.row_menu = None;
                    this.copy_menu = None;
                    cx.notify();
                }
                Escape::CloseSubagent => this.close_subagent(cx),
                Escape::Stop => this.stop(cx),
                Escape::Nothing => {
                    if let Some(row) = this.selected.clone() {
                        this.tools.gate.unmark(&row);
                        cx.notify();
                    }
                }
            }
        });
        let (accounts, switches) = crate::accounts::window::app_stores(cx);
        let agy_channel = tools::channel_in(&root);
        let agy_remote_in = tools::remote_in(&root);
        let mut view = ChatView {
            accounts,
            switches,
            prompt: prompts::State::new(None, cx),
            asks: ask_cards::State::default(),
            vault: vault_cards::State::default(),
            composer: composer::State::default(),
            limit_ring: limit_ring::State::default(),
            account_menu: false,
            row_menu: None,
            use_chrome: crate::chat::chrome::State::default(),
            reload: crate::chat::session_reload::State::default(),
            reload_view: None,
            copy_menu: None,
            keys: copy::Keys::new(cx),
            accounts_polled_ms: 0,
            loader: Some(Loader::new(root.clone()).quick_on_switch()),
            root,
            sessions: Vec::new(),
            new_drafts: Vec::new(),
            new_session_seq: 0,
            selected: None,
            blocked_preview: false,
            gate_preview: None,
            conversation: Arc::default(),
            subagents: Vec::new(),
            subagent_rows: Vec::new(),
            subagent_counts: Default::default(),
            more_subagents: 0,
            open_groups: HashSet::new(),
            more_under: HashMap::new(),
            completed_open: false,
            past: crate::chat::sidebar_completed::Past::new(),
            shells: Default::default(),
            fan_shells: Vec::new(),
            shell_page: Default::default(),
            open_subagent: None,
            pictures_of: Default::default(),
            now_ms: 0,
            load_again: false,
            loading: true,
            gate: ReloadGate::default(),
            outside: Default::default(),
            seen_generation: source.generation(),
            seen_catalog: source.catalog_generation(),
            daemon_note: source.view().note(),
            daemon_held: source.view().holder_words(),
            catalog: CatalogTool::PROVIDERS
                .into_iter()
                .map(|tool| (tool, source.catalog(tool)))
                .collect(),
            source,
            watch,
            parts: {
                let chat = cx.entity();
                pane::Parts::new(&chat, cx)
            },
            row_accounts: Vec::new(),
            chrome: cx.new(|_| pane::Chrome),
            tasks_open_preview: false,
            drop_preview: false,
            drop_open_preview: false,
            outbox_preview: None,
            busy: crate::chat::busy::Reading::default(),
            outbox_second: None,
            sidebar_hidden: false,
            details_hidden: false,
            panels: Default::default(),
            shell_probe: shell_probe::Probe::default(),
            shell_live: crate::chat::shell_live::Live::default(),
            page: page_panel::State::default(),
            repo: repo::State::default(),
            mcp: crate::chat::mcp_servers::State::default(),
            access: Default::default(),
            terminal: terminal::State::default(),
            simulator: simulator::State::default(),
            slash: Default::default(),
            slash_cache: Default::default(),
            slash_preview: None,
            overlay_open: false,
            page_covered: false,
            activity_drawn: std::cell::Cell::new(None),
            tools: tools::ChatTools::new(cx)
                .with_channel(agy_channel)
                .with_remote_in(agy_remote_in),
            sheet: None,
            bridge: phone::app_bridge(cx),
            phone: None,
            phone_dot: false,
            acting_shown: (crate::acting::Acting::Detached, false),
            cluster: cluster::app_cluster(cx),
            seen_cluster: 0,
            followed: Default::default(),
            seen_nodes: Default::default(),
            remote_preview: false,
            remote_shell: false,
            inbox: inbox::app_inbox(cx),
            inbox_panel: None,
            inbox_return: None,
            seen_inbox: 0,
            pending_session: None,
            pending_agents: Vec::new(),
            pending_child: None,
            pending_ask: None,
            closed: std::collections::HashMap::new(),
            used: std::collections::HashMap::new(),
            delegated: std::collections::HashSet::new(),
            pruned: std::collections::HashSet::new(),
            job_parents: std::collections::HashSet::new(),
            folders_gone: std::collections::HashSet::new(),
            tasks_seen: std::collections::HashMap::new(),
            _appearance_changes: changes,
            _parts_escape: parts_escape,
            _activation: activation,
        };
        view.restore_panels(window);
        cx.on_app_quit(|this, _| {
            this.save_panels_now();
            async {}
        })
        .detach();
        cx.on_release(|this, cx| {
            this.file_window_closed(cx);
            this.save_panels_now();
        })
        .detach();
        view.restore_drafts(cx);
        view.start_load(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this.update(cx, |view, cx| view.tick(cx)).is_err() {
                break;
            }
        })
        .detach();
        view.open_whats_new_once(cx);
        view
    }

    pub fn bench_type(&mut self, text: &str, cx: &mut Context<Self>) {
        self.tools
            .editor
            .update(cx, |editor, cx| editor.insert(text, cx));
    }

    pub fn bench_sending(&mut self, cx: &mut Context<Self>) -> bool {
        let idle = self
            .sessions
            .iter()
            .find(|s| !self.tools.live.is_working(&s.agent.id) && !tool::adapter(s).working(s))
            .map(|s| s.agent.id.clone());
        let Some(id) = idle else {
            return false;
        };
        self.select(&id, cx);
        self.tools.preview_sending = true;
        cx.notify();
        true
    }

    pub fn bench_panels(&mut self, n: u64, cx: &mut Context<Self>) {
        let wiggle = if n.is_multiple_of(2) { 0.0 } else { 24.0 };
        self.panels.preferred.sidebar = crate::chat::panels::SIDEBAR_DEFAULT + wiggle;
        cx.notify();
    }

    pub fn bench_soak(&mut self, n: u64, cx: &mut Context<Self>) {
        let mut ids: Vec<String> = self.sessions.iter().map(|s| s.agent.id.clone()).collect();
        ids.sort();
        if let Some(id) = ids.get(n as usize % ids.len().max(1)) {
            self.select(id, cx);
        }
    }

    pub fn bench_reload(&mut self, cx: &mut Context<Self>) {
        self.reload_now(cx);
    }

    pub fn bench_menu(&mut self, cx: &mut Context<Self>) {
        self.toggle_account_menu(cx);
    }

    pub fn terminals_held(&self) -> (usize, usize) {
        self.terminal.held()
    }

    pub fn selected_session(&self) -> Option<&Session> {
        self.sessions
            .iter()
            .find(|s| Some(&s.agent.id) == self.selected.as_ref())
    }

    pub(super) fn activity_line(&self) -> Option<Activity> {
        if self.loading {
            return None;
        }
        if let Some(running) = self.running_command() {
            return Some(activity::command(&running, now_ms()));
        }
        self.turn_line(self.selected_working() || self.selected_held_working())
    }

    pub(super) fn stalled_prompt(&self) -> Option<String> {
        if self.loading || self.stopping() {
            return None;
        }
        let session = self.selected_session()?;
        if session.tool != crate::chat::data::Tool::Claude
            || !session.agent.can_reply()
            || self.remote_refused(&session.agent.id, crate::chat::remote_control::Action::Stop)
        {
            return None;
        }
        let retrying = self.tools.retrying.as_ref().is_some_and(|(row, at)| {
            *row == session.agent.id && now_ms() - at < crate::chat::activity::STOPPING_MS * 3
        });
        if retrying || self.running_command().is_some() {
            return None;
        }
        activity::stalled(
            &self.conversation,
            self.selected_working(),
            now_ms() as f64 / 1000.0,
        )
    }
}
