use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::labels::Corner;
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button_with, label, KitPart, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::ChatView;

pub(super) fn unknown_slash_row(
    view: &ChatView,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> Option<Div> {
    let (_, word, _) = view
        .tools
        .unknown_slash
        .as_ref()
        .filter(|(row, _, _)| Some(row) == view.selected.as_ref())?;
    let tool = view.selected_session()?.tool.name();
    let command = view.tools.command_note.clone();
    let anyway = command.is_none().then(|| {
        button_with(
            "slash-send-anyway",
            label(t::chat::slash_send_anyway(), TypeRole::Label, Ink::Text, a),
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .flex_shrink_0()
        .on_click(cx.listener(|this, _, _, cx| this.send_anyway(cx)))
        .part_at("Send Anyway Button", Corner::Top, a, cx)
    });
    let note = command.unwrap_or_else(|| t::chat::slash_unknown(word, tool));
    Some(
        div()
            .mx(px(SIDE_PADDING))
            .pb(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(label(&note, TypeRole::Meta, Ink::Needs, a).w_full().elide()),
            )
            .children(anyway)
            .child(
                button_with(
                    "slash-send-text",
                    label(t::chat::slash_send_text(), TypeRole::Label, Ink::Text, a),
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .flex_shrink_0()
                .on_click(cx.listener(|this, _, _, cx| this.send_as_text(cx)))
                .part_at("Send As Text Button", Corner::Top, a, cx),
            )
            .part_at("Unknown Command Notice", Corner::Trailing, a, cx),
    )
}
