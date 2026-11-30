use gpui::{div, prelude::*, px, Context, Div, SharedString, Window};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, editor_field, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::items::RowAction;
use super::items_view::{dot, words_box};
use super::room::{can_send, Room, STEER_MAX};
use super::view::BotsView;

pub(super) fn section(title: &str, a: Appearance) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(label(title, TypeRole::Section, Ink::TextFaint, a))
}

impl BotsView {
    fn room_head(&self, room: &Room, a: Appearance) -> Div {
        let now = self.now();
        let mut head = div().flex().flex_col().gap(px(6.0));
        if room.agent_title {
            head = head.child(words_box(
                t::bots::room_title_label(),
                Some(t::bots::room_agent_note()),
                &room.title,
                a,
            ));
        } else {
            head = head.child(label(&room.title, TypeRole::Heading, Ink::Text, a));
        }
        let state = match room.since_ms {
            Some(since) if since > 0 && now >= since => {
                t::bots::room_state(room.shown.word(), &crate::chat::format::age(now, since))
            }
            _ => room.shown.word().to_owned(),
        };
        head = head.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(room.shown.ink(), a))
                .child(label(&state, TypeRole::Body, Ink::Text, a))
                .child(label(
                    &t::bots::room_project(&room.project),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                ))
                .children(
                    room.held
                        .then(|| label(t::bots::work_held(), TypeRole::Meta, Ink::Needs, a)),
                ),
        );
        if let Some(parked) = room.parked_text(now) {
            head = head.child(label(&parked, TypeRole::Meta, Ink::TextMuted, a));
        }
        if let Some(note) = room.wait_note {
            head = head.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        for link in &room.links {
            head = head.child(label(link, TypeRole::Meta, Ink::TextMuted, a));
        }
        head
    }

    fn room_buttons(&self, room: &Room, a: Appearance, cx: &mut Context<Self>) -> Div {
        let live = self.actions.is_some();
        let state = if live {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let mut out = div().flex().flex_wrap().gap(px(6.0));
        for action in room.actions() {
            let id = SharedString::from(format!("bots-room-{}", action.key()));
            let item = room.id.clone();
            out = out.child(
                button(id, action.word(), ButtonKind::Secondary, state, a).when(live, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| match action {
                        RowAction::OpenPlan => {}
                        other => this.work_act(other, &item, cx),
                    }))
                }),
            );
        }
        if let Some(url) = room.pr_url().map(str::to_owned) {
            out = out.child(
                button(
                    SharedString::from("bots-room-open-pr"),
                    t::bots::room_open_pr(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        if let Some(session) = room.session.clone() {
            out = out.child(
                button(
                    SharedString::from("bots-room-open-session"),
                    t::bots::room_open_session(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |_, _, _, cx| open_session(&session, cx))),
            );
        }
        out
    }

    fn timeline(&self, room: &Room, a: Appearance, cx: &mut Context<Self>) -> Div {
        let now = self.now();
        let mut out = section(t::bots::room_timeline(), a);
        if room.timeline.is_empty() {
            return out.child(label(
                t::bots::room_no_events(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for event in &room.timeline {
            out = out.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(div().w(px(56.0)).flex_shrink_0().child(label(
                        &crate::chat::format::age(now, event.at_ms),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    )))
                    .child(div().flex_1().min_w(px(0.0)).child(label(
                        &event.line,
                        TypeRole::Body,
                        Ink::Text,
                        a,
                    ))),
            );
        }
        if room.has_more {
            out = out.child(
                button(
                    SharedString::from("bots-room-more"),
                    t::bots::room_more(),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| this.room_more(cx))),
            );
        }
        out
    }

    fn room_tasks(&self, room: &Room, a: Appearance) -> Div {
        let mut out = section(t::bots::room_tasks(), a);
        if room.tasks.is_empty() {
            return out.child(label(
                t::bots::room_no_tasks(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for task in &room.tasks {
            let ink = match task.status {
                super::room::TaskStatus::Done => Ink::Done,
                super::room::TaskStatus::Doing => Ink::Working,
                super::room::TaskStatus::Open | super::room::TaskStatus::Skipped => Ink::TextFaint,
            };
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(ink, a))
                    .child(label(&task.title, TypeRole::Body, Ink::Text, a))
                    .child(label(task.status.word(), TypeRole::Meta, Ink::TextMuted, a)),
            );
        }
        out
    }

    fn room_notes(&self, room: &Room, a: Appearance) -> Div {
        let mut out = section(t::bots::room_notes(), a);
        if room.notes.is_empty() {
            return out.child(label(
                t::bots::room_no_notes(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for note in &room.notes {
            let meta = [note.for_line.as_str(), note.used_line.as_str()].join(" \u{00B7} ");
            let mut one = div().flex().flex_col().gap(px(2.0));
            match (&note.text, note.by_agent) {
                (Some(body), true) => {
                    one = one.child(words_box(
                        t::bots::room_note_agent(),
                        Some(t::bots::room_agent_note()),
                        body,
                        a,
                    ));
                }
                (Some(body), false) => {
                    one = one.child(label(body, TypeRole::Body, Ink::Text, a));
                }
                (None, _) => {
                    one = one.child(label(
                        t::bots::room_note_hidden(),
                        TypeRole::Body,
                        Ink::TextMuted,
                        a,
                    ));
                }
            }
            out = out.child(one.child(label(&meta, TypeRole::Meta, Ink::TextFaint, a)));
        }
        out
    }

    fn room_outputs(&self, room: &Room, a: Appearance) -> Div {
        let mut out = section(t::bots::room_outputs(), a);
        if room.outputs.is_empty() {
            return out.child(label(
                t::bots::room_no_outputs(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        for output in &room.outputs {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(label(&output.name, TypeRole::Body, Ink::Text, a))
                    .child(label(
                        &output.line,
                        TypeRole::Meta,
                        if output.outside {
                            Ink::Needs
                        } else {
                            Ink::TextMuted
                        },
                        a,
                    )),
            );
        }
        out
    }

    fn room_children(&self, room: &Room, a: Appearance) -> Option<Div> {
        if room.children.is_empty() {
            return None;
        }
        let mut out = section(t::bots::room_children(), a);
        for child in &room.children {
            let mut line = div().flex().items_center().gap(px(8.0));
            if let Some(shown) = child.shown {
                line = line.child(dot(shown.ink(), a));
            }
            line = line.child(label(&child.title, TypeRole::Body, Ink::Text, a));
            if let Some(shown) = child.shown {
                line = line.child(label(shown.word(), TypeRole::Meta, Ink::TextMuted, a));
            }
            out = out.child(line);
        }
        Some(out)
    }

    fn reply_box(
        &self,
        room: &Room,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let editor = self.reply.as_ref()?;
        let focused = editor.read(cx).is_focused(window);
        let text = editor.read(cx).text().to_owned();
        let answer = room.answers_question();
        let ready = self.actions.is_some() && can_send(&text);
        let state = if ready {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        let send_label = if answer {
            t::bots::room_answer_send()
        } else {
            t::bots::room_steer_send()
        };
        let mut out = div().flex().flex_col().gap(px(6.0));
        if answer {
            if let Some(question) = &room.question {
                out = out.child(words_box(
                    t::bots::room_question(),
                    Some(t::bots::room_agent_note()),
                    question,
                    a,
                ));
            }
        }
        out = out.child(editor_field(editor, focused, a).w_full());
        if text.chars().count() > STEER_MAX {
            out = out.child(label(
                &t::bots::room_too_long(&STEER_MAX.to_string()),
                TypeRole::Meta,
                Ink::Expired,
                a,
            ));
        }
        Some(
            out.child(
                button(
                    SharedString::from("bots-room-send"),
                    send_label,
                    ButtonKind::Primary,
                    state,
                    a,
                )
                .when(ready, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.send_steer(cx)))
                }),
            ),
        )
    }

    pub(super) fn room_page(&self, window: &Window, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(px(12.0));
        if let Some(reason) = self.room.as_ref().and_then(|r| r.error.as_ref()) {
            body = body.child(label(
                &t::bots::room_error(reason),
                TypeRole::Body,
                Ink::Expired,
                a,
            ));
        }
        if let Some(note) = &self.note {
            body = body.child(label(note, TypeRole::Body, Ink::Expired, a));
        }
        let Some(room) = self.room.as_ref().and_then(|r| r.model.clone()) else {
            return body.child(label(
                t::bots::room_loading(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        };
        let head = self.room_head(&room, a);
        let buttons = self.room_buttons(&room, a, cx);
        let reply = self.reply_box(&room, window, a, cx);
        body.child(
            card(a)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(head)
                .child(buttons),
        )
        .children(reply)
        .children(self.room_progress(&room, a))
        .children(self.room_proof(&room, a))
        .child(self.timeline(&room, a, cx))
        .child(self.room_tasks(&room, a))
        .children(self.room_children(&room, a))
        .child(self.room_notes(&room, a))
        .child(self.room_outputs(&room, a))
    }
}

fn open_session(key: &str, cx: &mut gpui::App) {
    if let Some(target) = crate::search::wire::SessionRef::parse(key) {
        crate::mac::shell::open_chat_session(cx, target, None);
    }
}
