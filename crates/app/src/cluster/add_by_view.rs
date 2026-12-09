use gpui::{div, prelude::*, px, Context, Div, Entity, Stateful, Subscription, Window};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, hsla, icon_button, label, KitStyled, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_local_api::ops;
use notchling_locale as t;
use std::sync::Arc;

use super::add_by::{Card, Dot, Sender, Slot, Target, POLL};
use super::view::{field_box, ClusterSheetView};
use crate::mac::gate;
use crate::sheets::header::{card_title, close_button};

const SHEET_WIDTH: f32 = 560.0;
const SHEET_MARGIN: f32 = 60.0;

pub(crate) fn frame(
    title: &str,
    close: Stateful<Div>,
    body: Div,
    max_height: f32,
    a: Appearance,
) -> Div {
    div()
        .absolute()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(hsla(Ink::Shadow.color(a)))
        .child(
            card(a)
                .w(px(SHEET_WIDTH))
                .max_h(px(max_height - SHEET_MARGIN))
                .p(px(SPACE[3]))
                .flex()
                .flex_col()
                .gap(px(SPACE[1]))
                .child(card_title(
                    label(title, TypeRole::Heading, Ink::Text, a),
                    close,
                ))
                .child(body),
        )
}

fn dot(state: Dot, a: Appearance) -> Div {
    let ink = match state {
        Dot::Done => Ink::Done,
        Dot::Waiting => Ink::Working,
        Dot::Failed => Ink::Needs,
    };
    div()
        .flex_shrink_0()
        .mt(px(4.0))
        .size(px(SPACE[1]))
        .rounded_full()
        .fill(ink, a)
}

pub(crate) fn status_body(card: &Card, a: Appearance) -> Div {
    let mut body = div().flex().flex_col().gap(px(SPACE[1]));
    if let Some(line) = &card.line {
        let ink = if card.problem {
            Ink::Needs
        } else {
            Ink::TextMuted
        };
        body = body.child(label(line, TypeRole::Body, ink, a));
    }
    if !card.steps.is_empty() {
        body = body.child(label(
            t::cluster::add_by_steps(),
            TypeRole::Label,
            Ink::TextFaint,
            a,
        ));
        for step in &card.steps {
            let mut text = div().flex_1().min_w(px(0.0)).flex().flex_col().child(label(
                &step.title,
                TypeRole::Body,
                Ink::Text,
                a,
            ));
            if let Some(reason) = &step.reason {
                text = text.child(label(reason, TypeRole::Meta, Ink::Needs, a));
            }
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(SPACE[1]))
                    .child(dot(step.dot, a))
                    .child(text),
            );
        }
    }
    if let Some(health) = &card.health {
        body = body.child(label(health, TypeRole::Meta, Ink::TextMuted, a));
    }
    body
}

