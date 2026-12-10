use gpui::{div, prelude::*, px, Div, SharedString, WeakEntity};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::inspector::empty;
use super::ChatView;
use crate::chat::mcp_servers::{Dot, Line, Section};

const DOT: f32 = 7.0;

fn ink_of(dot: Dot) -> Ink {
    match dot {
        Dot::Connected => Ink::Done,
        Dot::NeedsSignIn | Dot::Failed => Ink::Needs,
        Dot::Pending => Ink::Working,
        Dot::Unknown => Ink::TextFaint,
    }
}

fn line_row(index: usize, line: &Line, chat: &WeakEntity<ChatView>, a: Appearance) -> Div {
    let dot = div()
        .mt(px(5.0))
        .size(px(DOT))
        .flex_shrink_0()
        .rounded_full()
        .bg(notchling_kit::ui::hsla(ink_of(line.dot).color(a)));
    let detail = if line.reason.is_empty() {
        line.summary.clone()
    } else {
        format!("{} ({})", line.summary, line.reason)
    };
    let mut actions = div().flex().items_center().gap(px(4.0));
    if line.can_sign_in() {
        let line = line.clone();
        let chat = chat.clone();
        actions = actions.child(
            button(
                SharedString::from(format!("mcp-line-sign-in-{index}")),
                t::chat::mcp_sign_in(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(move |_, _, cx| {
                chat.update(cx, |this, cx| this.mcp_sign_in_open(&line, cx))
                    .ok();
            }),
        );
    }
    let remove = {
        let line = line.clone();
        let chat = chat.clone();
        button(
            SharedString::from(format!("mcp-line-remove-{index}")),
            t::chat::mcp_remove(),
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .on_click(move |_, _, cx| {
            chat.update(cx, |this, cx| this.mcp_remove(&line, cx)).ok();
        })
    };
    div()
        .flex()
        .items_start()
        .gap(px(8.0))
        .child(dot)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(label(&line.name, TypeRole::Body, Ink::Text, a))
                .child(label(
                    &format!("{}: {detail}", line.dot.word()),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                )),
        )
        .child(actions.child(remove))
}

struct Preview {
    section: Section,
}

impl gpui::Render for Preview {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let a = notchling_kit::ui::window_appearance(window);
        div()
            .size_full()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(
                &self.section.title,
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(content(&self.section, &WeakEntity::new_invalid(), a))
    }
}

pub fn preview(cx: &mut gpui::App) -> gpui::AnyView {
    cx.new(|_| Preview {
        section: crate::sheets::renders::mcp_section(),
    })
    .into()
}

pub fn content(section: &Section, chat: &WeakEntity<ChatView>, a: Appearance) -> Div {
    let mut column = div().flex().flex_col().gap(px(6.0));
    if let Some(note) = &section.note {
        column = column.child(empty(note, a));
    }
    if section.retry {
        let chat = chat.clone();
        column = column.child(
            div().flex().child(
                button(
                    "mcp-details-retry",
                    t::chat::retry(),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(move |_, _, cx| {
                    chat.update(cx, |this, cx| this.mcp_stale(cx)).ok();
                }),
            ),
        );
    }
    for (index, line) in section.lines.iter().enumerate() {
        column = column.child(line_row(index, line, chat, a));
    }
    let chat = chat.clone();
    column.child(
        div().flex().child(
            button(
                "mcp-details-add",
                t::chat::mcp_add_menu(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(move |_, _, cx| {
                chat.update(cx, |this, cx| this.mcp_add_open(None, cx)).ok();
            }),
        ),
    )
}
