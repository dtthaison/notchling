use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyView, Context, Div, Render, Window};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label, window_appearance, KitPart, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::model::{rows, stacks, summary, ChecksModel, Dot, LayerRow, Load};
use super::renders::{model as fixture, VIEWS};
use super::wire;
use crate::acting::{Acting, Request};
use crate::actions::{Actions, SendFailure};
use crate::sheets::agents::Page;
use crate::sheets::settings_view::SettingsView;
use crate::sheets::view::Acts;

pub struct ChecksView {
    model: ChecksModel,
    actions: Option<Arc<Actions>>,
}

fn ink(dot: Dot) -> Ink {
    match dot {
        Dot::Good => Ink::Done,
        Dot::Partial => Ink::Working,
        Dot::Missing => Ink::Needs,
        Dot::Muted => Ink::TextFaint,
    }
}

fn dot(d: Dot, a: Appearance) -> Div {
    div()
        .flex_shrink_0()
        .size(px(6.0))
        .rounded_full()
        .fill(ink(d), a)
}

fn layer_card(row: &LayerRow, a: Appearance) -> Div {
    let mut section = card(a)
        .p(px(SPACE[2]))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(row.dot, a))
                .child(label(row.title, TypeRole::Heading, Ink::Text, a))
                .child(label(row.id, TypeRole::Meta, Ink::TextFaint, a)),
        );
    for item in &row.items {
        let mut line = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(dot(item.dot, a))
            .child(label(&item.title, TypeRole::Label, Ink::Text, a));
        if let Some(note) = &item.note {
            line = line.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        let mut block = div().flex().flex_col().gap(px(2.0)).child(line);
        for e in &item.evidence {
            block = block.child(div().pl(px(14.0)).child(label(
                e,
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            )));
        }
        section = section.child(block);
    }
    section
}

