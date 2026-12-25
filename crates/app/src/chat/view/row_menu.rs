use notchling_engine::settings::Settings;

use gpui::{
    div, prelude::*, px, Context, Div, MouseButton, MouseDownEvent, Pixels, Point, Stateful,
};
use notchling_kit::metric::MENU_RADIUS;
use notchling_kit::metric::{MENU_ROW_X, MENU_ROW_Y};
use notchling_kit::ui::{label, menu_note, menu_panel, menu_panel_wide, menu_rule};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::accounts::{check_item, held_item, menu_item};
use super::session_actions::{actions, MenuAction};
use super::ChatView;
use crate::acting::{Control, Request};
use crate::chat::closed;
use crate::chat::data::Session;
use crate::chat::remote::{self, bring_back_job};
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::chat::used;
use crate::phone::bridge::now_ms;

#[derive(Clone, Debug)]
pub struct RowMenu {
    pub row_id: String,
    pub at: Point<Pixels>,
    pub confirm_remove: bool,
}

pub(super) fn on_right_click(
    row: Stateful<Div>,
    row_id: String,
    cx: &mut Context<ChatView>,
) -> Stateful<Div> {
    row.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.row_menu = Some(RowMenu {
                row_id: row_id.clone(),
                at: event.position,
                confirm_remove: false,
            });
            this.chrome_peek(&row_id, cx);
            if crate::chat::notchling_list::is_row(&row_id) {
                this.peek_notchling_row(&row_id, cx);
            }
            cx.stop_propagation();
            cx.notify();
        }),
    )
}

pub(super) fn render(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Option<Div> {
    let menu = view.row_menu.as_ref()?;
    let session = view.sessions.iter().find(|s| s.agent.id == menu.row_id)?;
    let state = view.session_action_state(session);
    if menu.confirm_remove {
        return Some(layer(menu, confirm_card(session, a, cx), cx));
    }
    let keep = view.cluster_snapshot().keep_offer(&menu.row_id);
    let mut items = if keep.is_some() {
        menu_panel_wide(a)
    } else {
        menu_panel(a)
    };
    let acting = view.acting_control(cx);
    for action in actions() {
        let item = MenuAction::new(action, &state);
        let control = view.session_action_control(item, &state, acting);
        let row = menu.row_id.clone();
        items = if !control.enabled {
            items.child(held_item(item.id, item.label, control, a))
        } else {
            let button = match item.checked(view, &row) {
                Some(on) => check_item(item.id, item.label, on, a),
                None => menu_item(item.id, item.label, a),
            };
            items.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.run_session_action(&row, action, cx);
            })))
        };
    }
    if let Some(offer) = keep {
        let row = menu.row_id.clone();
        items = items
            .child(menu_rule(a))
            .child(
                check_item(
                    "row-keep",
                    &t::cluster::keep_on(&offer.machine),
                    offer.kept,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.keep_on_machine(&row, cx))),
            )
            .child(menu_note(t::cluster::keep_note(), a));
    }
    if remote::is_remote(&session.agent) && bring_back_job(&session.agent).is_some() {
        let id = session.agent.id.clone();
        items = items.child(match view.remote_control(&id, Action::BringBack) {
            Some(control) => held_item("row-bring-back", t::cluster::bring_back(), control, a),
            None => menu_item("row-bring-back", t::cluster::bring_back(), a)
                .on_click(cx.listener(move |this, _, _, cx| this.bring_back(id.clone(), cx))),
        });
    }
    Some(layer(menu, items, cx))
}

