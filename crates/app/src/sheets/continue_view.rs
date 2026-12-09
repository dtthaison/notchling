use gpui::{div, prelude::*, px, Context, Div, EventEmitter, Render, SharedString, Window};
use notchling_engine::sessions::continue_on::Tool;
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{button, hsla, label, window_appearance, KitStyled};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::header::sheet_header;
use super::view::{Acts, Dismiss};
use crate::acting::Control;
use crate::chat::session_continue::{tool_title, Card, TOOLS};
use crate::mac::gate;

pub const WIDTH: f32 = 560.0;

pub struct Continued;

pub struct ContinueView {
    card: Card,
    acts: Acts,
}

impl EventEmitter<Dismiss> for ContinueView {}
impl EventEmitter<Continued> for ContinueView {}

pub fn go_control(card: &Card, gate: Control) -> Control {
    if !gate.enabled {
        return gate;
    }
    Control {
        enabled: card.ready(),
        tooltip: None,
    }
}

impl ContinueView {
    pub fn new(card: Card, acts: Acts) -> ContinueView {
        ContinueView { card, acts }
    }

    pub fn card(&self) -> &Card {
        &self.card
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if !go_control(&self.card, self.acts.acting().control()).enabled || !self.card.begin() {
            return;
        }
        let request = self.card.request();
        let actions = self.acts.actions.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                let done = result.is_ok();
                view.card.finished(result);
                if done {
                    cx.emit(Continued);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choices(
        title: &str,
        prefix: &'static str,
        picked: Option<usize>,
        items: Vec<(String, Option<&'static str>)>,
        a: Appearance,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Card, Option<usize>) + Clone + 'static,
    ) -> Div {
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(label(title, TypeRole::Meta, Ink::TextMuted, a).w(px(64.0)))
            .child(div().flex().flex_wrap().gap(px(4.0)).children(
                items.into_iter().enumerate().map(|(i, (name, held))| {
                    let index = i.checked_sub(1);
                    let selected = picked == index;
                    let kind = if selected {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    };
                    let control = Control {
                        enabled: held.is_none(),
                        tooltip: held,
                    };
                    let item = button(
                        SharedString::from(format!("{prefix}-{i}")),
                        &name,
                        kind,
                        gate::state(control),
                        a,
                    );
                    let pick = pick.clone();
                    gate::tip(item, control, a).when(control.enabled, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            pick(&mut this.card, index);
                            cx.notify();
                        }))
                    })
                }),
            ))
    }

    fn account_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut items = vec![(t::chat::continue_same_account().to_owned(), None)];
        items.extend(self.card.accounts.iter().map(|x| (x.label.clone(), None)));
        Self::choices(
            t::chat::continue_account(),
            "continue-account",
            self.card.account,
            items,
            a,
            cx,
            |card, i| card.pick_account(i),
        )
    }

    fn model_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        if !self.card.models_listed() || self.card.models.is_empty() {
            return div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(
                    label(t::chat::continue_model(), TypeRole::Meta, Ink::TextMuted, a).w(px(64.0)),
                )
                .child(label(
                    t::chat::continue_no_models(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
        }
        let mut items = vec![(t::chat::continue_same_model().to_owned(), None)];
        items.extend(self.card.models.iter().map(|m| (m.name.clone(), None)));
        Self::choices(
            t::chat::continue_model(),
            "continue-model",
            self.card.model,
            items,
            a,
            cx,
            |card, i| card.pick_model(i),
        )
    }

    fn tool_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut items = vec![(t::chat::continue_same_tool().to_owned(), None)];
        items.extend(TOOLS.iter().map(|tool| {
            let held = self.card.tool_refusal(*tool);
            let name = match held {
                Some(_) => t::chat::continue_tool_not_yet(tool_title(*tool)),
                None => tool_title(*tool).to_owned(),
            };
            (name, held)
        }));
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(label(t::chat::continue_tool(), TypeRole::Meta, Ink::TextMuted, a).w(px(64.0)))
            .child(div().flex().flex_wrap().gap(px(4.0)).children(
                items.into_iter().enumerate().map(|(i, (name, held))| {
                    let tool: Option<Tool> = i.checked_sub(1).map(|n| TOOLS[n]);
                    let selected = match tool {
                        None => self.card.tool.is_none(),
                        Some(tool) => self.card.tool == Some(tool),
                    };
                    let kind = if selected {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    };
                    let control = Control {
                        enabled: held.is_none(),
                        tooltip: held,
                    };
                    let item = button(
                        SharedString::from(format!("continue-tool-{i}")),
                        &name,
                        kind,
                        gate::state(control),
                        a,
                    );
                    gate::tip(item, control, a).when(control.enabled, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.card.pick_tool(tool);
                            cx.notify();
                        }))
                    })
                }),
            ))
    }

    fn notes(&self, a: Appearance) -> Div {
        let status = self.card.status();
        let ink = if self.card.problem() {
            Ink::Needs
        } else {
            Ink::Text
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(
                self.card
                    .refusal()
                    .map(|text| label(text, TypeRole::Meta, Ink::Needs, a)),
            )
            .children(
                self.card
                    .hint()
                    .map(|text| label(text, TypeRole::Meta, Ink::TextMuted, a)),
            )
            .children(status.map(|text| label(&text, TypeRole::Body, ink, a)))
    }

    fn footer(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let control = go_control(&self.card, self.acts.acting().control());
        let go = button(
            "continue-go",
            t::chat::continue_go(),
            ButtonKind::Primary,
            gate::state(control),
            a,
        );
        let go = gate::tip(go, control, a).when(control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.go(cx)))
        });
        div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(12.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .border_t(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(go)
    }
}

impl Render for ContinueView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.account_row(a, cx))
            .child(self.model_row(a, cx))
            .child(self.tool_row(a, cx))
            .child(self.notes(a));
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Resume,
                t::chat::continue_title(),
                Vec::new(),
                a,
                cx,
            ))
            .child(div().p(px(SIDE_PADDING)).child(body))
            .child(self.footer(a, cx))
    }
}
