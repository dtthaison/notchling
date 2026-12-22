use gpui::{div, prelude::*, px, Context, Div, SharedString, WeakEntity};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::{now_ms, ChatView};
use crate::chat::say_grants::{self, Row};

pub const ACCESS_ENV: &str = "NOTCHLING_RENDER_MESSAGE_ACCESS";

fn line(row: &Row, chat: &WeakEntity<ChatView>, a: Appearance) -> Div {
    let end = {
        let id = row.id.clone();
        let chat = chat.clone();
        button(
            SharedString::from(format!("access-end-{}", row.id)),
            t::chat::access_end(),
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .on_click(move |_, _, cx| {
            chat.update(cx, |this, cx| this.access_end(id.clone(), cx))
                .ok();
        })
    };
    let mut words = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .child(label(&row.name, TypeRole::Body, Ink::Text, a))
        .child(label(
            row.direction.words(),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ))
        .child(label(&row.ends, TypeRole::Meta, Ink::TextMuted, a));
    if let Some(why) = &row.refused {
        words = words.child(label(why, TypeRole::Meta, Ink::Needs, a));
    }
    div()
        .flex()
        .items_start()
        .gap(px(8.0))
        .child(words)
        .child(div().flex_shrink_0().child(end))
}

pub fn content(rows: &[Row], chat: &WeakEntity<ChatView>, a: Appearance) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(rows.iter().map(|row| line(row, chat, a)))
}

impl ChatView {
    pub(super) fn access_rows(&self) -> Vec<Row> {
        self.access
            .rows(self.selected_session(), &self.sessions, now_ms())
    }

    pub(super) fn access_ask(&mut self, cx: &mut Context<Self>) {
        if self.root.fixture.is_some() {
            return;
        }
        let selected = self.selected.clone();
        let visible = self.details_visible();
        if !self.access.due(selected.as_deref(), visible, now_ms()) {
            return;
        }
        let Some(asked_for) = selected else {
            return;
        };
        let acts = self.acts(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { acts.actions.read(&say_grants::list_request()) })
                .await;
            this.update(cx, |view, cx| view.access_in(asked_for, result, cx))
                .ok();
        })
        .detach();
    }

    fn access_in(
        &mut self,
        asked_for: String,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let listed = self
            .access
            .loaded(&asked_for, self.selected.as_deref(), result);
        if self.access.relabelled(now_ms()) || listed {
            self.redraw_details(cx);
        }
        self.access_ask(cx);
    }

    fn access_end(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.access.end(&id) {
            return;
        }
        self.redraw_details(cx);
        let acts = self.acts(cx);
        cx.spawn(async move |this, cx| {
            let request = say_grants::end_request(&id);
            let result = cx
                .background_executor()
                .spawn(async move { acts.actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.access.ended(&id, result);
                view.redraw_details(cx);
                view.access_ask(cx);
            })
            .ok();
        })
        .detach();
    }
}