fn confirm_card(session: &Session, a: Appearance, cx: &mut Context<ChatView>) -> Div {
    let title = &session.agent.name;
    let note = super::tool::adapter(session).remove_note();
    menu_panel_wide(a)
        .child(
            label(&t::chat::remove_title(title), TypeRole::Meta, Ink::Text, a)
                .px(px(MENU_ROW_X))
                .py(px(MENU_ROW_Y)),
        )
        .child(menu_note(note, a))
        .child(menu_rule(a))
        .child(
            menu_item("row-remove-confirm", t::chat::remove(), a).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(menu) = this.row_menu.take() {
                        this.remove_row(menu.row_id, cx);
                    }
                },
            )),
        )
        .child(
            menu_item("row-remove-cancel", t::chat::cancel(), a).on_click(cx.listener(
                |this, _, _, cx| {
                    this.row_menu = None;
                    cx.notify();
                },
            )),
        )
}

fn layer(menu: &RowMenu, items: Div, cx: &mut Context<ChatView>) -> Div {
    popup("row-menu-click-away", menu.at, items, close_row_menu, cx)
}

fn close_row_menu(this: &mut ChatView, cx: &mut Context<ChatView>) {
    this.row_menu = None;
    cx.notify();
}

pub(super) fn popup(
    id: &'static str,
    at: Point<Pixels>,
    items: Div,
    close: fn(&mut ChatView, &mut Context<ChatView>),
    cx: &mut Context<ChatView>,
) -> Div {
    div()
        .absolute()
        .size_full()
        .child(
            div()
                .id(id)
                .absolute()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| close(this, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| close(this, cx)),
                ),
        )
        .child(placed(at, items))
}

pub(super) fn placed(at: Point<Pixels>, items: Div) -> gpui::Anchored {
    gpui::anchored()
        .position(at)
        .child(div().occlude().rounded(px(MENU_RADIUS)).child(items))
}

impl ChatView {
    pub(super) fn open_session_menu(
        &mut self,
        id: &str,
        at: Point<Pixels>,
        cx: &mut Context<ChatView>,
    ) {
        self.row_menu = Some(RowMenu {
            row_id: id.to_owned(),
            at: gpui::point((at.x - px(150.0)).max(px(8.0)), at.y + px(14.0)),
            confirm_remove: false,
        });
        self.chrome_peek(id, cx);
        if crate::chat::notchling_list::is_row(id) {
            self.peek_notchling_row(id, cx);
        }
        cx.notify();
    }

    pub(super) fn load_closed(&mut self) {
        if let Some(store) = self.settings_store() {
            self.closed = closed::from_value(store.get(closed::KEY).as_ref());
            self.used = closed::from_value(store.get(used::KEY).as_ref());
        }
    }

    pub(super) fn mark_used(&mut self, id: &str) {
        let delegated = |id: &str| self.delegated.contains(id) || self.pruned.contains(id);
        if !used::mark(&mut self.used, id, now_ms() as f64 / 1000.0, delegated) {
            return;
        }
        self.save_used();
    }

    fn save_used(&mut self) {
        if let Some(mut store) = self.settings_store() {
            if let Err(e) = store.set(used::KEY, closed::to_value(&self.used)) {
                self.tools.error = Some(t::chat::save_used_failed(&e.to_string()));
            }
        }
    }

    fn settings_store(&self) -> Option<Settings> {
        if self.root.fixture.is_some() {
            return None;
        }
        Settings::open(&self.root.data_dir.join("settings.json")).ok()
    }

    fn save_closed(&mut self) {
        if let Some(mut store) = self.settings_store() {
            if let Err(e) = store.set(closed::KEY, closed::to_value(&self.closed)) {
                self.tools.error = Some(t::chat::save_closed_failed(&e.to_string()));
            }
        }
    }

    pub(super) fn open_rows(&self, all: Vec<Session>) -> Vec<Session> {
        let remembers = self.root.fixture.is_none();
        let now_s = now_ms() as f64 / 1000.0;
        all.into_iter()
            .filter(|s| {
                self.selected.as_deref() == Some(s.agent.id.as_str())
                    || !(used::is_delegated_job(&s.agent.id, &self.delegated, &self.used)
                        || used::is_pruned_leftover(s, &self.pruned, &self.used))
            })
            .filter(|s| {
                !remembers
                    || used::shown(s, &self.used, now_s)
                    || self.selected.as_deref() == Some(s.agent.id.as_str())
            })
            .filter(|s| !closed::is_closed(s, &self.closed))
            .collect()
    }