impl ChecksView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> ChecksView {
        let mut view = ChecksView {
            model: ChecksModel::default(),
            actions: Some(actions),
        };
        view.refresh(cx);
        view
    }

    pub fn fixed(model: ChecksModel) -> ChecksView {
        ChecksView {
            model,
            actions: None,
        }
    }

    fn ask(
        &self,
        request: Request,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut ChecksView, Result<Value, SendFailure>) + 'static,
    ) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                done(view, reply);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.model.load == Load::Idle {
            self.model.load = Load::Loading;
        }
        self.ask(wire::scorecards(), cx, |view, reply| match reply {
            Ok(reply) => view.model.set_cards(&reply),
            Err(failure) => view.model.failed(&failure.message),
        });
        self.ask(wire::gate_status(), cx, |view, reply| {
            if let Ok(reply) = reply {
                view.model.set_gate(&reply);
            }
        });
        self.ask(wire::mistakes(), cx, |view, reply| {
            if let Ok(reply) = reply {
                view.model.set_mistakes(&reply);
            }
        });
    }

    fn flip_gate(&mut self, cx: &mut Context<Self>) {
        let Some((project, on)) = self.model.begin_gate() else {
            return;
        };
        cx.notify();
        self.ask(wire::gate_set(&project, on), cx, |view, reply| {
            view.model.gated(reply.map_err(|f| f.message));
        });
    }

    fn gate_card(&self, project: &str, a: Appearance, cx: &mut Context<Self>) -> Div {
        let on = self.model.gate_is_on(project);
        let (text, kind) = if on {
            (t::settings::checks_gate_turn_off(), ButtonKind::Secondary)
        } else {
            (t::settings::checks_gate_turn_on(), ButtonKind::Primary)
        };
        let state = if self.model.gate_busy || self.actions.is_none() {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let mut flip = button("checks-gate", text, kind, state, a);
        if state == PartState::Rest {
            flip = flip.on_click(cx.listener(|this, _, _, cx| this.flip_gate(cx)));
        }
        let dot_kind = if on { Dot::Good } else { Dot::Muted };
        let mut words = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(dot_kind, a))
                    .child(label(
                        t::settings::checks_gate_title(),
                        TypeRole::Heading,
                        Ink::Text,
                        a,
                    )),
            )
            .child(label(
                &self.model.gate_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Some(note) = ChecksModel::gate_platform_note(cfg!(unix)) {
            words = words.child(label(note, TypeRole::Meta, Ink::Needs, a));
        }
        if on && self.model.needs_slot() {
            words = words.child(label(
                t::settings::checks_gate_needs_hook(),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        card(a).p(px(SPACE[2])).child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(8.0))
                .child(words)
                .child(flip),
        )
    }

    fn mistakes_card(&self, project: &str, a: Appearance) -> Div {
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(
                t::settings::checks_mistakes_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_mistakes_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        let rows = self.model.mistakes_of(project);
        if rows.is_empty() {
            body = body.child(label(
                t::settings::checks_mistakes_none(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for row in rows {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(row.dot, a))
                    .child(label(&row.fingerprint, TypeRole::Label, Ink::Text, a))
                    .child(label(&row.line, TypeRole::Meta, Ink::TextFaint, a)),
            );
        }
        card(a).p(px(SPACE[2])).child(body)
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.begin_scan() else {
            return;
        };
        cx.notify();
        self.ask(wire::scan(&project), cx, |view, reply| {
            view.model.scanned(reply.map_err(|f| f.message));
        });
    }

    fn detached(&self) -> bool {
        matches!(&self.model.load, Load::Failed(why) if Some(why.as_str()) == Acting::Detached.message())
    }

    fn picker(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        let chosen = self.model.chosen.clone();
        for (i, project) in self.model.projects().into_iter().enumerate() {
            let kind = if chosen.as_deref() == Some(project.as_str()) {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let name = project.rsplit('/').next().unwrap_or(&project).to_owned();
            let target = project.clone();
            row = row.child(
                button(("checks-project", i), &name, kind, PartState::Rest, a).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.model.choose(&target);
                        cx.notify();
                    }),
                ),
            );
        }
        row
    }
}

impl Render for ChecksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(label(
                t::settings::checks_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::checks_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Load::Failed(why) = &self.model.load {
            let text = if self.detached() {
                t::settings::checks_detached().to_owned()
            } else {
                t::settings::checks_read_failed(why)
            };
            page = page.child(label(&text, TypeRole::Label, Ink::Needs, a));
        }
        let Some(card) = self.model.card().cloned() else {
            let text = if self.model.load == Load::Loading {
                t::settings::checks_scanning()
            } else {
                t::settings::checks_none()
            };
            return page
                .child(label(text, TypeRole::Label, Ink::TextMuted, a))
                .part("Checks Page", a, cx);
        };
        page = page.child(self.picker(a, cx));
        let state = if self.model.scanning {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let mut rescan = button(
            "checks-rescan",
            t::settings::checks_rescan(),
            ButtonKind::Secondary,
            state,
            a,
        );
        if !self.model.scanning {
            rescan = rescan.on_click(cx.listener(|this, _, _, cx| this.rescan(cx)));
        }
        let mut head = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(label(&card.project, TypeRole::Heading, Ink::Text, a))
            .child(label(&summary(&card), TypeRole::Label, Ink::TextMuted, a))
            .child(label(&stacks(&card), TypeRole::Meta, Ink::TextFaint, a));
        if let Some(at) = &card.scanned_at {
            head = head.child(label(
                &t::settings::checks_scanned_at(at),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        if card.files_cut {
            head = head.child(label(
                t::settings::checks_cut(),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        page = page.child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(8.0))
                .child(head)
                .child(rescan),
        );
        page = page.child(self.gate_card(&card.project, a, cx));
        page = page.child(self.mistakes_card(&card.project, a));
        if self.model.scanning {
            page = page.child(label(
                t::settings::checks_scanning(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for row in rows(&card) {
            page = page.child(layer_card(&row, a));
        }
        page.part("Checks Page", a, cx)
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<AnyView> {
    if !VIEWS.iter().any(|v| v.name == name) {
        return None;
    }
    let acts = Acts {
        actions: Arc::new(Actions::fixed(Acting::Off)),
        sessions: None,
    };
    let checks = cx.new(|_| ChecksView::fixed(fixture()));
    Some(
        cx.new(|_| {
            SettingsView::new(None, acts)
                .with_page(Page::Delivery)
                .with_checks(checks)
        })
        .into(),
    )
}
