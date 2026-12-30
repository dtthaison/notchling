use std::time::Duration;

use gpui::{div, prelude::*, px, Context, Div, SharedString, Stateful};
use notchling_kit::metric::{MENU_RADIUS, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button_with, icon, menu_note, menu_panel_wide, menu_rule, menu_section, KitStyled, MenuItem,
};
use notchling_kit::{Appearance, Icon, Ink};
use notchling_locale as t;

use super::ChatView;
use crate::accounts::menu::{
    move_all_account, move_needs_accounts, AccountMenu, Entry, Place, Target, LANE_ACCOUNT_UNKNOWN,
};
use crate::accounts::model::CLAUDE_CODE;
use crate::accounts::store::Snapshot;
use crate::acting::{Control, Request};
use crate::chat::remote_control::Action;
use crate::mac::gate;
use crate::switches::Switch;
use crate::tools::live::SessionAccount;

pub(super) const POLL: Duration = Duration::from_secs(10);

impl ChatView {
    pub(super) fn poll_accounts(&self, cx: &mut Context<Self>) {
        if !self.accounts.is_live() {
            return;
        }
        let (store, switches) = (self.accounts.clone(), self.switches.switches());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { store.refresh(&switches) })
                .await;
            this.update(cx, |view, cx| {
                view.redraw_chrome(cx);
                let rows = view.row_accounts();
                if rows != view.row_accounts {
                    view.row_accounts = rows;
                    view.redraw_sidebar(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn row_accounts(&self) -> Vec<Option<(String, bool)>> {
        let snapshot = self.accounts.snapshot();
        self.sessions
            .iter()
            .map(|s| {
                crate::chat::sidebar::shows_account(&s.agent.id, s.tool)
                    .then(|| {
                        crate::chat::sidebar_accounts::session_row_account(
                            s.tool,
                            s.agent.config_dir.as_deref(),
                            self.pinned_account(&s.agent.id, &snapshot),
                            &snapshot,
                        )
                    })
                    .flatten()
                    .map(|a| (a.text, a.lane))
            })
            .collect()
    }

    pub(super) fn pinned_account<'a>(
        &'a self,
        id: &str,
        accounts: &'a Snapshot,
    ) -> Option<&'a SessionAccount> {
        match self.tools.live.accounts.get(id) {
            Some(told) => told.as_ref(),
            None if self.tools.listed.contains(id) => self.tools.others_accounts.get(id),
            None => accounts.codex_sessions.get(id).map(|held| &held.account),
        }
    }

    pub(super) fn menu(&self) -> Option<AccountMenu> {
        let session = self.selected_session()?;
        if self.remote_refused(&session.agent.id, Action::Move) {
            return None;
        }
        super::tool::adapter(session).account_menu(self, session)
    }

    pub(super) fn toggle_account_menu(&mut self, cx: &mut Context<Self>) {
        self.account_menu = !self.account_menu;
        let tool = self.selected_session().map(super::tool::adapter);
        if let Some(tool) = tool.filter(|_| self.account_menu) {
            tool.account_menu_opening(self);
        }
        cx.notify();
    }

    fn close_account_menu(&mut self, cx: &mut Context<Self>) {
        self.account_menu = false;
        cx.notify();
    }

    pub(super) fn move_to(&mut self, target: Target, cx: &mut Context<Self>) {
        self.account_menu = false;
        if self.refuse_selected(Action::Move, cx) {
            return;
        }
        let Some(session) = self.selected_session() else {
            return;
        };
        let (tool, id) = (super::tool::adapter(session), session.agent.id.clone());
        tool.account_move(self, id, target, cx);
        cx.notify();
    }

    pub(super) fn move_claude_session(
        &mut self,
        id: String,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        let acts = self.acts(cx);
        let (store, switches) = (self.accounts.clone(), self.switches.switches());
        let main_dir = self
            .root
            .home
            .join(".claude")
            .to_string_lossy()
            .into_owned();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let dir = match target.place {
                        Place::Main => main_dir,
                        Place::Lane(path) => path,
                        Place::Saved(account) => store.create_lane(&switches, &account)?.path,
                        Place::Active | Place::Account(_) => {
                            return Err(LANE_ACCOUNT_UNKNOWN.to_owned())
                        }
                    };
                    acts.actions
                        .send(&Request::move_session(&id, &dir))
                        .map(|_| ())
                })
                .await;
            this.update(cx, |view, cx| {
                if let Err(e) = result {
                    view.tools.error = Some(t::chat::move_failed(&e.to_string()));
                }
                view.reload_now(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn finish_account_move(
        &mut self,
        id: &str,
        result: Result<(Option<SessionAccount>, u64), String>,
        cx: &mut Context<Self>,
    ) {
        self.tools.moving_account.remove(id);
        match result {
            Ok((account, revision)) => {
                if self
                    .source
                    .set_session_account(id, account.clone(), revision)
                {
                    self.accounts.note_codex_move(id, account.as_ref());
                }
                self.take_live();
                self.row_accounts = self.row_accounts();
            }
            Err(why) => self.tools.error = Some(why),
        }
        self.redraw_all_but_conversation(cx);
        cx.notify();
    }

    fn move_all_to(&mut self, target: Target, cx: &mut Context<Self>) {
        self.account_menu = false;
        if self.refuse_selected(Action::Move, cx) {
            return;
        }
        let account = match move_all_account(&target) {
            Ok(account) => account,
            Err(why) => {
                self.tools.error = Some(why.to_owned());
                return cx.notify();
            }
        };
        let entity = self.accounts_sheet_entity(Some(CLAUDE_CODE), cx);
        entity.update(cx, |view, cx| {
            view.move_all(account, target.title.clone(), cx)
        });
        self.show_sized(entity, crate::sheets::layout::THREE_PART, cx);
    }

    fn menu_entry(&mut self, entry: Entry, menu: &AccountMenu, cx: &mut Context<Self>) {
        match entry {
            Entry::Target { index, current } => {
                if current {
                    return self.close_account_menu(cx);
                }
                if let Some(target) = menu.targets.get(index).cloned() {
                    self.move_to(target, cx);
                }
            }
            Entry::AddAccount => {
                self.account_menu = false;
                let provider = self
                    .selected_session()
                    .and_then(|s| super::tool::adapter(s).account_provider());
                self.open_accounts_sheet(provider, cx);
            }
            Entry::MoveAll | Entry::Header(_) | Entry::Note(_) | Entry::Separator => {}
        }
    }
}

pub(super) fn account_control(
    view: &ChatView,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> Option<Stateful<Div>> {
    let session = view.selected_session()?;
    if view.remote_refused(&session.agent.id, Action::Move) {
        return None;
    }
    let tool = super::tool::adapter(session);
    let super::tool::AccountButton { text, tip } = tool.account(view, session)?;
    let kind = if view.account_menu {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let b = button_with(
        "account-button",
        div()
            .min_w(px(0.0))
            .relative()
            .pr(px(12.0))
            .child(text)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(icon(Icon::ChevronDown, 7.0, Ink::Text, a)),
            )
            .elide(),
        kind,
        PartState::Rest,
        a,
    )
    .h(px(20.0))
    .px(px(6.0))
    .min_w(px(0.0))
    .flex_shrink();
    let b = gate::tip_text(b, tip.into(), a);
    Some(b.on_click(cx.listener(move |this, _, _, cx| tool.account_click(this, cx))))
}

pub(super) fn menu_item(id: impl Into<SharedString>, title: &str, a: Appearance) -> Stateful<Div> {
    MenuItem::new(id, title.to_owned()).build(a)
}

pub(super) fn check_item(
    id: impl Into<SharedString>,
    title: &str,
    checked: bool,
    a: Appearance,
) -> Stateful<Div> {
    MenuItem::new(id, title.to_owned())
        .checked(checked)
        .build(a)
}

pub(super) fn held_item(
    id: impl Into<SharedString>,
    title: &str,
    control: Control,
    a: Appearance,
) -> Stateful<Div> {
    gate::tip(
        MenuItem::new(id, title.to_owned()).held(true).build(a),
        control,
        a,
    )
}

pub(super) fn render_menu(
    view: &ChatView,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> Option<Div> {
    if !view.account_menu {
        return None;
    }
    let menu = view.menu()?;
    let tool = super::tool::adapter(view.selected_session()?);
    let mut items = menu_panel_wide(a);
    let mut move_all = Vec::new();
    let accounts = view.switches.switches().control(Switch::Accounts);
    for (i, entry) in menu.entries.iter().enumerate() {
        match entry {
            Entry::Header(text) => {
                items = items.child(menu_section(text, a));
            }
            Entry::Target { index, current } => {
                let target = &menu.targets[*index];
                let id = SharedString::from(format!("account-target-{i}"));
                let item = MenuItem::new(id.clone(), target.title.clone())
                    .detail(menu.target_detail(*index).unwrap_or_default())
                    .checked(*current);
                if let Some(why) = menu.target_disabled(*index) {
                    let control = Control {
                        enabled: false,
                        tooltip: Some(why),
                    };
                    items = items.child(gate::tip(item.held(true).build(a), control, a));
                    continue;
                }
                if !*current && move_needs_accounts(target) && !accounts.enabled {
                    items = items.child(held_item(id, &target.title, accounts, a));
                    continue;
                }
                let (entry, menu_clone) = (entry.clone(), menu.clone());
                let pick = cx.listener(move |this, _, _, cx| {
                    this.menu_entry(entry.clone(), &menu_clone, cx)
                });
                items = items.child(item.build(a).on_click(pick));
            }
            Entry::Note(text) => {
                items = items.child(menu_note(text, a));
            }
            Entry::Separator => {
                items = items.child(menu_rule(a));
            }
            Entry::MoveAll => {
                items = items.child(menu_section(t::chat::move_all_to(), a));
                for (t, target) in menu.targets.iter().enumerate() {
                    let target = target.clone();
                    if !accounts.enabled {
                        let id = SharedString::from(format!("move-all-{t}"));
                        move_all.push(held_item(id, &target.title, accounts, a));
                        continue;
                    }
                    move_all.push(
                        menu_item(format!("move-all-{t}"), &target.title, a).on_click(
                            cx.listener(move |this, _, _, cx| this.move_all_to(target.clone(), cx)),
                        ),
                    );
                }
                items = items.children(std::mem::take(&mut move_all));
            }
            Entry::AddAccount => {
                let title = t::chat::add_account();
                let (entry, menu_clone) = (entry.clone(), menu.clone());
                items = items.child(menu_item(format!("account-entry-{i}"), title, a).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.menu_entry(entry.clone(), &menu_clone, cx)
                    }),
                ));
            }
        }
    }
    if let Some(off) = tool.account_menu_note(view) {
        items = items.child(menu_note(off, a));
    }
    Some(
        div()
            .absolute()
            .size_full()
            .child(
                div()
                    .id("account-menu-click-away")
                    .absolute()
                    .size_full()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| this.close_account_menu(cx))),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(MENU_BOTTOM))
                    .right(px(menu_right(view)))
                    .occlude()
                    .rounded(px(MENU_RADIUS))
                    .child(items),
            ),
    )
}

const MENU_BOTTOM: f32 = 48.0;

fn menu_right(view: &ChatView) -> f32 {
    let details = if view.page.is_open() || view.changes_visible() || view.branches_visible() {
        view.page.shown_width()
    } else if view.details_hidden {
        0.0
    } else {
        view.details_width()
    };
    details + SIDE_PADDING + 28.0
}