    pub(super) fn reopen_row(&mut self, id: &str, sessions: &[Session]) {
        let alias = sessions
            .iter()
            .find(|s| s.agent.id == id)
            .and_then(closed::claude_job_key);
        let aliased = alias.is_some_and(|job| self.closed.remove(job).is_some());
        if self.closed.remove(id).is_some() || aliased {
            self.save_closed();
        }
    }

    pub(super) fn acting_control(&self, cx: &mut Context<Self>) -> Control {
        self.acting(cx).control()
    }

    pub(super) fn remove_row(&mut self, id: String, cx: &mut Context<Self>) {
        let pending = used::is_draft(&id) || self.tools.adopted.contains_key(&id);
        let allowed = if pending {
            !self.tools.gate.busy(&id)
                && !self.remote_refused(&id, Action::Remove)
                && self.acting_control(cx).enabled
        } else {
            self.session_action_allowed(&id, notchling_engine::contract::SessionAction::Remove, cx)
        };
        if !allowed {
            cx.notify();
            return;
        }
        let target = self.effective_id(&id);
        self.spawn_send(
            &id.clone(),
            Job::Remove,
            Request::remove(&target),
            move |view, result, cx| match result {
                Ok(reply) if reply["removed"] != false => {
                    let held = view.effective_id(&id);
                    if used::is_draft(&id) {
                        view.forget_draft(&id, cx);
                    }
                    view.pending_agents.retain(|p| p.draft != id);
                    view.new_drafts.retain(|d| d.agent.id != id);
                    let selected = view.selected.as_deref();
                    if selected == Some(id.as_str()) || selected == Some(held.as_str()) {
                        let folder_before = view.selected_folder();
                        view.selected = None;
                        view.branches_switched(folder_before, cx);
                    }
                    view.reload_now(cx);
                }
                Ok(_) => view.tools.error = Some(t::chat::session_remove_running().to_owned()),
                Err(message) => view.tools.error = Some(message),
            },
            cx,
        );
    }

    pub(super) fn close_rows(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.row_menu = None;
        if ids.is_empty() {
            cx.notify();
            return;
        }
        let mut ids = ids;
        let real: Vec<String> = ids
            .iter()
            .map(|id| {
                self.pending_row(id)
                    .unwrap_or_else(|| self.tools.resolved(id))
            })
            .collect();
        self.pending_agents.retain(|p| !ids.contains(&p.draft));
        self.new_drafts.retain(|d| !ids.contains(&d.agent.id));
        let jobs: Vec<String> = self
            .sessions
            .iter()
            .filter(|s| ids.contains(&s.agent.id) || real.contains(&s.agent.id))
            .filter_map(|s| closed::claude_job_key(s).map(str::to_owned))
            .collect();
        ids.extend(real);
        ids.extend(jobs);
        closed::close(&mut self.closed, &ids, now_ms() as f64 / 1000.0);
        self.save_closed();
        if used::forget(&mut self.used, &ids) {
            self.save_used();
        }
        let folder_before = self.selected_folder();
        let all = std::mem::take(&mut self.sessions);
        self.sessions = self.open_rows(all);
        let gone = self.selected.as_ref().is_some_and(|sel| ids.contains(sel));
        if gone {
            let next = crate::chat::sidebar::sections(&self.sessions, self.now_ms)
                .into_iter()
                .flat_map(|s| s.rows)
                .map(|r| r.id)
                .next();
            match next {
                Some(id) => self.select(&id, cx),
                None => {
                    self.selected = None;
                    self.branches_switched(folder_before, cx);
                }
            }
        }
        self.push_past();
        cx.notify();
    }
}

#[cfg(test)]
#[path = "row_menu_place_tests.rs"]
mod place_tests;
