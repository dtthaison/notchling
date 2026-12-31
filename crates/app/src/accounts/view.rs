use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Entity, EventEmitter, Render, SharedString,
    Subscription, Window,
};
use notchling_kit::metric::RADIUS_CARD;
use notchling_kit::ui::{
    resize_edges, scrollable, sheet_columns, window_appearance, KitStyled, SheetPart, TextEditor,
    TextEditorEvent, TopBorder,
};
use notchling_kit::Ink;

use super::browse::{self, Filter};
use super::cost::Range;
use super::flows::{
    move_all_alert, move_all_banner, remove_alert, sign_in_page, Alert, Banner, NOT_A_SIGN_IN_PAGE,
};
use super::model::{Tab, AGENT, CLAUDE_CODE};
use super::store::Accounts;
use super::view_agent::AgentUi;
use super::view_rows::{alert_overlay, AddEvent, RowEvent};
use super::wire::{parse_move_result, Outcome};
use notchling_locale as t;

use crate::vault::copy_name::Copied;

use crate::sheets::view::Dismiss;
use crate::switches::feed::{Changes, SwitchFeed};
use crate::switches::Switches;

const REFRESH_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    RemoveClaude(String),
    RemoveProvider(String, String),
    SwitchProvider(String, String),
    AddProvider(String),
    MoveAll(Option<String>),
    RemoveEndpoint(String),
}

enum Done {
    Nothing,
    Alert(Alert, Pending),
    Open(String),
    SignIn(String),
    Banner(Option<Banner>),
}

