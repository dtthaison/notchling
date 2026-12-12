use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{button, label, scrollable, KitStyled, MONO_FONT};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::copy_name;
use super::form::Form;
use super::list::{List, Row, RENEW_TIP};
use super::view::VaultSheetView;
use super::view_list::copy_button;
use super::view_reveal::field_row;
use crate::mac::gate;

impl VaultSheetView {
    pub(super) fn details_body(
        &self,
        l: &List,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = self
            .selected
            .as_deref()
            .and_then(|name| l.rows.iter().find(|r| r.name == name));
        let Some(row) = row else {
            return div()
                .p(px(SIDE_PADDING))
                .child(label(
                    t::vault::detail_pick_one(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ))
                .into_any_element();
        };
        let copied = copy_name::shows(&self.copied, &row.name);
        let lines = self.field_lines(row);
        let mut kind = div().flex().items_center().gap(px(8.0)).child(label(
            row.kind,
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
        if row.asks_first {
            kind = kind.child(label("Asks first", TypeRole::Meta, Ink::AccentText, a));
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
                        label(&row.name, TypeRole::Heading, Ink::Text, a)
                            .min_w(px(0.0))
                            .elide(),
                    )
                    .child(copy_button(&row.name, copied, a, cx)),
            )
            .child(kind);
        let mut body = div()
            .id("vault-details")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(SIDE_PADDING))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head);
        for line in &lines {
            body = body.child(field_row(&row.name, line, a, cx));
        }
        if let Some(url) = &row.url {
            body = body.child(label(url, TypeRole::Meta, Ink::TextMuted, a).elide());
        }
        body = body.child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(11.0))
                .ink(Ink::TextFaint, a)
                .child(row.vars.clone()),
        );
        if let Some(note) = &row.note {
            body = body.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        if let Some(how_to) = &row.how_to {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(label(
                        t::vault::detail_how_to(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    ))
                    .child(label(how_to, TypeRole::Meta, Ink::TextMuted, a)),
            );
        }
        if let Some(expiry) = &row.expiry {
            body = body.child(label(
                &expiry.text,
                TypeRole::Meta,
                if expiry.expired {
                    Ink::Expired
                } else {
                    Ink::TextMuted
                },
                a,
            ));
        }
        if let Some(date) = &row.updated {
            body = body.child(label(
                &t::vault::detail_updated(date),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        body = body.child(self.detail_buttons(row, a, cx));
        if let Some(uses) = self.uses_section(&row.name, a) {
            body = body.child(uses);
        }
        scrollable(body).into_any_element()
    }

    fn detail_buttons(&self, row: &Row, a: Appearance, cx: &mut Context<Self>) -> Div {
        let name = row.name.clone();
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(4.0));
        if let Some(control) = row.renew {
            let n = name.clone();
            let tip = if control.enabled {
                Some(RENEW_TIP)
            } else {
                control.tooltip
            };
            let c = crate::acting::Control {
                enabled: control.enabled,
                tooltip: tip,
            };
            let b = button(
                SharedString::from(format!("renew-{name}")),
                "Renew…",
                ButtonKind::Ghost,
                gate::state(c),
                a,
            );
            buttons = buttons.child(gate::tip(b, c, a).when(c.enabled, |b| {
                b.on_click(cx.listener(move |this, _, window, cx| this.renew(&n, window, cx)))
            }));
        }
        let n = name.clone();
        let edit = button(
            SharedString::from(format!("edit-{name}")),
            "Edit",
            ButtonKind::Ghost,
            gate::state(row.edit),
            a,
        );
        buttons = buttons.child(gate::tip(edit, row.edit, a).when(row.edit.enabled, |b| {
            b.on_click(cx.listener(move |this, _, window, cx| {
                if let Some(entry) = this.entry(&n) {
                    this.open_form(Form::edit(&entry), window, cx);
                }
            }))
        }));
        let n = name.clone();
        let remove_control = crate::acting::Control {
            enabled: row.remove.enabled,
            tooltip: if row.remove.enabled {
                None
            } else {
                row.remove.tooltip
            },
        };
        let remove = button(
            SharedString::from(format!("remove-{name}")),
            "Remove",
            ButtonKind::Ghost,
            gate::state(remove_control),
            a,
        );
        let remove = if remove_control.enabled {
            gate::tip_text(remove, row.remove_tip.clone().into(), a)
        } else {
            gate::tip(remove, remove_control, a)
        };
        buttons.child(remove.when(remove_control.enabled, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| {
                this.ask_remove(&n, cx);
            }))
        }))
    }
}