pub(crate) fn drive<V: 'static>(
    cx: &mut Context<V>,
    send: Sender,
    request: super::wire::Request,
    epoch: u64,
    slot: fn(&mut V) -> &mut Slot,
) {
    cx.spawn(async move |this, cx| {
        let first = {
            let send = send.clone();
            cx.background_executor()
                .spawn(async move { send(&request) })
                .await
        };
        let more = this
            .update(cx, |view, cx| {
                let slot = slot(view);
                if slot.epoch != epoch {
                    return false;
                }
                if let Some(run) = slot.run.as_mut() {
                    run.answered(first);
                }
                cx.notify();
                slot.run.as_ref().is_some_and(|run| run.polling())
            })
            .unwrap_or(false);
        if !more {
            return;
        }
        loop {
            cx.background_executor().timer(POLL).await;
            let next = this.update(cx, |view, _| {
                let slot = slot(view);
                if slot.epoch != epoch {
                    return None;
                }
                slot.run.as_ref().and_then(|run| run.poll_request())
            });
            let Ok(Some(request)) = next else {
                break;
            };
            let reply = {
                let send = send.clone();
                cx.background_executor()
                    .spawn(async move { send(&request) })
                    .await
            };
            let keep = this.update(cx, |view, cx| {
                let slot = slot(view);
                if slot.epoch != epoch {
                    return false;
                }
                if let Some(run) = slot.run.as_mut() {
                    run.polled(reply);
                }
                cx.notify();
                slot.run.as_ref().is_some_and(|run| run.polling())
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }
    })
    .detach();
}

pub(super) struct AddByForm {
    address: Entity<TextEditor>,
    name: Entity<TextEditor>,
    error: Option<String>,
    _events: Vec<Subscription>,
}

#[derive(Default)]
pub(super) struct AddByUi {
    form: Option<AddByForm>,
    pub(super) slot: Slot,
}

impl AddByUi {
    pub(super) fn open(&self) -> bool {
        self.form.is_some() || self.slot.run.is_some()
    }
}

impl AddByForm {
    fn new(cx: &mut Context<ClusterSheetView>) -> AddByForm {
        let address = cx.new(|cx| {
            TextEditor::new(t::cluster::add_by_address_placeholder(), 1, cx).single_line()
        });
        let name = cx.new(|cx| TextEditor::new("", 1, cx).single_line());
        let events = vec![
            cx.subscribe(&address, |this, _, event: &TextEditorEvent, cx| {
                this.add_by_event(event, cx)
            }),
            cx.subscribe(&name, |this, _, event: &TextEditorEvent, cx| {
                this.add_by_event(event, cx)
            }),
        ];
        AddByForm {
            address,
            name,
            error: None,
            _events: events,
        }
    }
}

impl ClusterSheetView {
    pub(super) fn add_by_button(&self, a: Appearance, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy || self.add_by.open();
        let state = if busy {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let element = gate::tip_text(
            icon_button("cluster-add-by", Icon::Web, ButtonKind::Ghost, state, a),
            t::cluster::add_by_tip().into(),
            a,
        );
        element.when(!busy, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.open_add_by(cx)))
        })
    }

    pub(super) fn preview_add_by_form(&mut self, cx: &mut Context<Self>) {
        self.open_add_by(cx);
        if let Some(form) = self.add_by.form.as_ref() {
            form.address.update(cx, |editor, cx| {
                editor.set_text("deploy@app-3.example.org", cx)
            });
        }
    }

    fn open_add_by(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.add_by.open() {
            return;
        }
        self.add_by.form = Some(AddByForm::new(cx));
        cx.notify();
    }

    fn add_by_event(&mut self, event: &TextEditorEvent, cx: &mut Context<Self>) {
        match event {
            TextEditorEvent::Changed => {
                if let Some(form) = self.add_by.form.as_mut() {
                    form.error = None;
                }
                cx.notify();
            }
            TextEditorEvent::Submit => self.add_by_send(cx),
        }
    }

    fn add_by_send(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.add_by.form.as_mut() else {
            return;
        };
        let target = Target::address(form.address.read(cx).text(), form.name.read(cx).text());
        let Some(target) = target else {
            form.error = Some(t::cluster::add_by_address_bad().to_owned());
            cx.notify();
            return;
        };
        self.add_by.form = None;
        let request = self.add_by.slot.begin(target);
        self.add_by_drive(request, cx);
    }

    fn add_by_again(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.add_by.slot.again() {
            self.add_by_drive(request, cx);
        }
    }

    fn add_by_drive(&mut self, request: super::wire::Request, cx: &mut Context<Self>) {
        let feed = self.feed.clone();
        let send: Sender = Arc::new(move |request| {
            let reply = feed.send(request);
            if request.op == ops::CLUSTER_ADD_STATUS {
                feed.refresh();
            }
            reply
        });
        let epoch = self.add_by.slot.epoch;
        drive(cx, send, request, epoch, |view: &mut Self| {
            &mut view.add_by.slot
        });
        cx.notify();
    }

    fn add_by_close(&mut self, cx: &mut Context<Self>) {
        self.add_by.form = None;
        self.add_by.slot.close();
        let feed = self.feed.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { feed.refresh() })
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn add_by_overlay(
        &self,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let close = close_button("add-by-close", a, cx, |this: &mut Self, _, cx| {
            this.add_by_close(cx)
        });
        if let Some(form) = &self.add_by.form {
            let address_focused = form.address.read(cx).is_focused(window);
            let name_focused = form.name.read(cx).is_focused(window);
            let ready = Target::address(form.address.read(cx).text(), "").is_some();
            let send = button(
                "add-by-send",
                t::cluster::add_by_send(),
                ButtonKind::Primary,
                if ready {
                    PartState::Rest
                } else {
                    PartState::Disabled
                },
                a,
            )
            .when(ready, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.add_by_send(cx)))
            });
            let mut body = div()
                .flex()
                .flex_col()
                .gap(px(SPACE[1]))
                .child(label(
                    t::cluster::add_by_intro(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ))
                .child(label(
                    t::cluster::add_by_address_label(),
                    TypeRole::Label,
                    Ink::TextFaint,
                    a,
                ))
                .child(field_box(&form.address, address_focused, a))
                .child(label(
                    t::cluster::add_by_name_label(),
                    TypeRole::Label,
                    Ink::TextFaint,
                    a,
                ))
                .child(field_box(&form.name, name_focused, a));
            if let Some(error) = &form.error {
                body = body.child(label(error, TypeRole::Meta, Ink::Needs, a));
            }
            body = body.child(div().pt(px(SPACE[1])).flex().justify_end().child(send));
            return Some(frame(
                t::cluster::add_by_title(),
                close,
                body,
                super::HEIGHT,
                a,
            ));
        }
        let run = self.add_by.slot.run.as_ref()?;
        let card = run.card();
        let mut body = status_body(&card, a);
        if card.retry {
            body = body.child(
                div().pt(px(SPACE[1])).flex().justify_end().child(
                    button(
                        "add-by-again",
                        t::cluster::add_by_again(),
                        ButtonKind::Secondary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.add_by_again(cx))),
                ),
            );
        }
        Some(frame(&card.title, close, body, super::HEIGHT, a))
    }
}