pub struct AccountsView {
    pub(super) store: Arc<Accounts>,
    feed: Arc<SwitchFeed>,
    pub(super) tab: Tab,
    pub(super) busy: bool,
    alert: Option<(Alert, Pending)>,
    pub(super) note: Option<String>,
    pub(super) banner: Option<Banner>,
    pub(super) range: Range,
    pub(super) account: String,
    pub(super) in_sheet: bool,
    fixed: Option<(f64, Switches)>,
    seen: Changes,
    pub(super) agent: AgentUi,
    pub(super) github: super::view_github::GithubUi,
    pub(super) filter: Filter,
    pub(super) selected: Option<String>,
    pub(super) search: Entity<TextEditor>,
    _search_events: Subscription,
    pub(super) copied: Copied,
    pub(super) focus_search: Cell<bool>,
    endpoints_seen: Cell<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSessionFor {
    pub endpoint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSessionOn {
    pub account: String,
}

impl EventEmitter<Dismiss> for AccountsView {}
impl EventEmitter<NewSessionFor> for AccountsView {}
impl EventEmitter<NewSessionOn> for AccountsView {}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl AccountsView {
    pub fn live(
        store: Arc<Accounts>,
        feed: Arc<SwitchFeed>,
        in_sheet: bool,
        cx: &mut Context<Self>,
    ) -> AccountsView {
        let (search, search_events) = Self::search_editor(cx);
        let view = AccountsView {
            seen: feed.changes(),
            store,
            feed,
            tab: Tab::Accounts,
            busy: false,
            alert: None,
            note: None,
            banner: None,
            range: Range::Days30,
            account: String::new(),
            in_sheet,
            fixed: None,
            agent: AgentUi::default(),
            github: super::view_github::GithubUi::default(),
            filter: Filter::All,
            selected: None,
            search,
            _search_events: search_events,
            copied: None,
            focus_search: Cell::new(true),
            endpoints_seen: Cell::new(false),
        };
        view.refresh(cx);
        cx.spawn(async move |this, cx| {
            let mut ticks = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                ticks = ticks.wrapping_add(1);
                let due = this.update(cx, |view, cx| {
                    let changes = view.feed.changes();
                    if changes.moves != view.seen.moves {
                        view.move_ended(cx);
                    }
                    let moved = changes != view.seen;
                    view.seen = changes;
                    moved || (ticks as u64).is_multiple_of(REFRESH_EVERY.as_secs())
                });
                match due {
                    Ok(true) => {
                        if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                            break;
                        }
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
        view
    }

    pub fn fixed(
        store: Arc<Accounts>,
        feed: Arc<SwitchFeed>,
        provider: &str,
        tab: Tab,
        now: f64,
        cx: &mut Context<Self>,
    ) -> AccountsView {
        let (search, search_events) = Self::search_editor(cx);
        let filter = if provider == CLAUDE_CODE {
            Filter::All
        } else {
            Filter::Provider(provider.to_owned())
        };
        AccountsView {
            seen: feed.changes(),
            fixed: Some((now, feed.switches())),
            store,
            feed,
            tab,
            busy: false,
            alert: None,
            note: None,
            banner: None,
            range: Range::Days30,
            account: String::new(),
            in_sheet: false,
            agent: AgentUi::default(),
            github: super::view_github::GithubUi::default(),
            filter,
            selected: None,
            search,
            _search_events: search_events,
            copied: None,
            focus_search: Cell::new(true),
            endpoints_seen: Cell::new(true),
        }
    }

    fn search_editor(cx: &mut Context<Self>) -> (Entity<TextEditor>, Subscription) {
        let search =
            cx.new(|cx| TextEditor::new(t::accounts::search_placeholder(), 1, cx).single_line());
        let events = cx.subscribe(&search, |_, _, event: &TextEditorEvent, cx| {
            if *event == TextEditorEvent::Changed {
                cx.notify();
            }
        });
        (search, events)
    }

    pub fn open_menu(&mut self, key: &str) {
        self.selected = Some(key.to_owned());
    }

    pub fn show_provider(&mut self, provider: &str, cx: &mut Context<Self>) {
        self.set_filter(Filter::Provider(provider.to_owned()), cx);
        self.refresh(cx);
    }

    pub(super) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let agent = Filter::Provider(AGENT.into());
        let agent_before = self.filter == agent;
        let agent_now = filter == agent;
        self.filter = filter;
        self.tab = Tab::Accounts;
        if agent_now && !agent_before {
            self.refresh(cx);
        }
        cx.notify();
    }

    pub(super) fn show_cost(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::TokenCost;
        self.refresh(cx);
        cx.notify();
    }

    pub(super) fn select(&mut self, key: String, cx: &mut Context<Self>) {
        self.selected = Some(key);
        cx.notify();
    }

    pub(super) fn copy_email(&mut self, email: &str, cx: &mut Context<Self>) {
        crate::vault::copy_name::copy(&mut self.copied, email, cx);
    }

    pub(super) fn switches(&self) -> Switches {
        match &self.fixed {
            Some((_, s)) => *s,
            None => self.feed.switches(),
        }
    }

    pub(super) fn now(&self) -> f64 {
        self.fixed.map(|(now, _)| now).unwrap_or_else(now_secs)
    }

    pub(super) fn refresh(&self, cx: &mut Context<Self>) {
        self.refresh_with(false, cx);
    }

    pub(super) fn refresh_all(&self, cx: &mut Context<Self>) {
        self.refresh_with(true, cx);
    }

    fn refresh_with(&self, force: bool, cx: &mut Context<Self>) {
        if !self.store.is_live() {
            return;
        }
        let (store, switches, range) = (self.store.clone(), self.switches(), self.range);
        let endpoints = (self.tab == Tab::Accounts
            && self.filter == Filter::Provider(AGENT.into()))
            || !self.endpoints_seen.replace(true);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    if endpoints {
                        store.refresh_endpoints();
                    }
                    if force {
                        store.refresh_all(&switches);
                    } else {
                        store.refresh(&switches);
                    }
                    store.refresh_cost(range.wire());
                })
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn run(
        &mut self,
        job: impl FnOnce(&Accounts, &Switches) -> Result<Done, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.store.is_live() {
            return;
        }
        self.busy = true;
        self.note = None;
        self.banner = None;
        let (store, switches, range) = (self.store.clone(), self.switches(), self.range);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let result = job(&store, &switches);
                    store.refresh(&switches);
                    store.refresh_cost(range.wire());
                    result
                })
                .await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(Done::Nothing) => view.alert = None,
                    Ok(Done::Alert(alert, pending)) => view.alert = Some((alert, pending)),
                    Ok(Done::Open(url)) if sign_in_page(&url) => {
                        view.alert = None;
                        cx.open_url(&url);
                    }
                    Ok(Done::Open(_)) => {
                        view.alert = None;
                        view.note = Some(NOT_A_SIGN_IN_PAGE.into());
                    }
                    Ok(Done::SignIn(url)) => {
                        view.alert = None;
                        if sign_in_page(&url) {
                            cx.open_url(&url);
                        } else {
                            view.note = Some(NOT_A_SIGN_IN_PAGE.into());
                        }
                        view.poll_add(cx);
                    }
                    Ok(Done::Banner(banner)) => {
                        view.alert = None;
                        view.banner = banner;
                    }
                    Err(e) => {
                        view.alert = None;
                        view.note = Some(e);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn row_event(
        &mut self,
        provider: String,
        id: String,
        event: RowEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            RowEvent::SignIn => self.add_event(provider, AddEvent::Add, cx),
            RowEvent::OpenSession => cx.emit(NewSessionOn { account: id }),
            RowEvent::LogIn => self.run(
                move |s, sw| s.login_claude(sw, &id).map(|_| Done::Nothing),
                cx,
            ),
            RowEvent::CancelLogIn => self.run(
                move |s, sw| s.cancel_login_claude(sw, &id).map(|_| Done::Nothing),
                cx,
            ),
            RowEvent::Remove => {
                let s = self.store.snapshot();
                let (email, in_use) = super::view_tabs::row_identity(&s, &provider, &id);
                let pending = if provider == CLAUDE_CODE {
                    Pending::RemoveClaude(id)
                } else {
                    Pending::RemoveProvider(provider.clone(), id)
                };
                self.alert = Some((remove_alert(&provider, &email, in_use), pending));
                cx.notify();
            }
            RowEvent::Switch => {
                if provider == CLAUDE_CODE {
                    self.run(
                        move |s, sw| s.switch_claude(sw, &id).map(|_| Done::Nothing),
                        cx,
                    );
                } else {
                    self.run(
                        move |s, sw| match s.switch_provider(sw, &provider, &id, false)? {
                            Outcome::NeedsConfirmation {
                                title,
                                message,
                                button,
                            } => Ok(Done::Alert(
                                Alert {
                                    title,
                                    message,
                                    button,
                                    destructive: false,
                                },
                                Pending::SwitchProvider(provider, id),
                            )),
                            Outcome::Done { .. } => Ok(Done::Nothing),
                        },
                        cx,
                    );
                }
            }
        }
    }

    pub(super) fn add_event(&mut self, provider: String, event: AddEvent, cx: &mut Context<Self>) {
        let s = self.store.snapshot();
        match event {
            AddEvent::Add if provider == CLAUDE_CODE => self.run(
                |s, sw| {
                    s.clear_add();
                    s.begin_add_claude(sw).map(Done::SignIn)
                },
                cx,
            ),
            AddEvent::Add => self.run(
                move |s, sw| match s.add_provider(sw, &provider, false)? {
                    Outcome::NeedsConfirmation {
                        title,
                        message,
                        button,
                    } => Ok(Done::Alert(
                        Alert {
                            title,
                            message,
                            button,
                            destructive: false,
                        },
                        Pending::AddProvider(provider),
                    )),
                    Outcome::Done { sign_in_url, .. } => {
                        Ok(sign_in_url.map(Done::Open).unwrap_or(Done::Nothing))
                    }
                },
                cx,
            ),
            AddEvent::Open => {
                if let Some(url) = super::view_tabs::sign_in_url(&s, &provider) {
                    if sign_in_page(&url) {
                        cx.open_url(&url);
                    } else {
                        self.note = Some(NOT_A_SIGN_IN_PAGE.into());
                        cx.notify();
                    }
                }
            }
            AddEvent::CopyLink => {
                if let Some(url) = super::view_tabs::sign_in_url(&s, &provider) {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    self.note = Some("Link copied.".into());
                    cx.notify();
                }
            }
            AddEvent::Cancel if provider == CLAUDE_CODE => self.run(
                |s, sw| s.poll_add_claude(sw, true).map(|_| Done::Nothing),
                cx,
            ),
            AddEvent::Cancel => self.run(
                move |s, sw| s.cancel_add_provider(sw, &provider).map(|_| Done::Nothing),
                cx,
            ),
            AddEvent::Dismiss => {
                self.store.clear_add();
                cx.notify();
            }
        }
    }

    fn alert_answered(&mut self, yes: bool, cx: &mut Context<Self>) {
        let Some((_, pending)) = self.alert.take() else {
            return;
        };
        cx.notify();
        if !yes {
            return;
        }
        match pending {
            Pending::RemoveClaude(id) => self.run(
                move |s, sw| s.remove_claude(sw, &id).map(|_| Done::Nothing),
                cx,
            ),
            Pending::RemoveProvider(p, id) => self.run(
                move |s, sw| s.remove_provider(sw, &p, &id).map(|_| Done::Nothing),
                cx,
            ),
            Pending::SwitchProvider(p, id) => self.run(
                move |s, sw| s.switch_provider(sw, &p, &id, true).map(|_| Done::Nothing),
                cx,
            ),
            Pending::AddProvider(p) => self.run(
                move |s, sw| match s.add_provider(sw, &p, true)? {
                    Outcome::Done { sign_in_url, .. } => {
                        Ok(sign_in_url.map(Done::Open).unwrap_or(Done::Nothing))
                    }
                    Outcome::NeedsConfirmation { .. } => Ok(Done::Nothing),
                },
                cx,
            ),
            Pending::RemoveEndpoint(name) => self.remove_endpoint_now(name, cx),
            Pending::MoveAll(target) => self.run(
                move |s, sw| {
                    s.move_all_now(sw, target.as_deref())
                        .map(|result| Done::Banner(move_all_banner(&result)))
                },
                cx,
            ),
        }
    }

    pub(super) fn ask_remove_endpoint(&mut self, name: String, cx: &mut Context<Self>) {
        let alert = Alert {
            title: t::accounts::agent_remove_title(&name),
            message: t::accounts::agent_remove_message().to_owned(),
            button: t::accounts::agent_remove_confirm().to_owned(),
            destructive: true,
        };
        self.alert = Some((alert, Pending::RemoveEndpoint(name)));
        cx.notify();
    }

    fn move_ended(&mut self, cx: &mut Context<Self>) {
        let Some(end) = self.feed.last_move() else {
            return;
        };
        if let Some(banner) = move_all_banner(&parse_move_result(&end)) {
            self.banner = Some(banner);
            cx.notify();
        }
    }

    pub fn move_all(&mut self, target: Option<String>, email: String, cx: &mut Context<Self>) {
        self.run(
            move |s, sw| {
                let plan = s.move_all_plan(sw, target.as_deref())?;
                Ok(Done::Alert(
                    move_all_alert(&email, &plan),
                    Pending::MoveAll(target),
                ))
            },
            cx,
        );
    }
}

impl Render for AccountsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        self.agent_prepare(window, cx);
        let s = self.store.snapshot();
        let b = self.shown(&s, cx);
        let agent = self.tab == Tab::Accounts && self.filter == Filter::Provider(AGENT.into());
        let listing = self.tab == Tab::Accounts && !agent;
        if listing && !b.entries.is_empty() && self.focus_search.replace(false) {
            self.search.read(cx).focus(window);
        }
        let width = f32::from(window.viewport_size().width);
        let panes = browse::panes(width, listing);
        let main = match self.tab {
            Tab::TokenCost => div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(scrollable(self.cost_tab(&s, a, cx)))
                .children(self.sign_in_footer(&b, a, cx))
                .into_any_element(),
            Tab::GitHub => div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(scrollable(self.github_page(a, cx)))
                .into_any_element(),
            Tab::Accounts if agent => self.agent_page(&s, a, cx),
            Tab::Accounts => self.main_part(&b, panes.inline_details, a, window, cx),
        };
        let main = if panes.strip {
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(self.filter_strip(&b, a, cx))
                .child(main)
                .into_any_element()
        } else {
            main
        };
        let sidebar = panes.sidebar.map(|width| SheetPart {
            width,
            body: self.sidebar_body(&b, a, cx),
        });
        let details = panes.details.map(|width| SheetPart {
            width,
            body: self.details_body(&b, a, cx),
        });
        let body = sheet_columns(sidebar, main, details, a);
        let header = self.header(&b, a, cx);
        let alert = self.alert.as_ref().map(|(alert, _)| {
            let on: super::view_rows::Handler<Self, bool> =
                Rc::new(|this, yes, cx| this.alert_answered(yes, cx));
            alert_overlay(alert, self.busy, a, cx, on)
        });
        let endpoint_form = agent
            .then(|| self.endpoint_overlay(window, a, cx))
            .flatten();
        let edges = (!self.in_sheet).then(|| resize_edges(window, TopBorder::InContent));
        div()
            .id(SharedString::from("accounts-view"))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(header)
            .child(body)
            .children(endpoint_form)
            .children(alert)
            .children(edges)
    }
}
