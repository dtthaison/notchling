use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{button, label, scrollable, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::browse::{self, Entry, Filter};
use super::limits::{LimitGroup, LimitLine};
use super::model::{login_control, title_of, RowContent};
use super::view::AccountsView;
use super::view_list::Shown;
use super::view_rows::{bar, RowEvent};
use crate::acting::Control;
use crate::mac::gate;
use crate::vault::copy_name;

fn detail_line(line: &LimitLine, a: Appearance) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    label(&line.label, TypeRole::Meta, Ink::TextMuted, a)
                        .flex_1()
                        .min_w(px(0.0))
                        .elide(),
                )
                .child(label(&line.percent_text, TypeRole::Label, Ink::Text, a)),
        )
        .child(
            div().w_full().flex().child(
                bar(line.percent, line.fill, 6.0, a)
                    .debug_selector(|| format!("detail-bar-{}", line.label)),
            ),
        )
        .children(
            line.resets
                .as_deref()
                .filter(|r| !r.is_empty())
                .map(|r| label(r, TypeRole::Meta, Ink::TextFaint, a).elide()),
        )
}

fn detail_limits(groups: &[LimitGroup], a: Appearance) -> Div {
    let mut column = div().flex().flex_col().gap(px(12.0));
    for group in groups {
        let mut block = div().w_full().flex().flex_col().gap(px(8.0));
        if let Some(name) = &group.name {
            block = block.child(label(name, TypeRole::Meta, Ink::TextMuted, a));
        }
        for line in &group.lines {
            block = block.child(detail_line(line, a));
        }
        for note in &group.notes {
            let ink = if note.warning {
                Ink::Needs
            } else {
                Ink::TextMuted
            };
            block = block.child(label(&note.text, TypeRole::Meta, ink, a));
        }
        column = column.child(block);
    }
    column
}

impl AccountsView {
    pub(super) fn details_body(
        &self,
        b: &Shown,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(content) = self.details_content(b, a, cx) else {
            return div()
                .p(px(SIDE_PADDING))
                .child(label(
                    t::accounts::detail_pick_one(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ))
                .into_any_element();
        };
        scrollable(
            div()
                .id("accounts-details")
                .debug_selector(|| "accounts-details".into())
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .p(px(SIDE_PADDING))
                .child(content),
        )
        .into_any_element()
    }

    pub(super) fn details_content(
        &self,
        b: &Shown,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let entry = b.entry()?;
        let row = &entry.row;
        let copied = copy_name::shows(&self.copied, &row.email);
        let email = row.email.clone();
        let copy = copy_name::button_tip(
            SharedString::from(format!("accounts-copy-{}", entry.key())),
            copied,
            !row.email.is_empty(),
            t::accounts::copy_email(),
            a,
        )
        .when(!email.is_empty(), |button| {
            button.on_click(cx.listener(move |this, _, _, cx| this.copy_email(&email, cx)))
        });
        let kind = if row.subtitle.is_empty() {
            title_of(&row.provider).to_owned()
        } else {
            format!("{} · {}", title_of(&row.provider), row.subtitle)
        };
        let mut kind_line = div().flex().items_center().gap(px(8.0)).child(
            label(&kind, TypeRole::Meta, Ink::TextMuted, a)
                .min_w(px(0.0))
                .elide(),
        );
        if row.in_use {
            kind_line = kind_line.child(
                div()
                    .flex_shrink_0()
                    .h(px(18.0))
                    .px(px(7.0))
                    .rounded_full()
                    .fill(Ink::AccentWash, a)
                    .flex()
                    .items_center()
                    .child(label(
                        t::accounts::in_use(),
                        TypeRole::Meta,
                        Ink::AccentText,
                        a,
                    )),
            );
        }
        let head = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        label(&row.email, TypeRole::Heading, Ink::Text, a)
                            .min_w(px(0.0))
                            .elide(),
                    )
                    .child(
                        div()
                            .h(px(0.0))
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .child(copy),
                    ),
            )
            .child(kind_line);
        let mut body = div().w_full().flex().flex_col().gap(px(12.0)).child(head);
        match &row.content {
            RowContent::None => {}
            RowContent::Text { text, warning } => {
                let ink = if *warning { Ink::Needs } else { Ink::TextMuted };
                body = body.child(label(text, TypeRole::Meta, ink, a));
            }
            RowContent::Limits(groups) => body = body.child(detail_limits(groups, a)),
        }
        if let Some(cost) = &row.cost {
            body = body.child(label(cost, TypeRole::Meta, Ink::TextMuted, a));
        }
        if !entry.lanes.is_empty() {
            body = body.child(label(
                &t::accounts::detail_lanes(&entry.lanes.join(", ")),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        body = body.child(self.detail_buttons(entry, b, a, cx));
        Some(body)
    }

    fn detail_buttons(
        &self,
        entry: &Entry,
        b: &Shown,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = &entry.row;
        let key = entry.key();
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(4.0));
        let act =
            |id: &str, title: &str, control: Control, event: RowEvent, cx: &mut Context<Self>| {
                let (provider, account) = (row.provider.clone(), row.id.clone());
                let b = button(
                    SharedString::from(format!("accounts-{id}-{key}")),
                    title,
                    ButtonKind::Ghost,
                    gate::state(control),
                    a,
                );
                gate::tip(b, control, a).when(control.enabled, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.row_event(provider.clone(), account.clone(), event.clone(), cx)
                    }))
                })
            };
        if let Some(control) = row.switch {
            buttons = buttons.child(act(
                "switch",
                t::accounts::switch(),
                control,
                RowEvent::Switch,
                cx,
            ));
        }
        if let Some(control) = row.login {
            let acting = cx
                .try_global::<crate::mac::shell::AppActions>()
                .map(|g| g.0.acting(self.switches().attached))
                .unwrap_or(crate::acting::Acting::On);
            let control = login_control(control, acting);
            let title = match row.at_page {
                true => t::accounts::login_open_again(),
                false => t::accounts::log_in(),
            };
            buttons = buttons.child(act("log-in", title, control, RowEvent::LogIn, cx));
            if row.at_page {
                buttons = buttons.child(act(
                    "cancel-log-in",
                    t::accounts::login_cancel(),
                    control,
                    RowEvent::CancelLogIn,
                    cx,
                ));
            }
        }
        if row.paused {
            let control = Control {
                enabled: true,
                tooltip: None,
            };
            buttons = buttons.child(act(
                "open-session",
                t::accounts::open_session(),
                control,
                RowEvent::OpenSession,
                cx,
            ));
        }
        if entry.signed_out {
            let control = browse::add_button(
                false,
                &Filter::Provider(row.provider.clone()),
                None,
                &b.pages,
            )
            .1;
            buttons = buttons.child(act(
                "sign-in",
                t::accounts::sign_in_again(),
                control,
                RowEvent::SignIn,
                cx,
            ));
        }
        for item in &row.menu {
            buttons = buttons.child(act(
                "remove",
                item.title,
                item.control,
                RowEvent::Remove,
                cx,
            ));
        }
        buttons
    }
}

#[cfg(test)]
#[path = "view_details_tests.rs"]
mod tests;
