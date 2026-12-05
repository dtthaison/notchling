use gpui::{div, prelude::*, px, Context, Div, EventEmitter, Render, SharedString, Window};
use notchling_engine::whatsnew::Release;
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, hsla, icon, label, scrollable, window_appearance, KitStyled,
};
use notchling_kit::{Appearance, Icon, IconSize, Ink, TypeRole};
use notchling_locale as t;

use super::header::sheet_header;
use super::view::Dismiss;
use super::whats_new::{heading, sections, Model, CHANGELOG_URL};

pub struct WhatsNewView {
    model: Model,
}

impl EventEmitter<Dismiss> for WhatsNewView {}

impl WhatsNewView {
    pub fn new(model: Model) -> WhatsNewView {
        WhatsNewView { model }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    fn notes(&self, release: &Release, a: Appearance) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(sections(release).into_iter().map(|section| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(label(&section.title, TypeRole::Section, Ink::TextFaint, a))
                    .children(section.items.iter().map(|item| {
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(label("·", TypeRole::Body, Ink::TextMuted, a))
                            .child(
                                label(item, TypeRole::Body, Ink::Text, a)
                                    .flex_1()
                                    .min_w(px(0.0)),
                            )
                    }))
            }))
    }

    fn top(&self, release: &Release, a: Appearance) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(label(&heading(release), TypeRole::Heading, Ink::Text, a))
            .child(self.notes(release, a))
    }

    fn older_row(&self, release: &Release, a: Appearance, cx: &mut Context<Self>) -> Div {
        let version = release.version.clone();
        let open = self.model.is_open(&version);
        let glyph = if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let toggled = version.clone();
        let head = div()
            .id(SharedString::from(format!("whats-new-{version}")))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .child(icon(glyph, IconSize::Row.points(), Ink::TextMuted, a))
            .child(label(&heading(release), TypeRole::Label, Ink::Text, a))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.toggle(&toggled);
                cx.notify();
            }));
        card(a).flex().flex_col().child(head).when(open, |row| {
            row.child(
                div()
                    .px(px(12.0))
                    .pb(px(12.0))
                    .child(self.notes(release, a)),
            )
        })
    }

    fn older(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        if self.model.older().is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(label(
                    t::chat::whats_new_older(),
                    TypeRole::Section,
                    Ink::TextFaint,
                    a,
                ))
                .children(
                    self.model
                        .older()
                        .iter()
                        .map(|release| self.older_row(release, a, cx))
                        .collect::<Vec<_>>(),
                ),
        )
    }

    fn footer(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(12.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .fill(Ink::Window, a)
            .border_t(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(
                button(
                    "whats-new-changelog",
                    t::chat::whats_new_changelog(),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(CHANGELOG_URL))),
            )
    }
}

impl Render for WhatsNewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let body = match self.model.top() {
            Some(release) => div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(self.top(release, a))
                .children(self.older(a, cx)),
            None => div().child(card(a).px(px(12.0)).py(px(10.0)).child(label(
                t::chat::whats_new_none(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ))),
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Info,
                t::chat::whats_new_title(),
                Vec::new(),
                a,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(scrollable(
                        div().id("whats-new-body").p(px(SIDE_PADDING)).child(body),
                    )),
            )
            .child(self.footer(a, cx))
    }
}
