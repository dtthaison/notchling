use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{hsla, icon_button, label};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::delegate_rows::Line;
use super::settings::Row;
use super::settings_view::{switch, SettingsView};

pub fn accounts_block(
    row: &Row,
    rows: &[Line],
    i: usize,
    a: Appearance,
    cx: &mut Context<SettingsView>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .children(
            rows.iter()
                .enumerate()
                .map(|(k, line)| account_line(row, line, i, k, a, cx)),
        )
        .child(label(
            t::settings::delegate_claude_accounts_order(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ))
}

fn account_line(
    row: &Row,
    line: &Line,
    i: usize,
    k: usize,
    a: Appearance,
    cx: &mut Context<SettingsView>,
) -> Div {
    let id = |part: &str| SharedString::from(format!("setting-{i}-{}-{part}", line.id));
    let (toggle, up, down) = (row.clone(), row.clone(), row.clone());
    let (on_toggle, on_up, on_down) = (
        format!("toggle:{}", line.id),
        format!("up:{}", line.id),
        format!("down:{}", line.id),
    );
    let step = |glyph: Icon, part: &str, allowed: bool| {
        let state = if allowed {
            PartState::Rest
        } else {
            PartState::Disabled
        };
        icon_button(id(part), glyph, ButtonKind::Ghost, state, a)
    };
    let up_button = step(Icon::ArrowUp, "up", !line.first);
    let down_button = step(Icon::ArrowDown, "down", !line.last);
    div()
        .min_h(px(28.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .when(k > 0, |r| {
            r.border_t(px(1.0))
                .border_color(hsla(Ink::Hairline.color(a)))
        })
        .child(
            label(&line.email, TypeRole::Body, Ink::Text, a)
                .flex_1()
                .min_w(px(0.0)),
        )
        .child(if line.first {
            up_button
        } else {
            up_button.on_click(cx.listener(move |this, _, _, cx| this.apply(&up, &on_up, cx)))
        })
        .child(if line.last {
            down_button
        } else {
            down_button.on_click(cx.listener(move |this, _, _, cx| this.apply(&down, &on_down, cx)))
        })
        .child(
            switch(id("switch"), line.on, a)
                .on_click(cx.listener(move |this, _, _, cx| this.apply(&toggle, &on_toggle, cx))),
        )
}
