use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::ui::{hsla, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::delegate_pool_rows::PoolLine;
use super::settings::Row;
use super::settings_view::{switch, SettingsView};

pub fn accounts_block(
    row: &Row,
    rows: &[PoolLine],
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
            t::settings::delegate_pool_accounts_note(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ))
}

fn account_line(
    row: &Row,
    line: &PoolLine,
    i: usize,
    k: usize,
    a: Appearance,
    cx: &mut Context<SettingsView>,
) -> Div {
    let id = SharedString::from(format!("setting-{i}-{}-switch", line.id));
    let (toggle, on_toggle) = (row.clone(), format!("toggle:{}", line.id));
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
        .child(
            switch(id, line.on, a)
                .on_click(cx.listener(move |this, _, _, cx| this.apply(&toggle, &on_toggle, cx))),
        )
}
