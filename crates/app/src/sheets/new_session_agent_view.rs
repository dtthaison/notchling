use gpui::{div, prelude::*, px, AnyElement, Context, Div, Stateful};
use notchling_kit::metric::{CONTROL, RADIUS_MD};
use notchling_kit::ui::{hsla, label, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::new_session::NewSession;
use super::new_session_agent::AgentMode;
use super::settings_view::switch;
use super::view::{column_title, NewSessionView};

fn pick_row(id: String, title: &str, picked: bool, a: Appearance) -> Stateful<Div> {
    div()
        .id(gpui::SharedString::from(id))
        .w_full()
        .flex_shrink_0()
        .min_h(px(CONTROL))
        .px(px(10.0))
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .cursor_pointer()
        .when(picked, |r| r.fill(Ink::Selection, a))
        .when(!picked, |r| {
            r.hover(move |s| s.bg(hsla(Ink::Raised.color(a))))
        })
        .child(label(title, TypeRole::Label, Ink::Text, a).elide())
}

pub(super) fn options(
    model: &NewSession,
    a: Appearance,
    cx: &mut Context<NewSessionView>,
) -> Vec<AnyElement> {
    if !model.agent_selected() {
        return Vec::new();
    }
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.push(column_title(t::chat::sheet_agent_model(), a).into_any_element());
    if model.agent_models().is_empty() {
        rows.push(
            div()
                .px(px(10.0))
                .child(label(
                    t::chat::sheet_agent_no_models(),
                    TypeRole::Meta,
                    Ink::Needs,
                    a,
                ))
                .into_any_element(),
        );
    }
    for (i, name) in model.agent_models().iter().enumerate() {
        rows.push(
            pick_row(
                format!("agent-model-{i}"),
                name,
                model.agent.model == Some(i),
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.pick_model(i);
                cx.notify();
            }))
            .into_any_element(),
        );
    }
    rows.push(column_title(t::chat::sheet_agent_mode(), a).into_any_element());
    for mode in AgentMode::ALL {
        rows.push(
            super::view::choice_row(
                format!("agent-mode-{}", mode.id()),
                mode.title(),
                mode.detail(),
                model.agent.mode == mode,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.set_mode(mode);
                cx.notify();
            }))
            .into_any_element(),
        );
    }
    if let Some(warning) = model.full_warning() {
        rows.push(
            div()
                .px(px(10.0))
                .child(label(warning, TypeRole::Meta, Ink::Needs, a))
                .into_any_element(),
        );
    }
    rows.push(
        div()
            .id("agent-network")
            .w_full()
            .flex_shrink_0()
            .min_h(px(CONTROL))
            .px(px(10.0))
            .pt(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(label(
                        t::chat::sheet_agent_network(),
                        TypeRole::Label,
                        Ink::Text,
                        a,
                    ))
                    .child(label(
                        t::chat::sheet_agent_network_detail(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    )),
            )
            .child(
                switch("agent-network-switch".into(), model.agent.network, a).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.model.toggle_network();
                        cx.notify();
                    }),
                ),
            )
            .into_any_element(),
    );
    rows
}
