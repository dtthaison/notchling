use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Stateful};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::ChecksView;
use crate::checks::{renders, wire};

#[cfg(test)]
#[path = "undo_live_tests.rs"]
mod live_tests;

type Act = fn(&mut ChecksView, &mut Context<ChecksView>);

const CONFIRM: &str = "checks-undo-yes";

impl ChecksView {
    pub(super) fn load_undo(&mut self, project: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if !self.undo.wants(&project) {
            return;
        }
        let round = self.undo.begin(&project);
        cx.spawn(async move |this, cx| {
            let request = wire::undo_plan(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.undo.loaded(round, reply);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn read_undo(&mut self, cx: &mut Context<Self>) {
        self.undo.age();
        if let Some(project) = self.project() {
            self.load_undo(project, cx);
        }
    }

    fn open_undo(&mut self, _: &mut Context<Self>) {
        self.undo.open();
    }

    fn cancel_undo(&mut self, cx: &mut Context<Self>) {
        self.undo.cancel();
        if let Some(project) = self.project() {
            self.load_undo(project, cx);
        }
    }

    fn run_undo(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let Some((project, plan)) = self.undo.begin_undo() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let request = wire::undo_apply(&project, &plan.setup, &plan.hash);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.undo.finished(&project, reply);
                view.refresh(cx);
                if view.project().as_deref() == Some(&project) {
                    view.load_undo(project.clone(), cx);
                    view.load_upgrades(project, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn undo_button(
        &self,
        id: &'static str,
        text: &str,
        kind: ButtonKind,
        act: Act,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let state = match self.undo.is_running() || self.actions.is_none() {
            true => PartState::Disabled,
            false => PartState::Rest,
        };
        let mut it = button(id, text, kind, state, a)
            .debug_selector(move || id.into())
            .flex_shrink_0();
        if state == PartState::Rest {
            it = it.on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if id == CONFIRM && event.click_count() > 1 {
                    return;
                }
                act(this, cx);
                cx.notify();
            }));
        }
        it
    }

    pub(super) fn undo_card(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let model = &self.undo;
        if !model.shown() {
            return None;
        }
        let line = |text: &str, ink: Ink| label(text, TypeRole::Meta, ink, a);
        let quiet = |text: &String| line(text, Ink::TextMuted);
        let said = model.said();
        let failed = |what: &String| line(&t::settings::checks_undo_couldnt(what), Ink::Needs);
        let note = said.note.iter().map(|note| line(note, Ink::Needs));
        let plan = model.lines().into_iter();
        let running = model.is_running();
        let words = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(label(
                t::settings::checks_undo_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(line(t::settings::checks_undo_intro(), Ink::TextFaint))
            .children(note)
            .children(model.unread().map(|why| line(why, Ink::Needs)))
            .children(said.failed.iter().map(failed))
            .children(said.back.iter().chain(&said.stays).map(quiet))
            .children(plan.map(|text| line(text, Ink::TextMuted)))
            .children(running.then(|| line(t::settings::checks_undo_running(), Ink::TextMuted)));
        let undo = t::settings::checks_undo_button();
        let text = match model.tries_again() {
            true => t::settings::checks_undo_again(),
            false => undo,
        };
        let first = (model.can_open() || (running && !model.shows_plan())).then(|| {
            let (kind, act): (_, Act) = (ButtonKind::Secondary, Self::open_undo);
            self.undo_button("checks-undo", text, kind, act, a, cx)
        });
        let again = model.can_read_again().then(|| {
            let text = t::settings::checks_undo_again();
            let (kind, act): (_, Act) = (ButtonKind::Secondary, Self::read_undo);
            self.undo_button("checks-undo-read", text, kind, act, a, cx)
        });
        let row = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .child(words)
            .children(first)
            .children(again);
        let mut shown = card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(row);
        if model.shows_plan() {
            let (yes, no) = (ButtonKind::Primary, ButtonKind::Secondary);
            let cancel = t::settings::checks_undo_cancel();
            let yes = self.undo_button(CONFIRM, undo, yes, Self::run_undo, a, cx);
            let no = self.undo_button("checks-undo-cancel", cancel, no, Self::cancel_undo, a, cx);
            shown = shown.child(div().flex().gap(px(8.0)).child(yes).child(no));
        }
        Some(shown)
    }

    pub(super) fn with_undo(mut self, name: &str) -> ChecksView {
        let Some((plan, failed)) = renders::undo_of(name) else {
            return self;
        };
        let project = self.model.chosen.clone().unwrap_or_default();
        let round = self.undo.begin(&project);
        self.undo.loaded(round, Ok(plan.clone()));
        self.undo.open();
        if let Some(failure) = failed {
            self.undo.begin_undo();
            self.undo.finished(&project, Err(failure));
            let round = self.undo.begin(&project);
            self.undo.loaded(round, Ok(plan));
        }
        self
    }
}
