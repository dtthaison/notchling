use gpui::{div, prelude::*, px, AnyElement, Context, Div, MouseButton, MouseDownEvent};
use notchling_engine::app_update::Button as UpdateButton;
use notchling_kit::labels::Corner;
use notchling_kit::metric::{SIDE_PADDING, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button_with, hsla, icon_button, label, parts_button, parts_on, parts_tip, phone_mark,
    toggle_parts, KitPart, KitStyled,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::phone::{button_tip_off, button_tip_on};
use super::render_map::WindowRegion;
use super::sidebar::{HEADER_BUTTON, HEADER_ROW, HIDDEN_HEADER_START};
use super::ChatView;
use crate::chat::header::header;
use crate::mac::{gate, update_watch};

pub(super) fn chip(text: &str, a: Appearance) -> Div {
    div()
        .h(px(20.0))
        .px(px(8.0))
        .flex_shrink_0()
        .rounded_full()
        .fill(Ink::Raised, a)
        .flex()
        .items_center()
        .child(label(text, TypeRole::Meta, Ink::TextMuted, a))
}

fn phone_button(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> impl IntoElement {
    let on = view.bridge_on();
    let kind = if view.phone.is_some() {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let tip = if on {
        button_tip_on()
    } else {
        button_tip_off()
    };
    let ink = if view.phone.is_some() {
        Ink::Text
    } else {
        Ink::TextMuted
    };
    gate::tip(
        button_with(
            "phone-button",
            phone_mark(14.0, ink, a),
            kind,
            PartState::Rest,
            a,
        )
        .size(px(HEADER_BUTTON))
        .px(px(0.0)),
        tip,
        a,
    )
    .relative()
    .when(on, |b| {
        b.child(
            div()
                .absolute()
                .top(px(5.0))
                .right(px(5.0))
                .size(px(6.0))
                .rounded_full()
                .fill(Ink::Done, a),
        )
    })
    .on_click(cx.listener(|this, _, _, cx| this.toggle_phone(cx)))
    .part_at("Phone Button", Corner::BottomTrailing, a, cx)
}

fn details_button(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> impl IntoElement {
    let shown = !view.details_hidden;
    let kind = if shown {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let tip = if shown {
        t::chat::window_hide_details()
    } else {
        t::chat::window_show_details()
    };
    gate::tip_text(
        icon_button("details-button", Icon::PanelRight, kind, PartState::Rest, a),
        tip.into(),
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_details(cx)))
    .part_at("Details Button", Corner::BottomTrailing, a, cx)
}

fn more_button(
    view: &ChatView,
    id: &str,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> impl IntoElement {
    let open = view.row_menu.as_ref().is_some_and(|m| m.row_id == id);
    let kind = if open {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let row = id.to_owned();
    gate::tip_text(
        icon_button("session-more", Icon::More, kind, PartState::Rest, a),
        t::chat::session_menu_tip().into(),
        a,
    )
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.open_session_menu(&row, event.position, cx);
            cx.stop_propagation();
        }),
    )
    .part_at("Session Menu Button", Corner::BottomTrailing, a, cx)
}

pub(super) fn parts_toggle(a: Appearance, cx: &mut Context<ChatView>) -> impl IntoElement {
    let on = parts_on(cx);
    gate::tip_text(parts_button("parts", a, cx), parts_tip(on).into(), a)
        .on_click(|_, _, cx| {
            toggle_parts(cx);
        })
        .part_at("Parts Button", Corner::BottomTrailing, a, cx)
}

pub(super) fn version_label(a: Appearance, cx: &mut Context<ChatView>) -> impl IntoElement {
    gate::tip_text(
        label(env!("CARGO_PKG_VERSION"), TypeRole::Meta, Ink::TextMuted, a)
            .id("version")
            .cursor_pointer(),
        t::chat::whats_new_tip().into(),
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.open_whats_new(cx)))
}

fn header_parts_toggle(
    view: &ChatView,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> Option<impl IntoElement> {
    (!view.details_visible()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(SPACE[1]))
            .child(version_label(a, cx))
            .child(parts_toggle(a, cx))
    })
}

fn update_button(a: Appearance, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let (shown, tip) = match update_watch::button(cx) {
        UpdateButton::Hidden => return None,
        UpdateButton::Progress { version } => {
            let dot = div().size(px(SPACE[1])).rounded_full().fill(Ink::Accent, a);
            let holder = div()
                .id("update-progress")
                .size(px(HEADER_BUTTON))
                .flex()
                .items_center()
                .justify_center()
                .child(dot);
            (holder, t::update::downloading_tip(&version))
        }
        UpdateButton::Update { version } => {
            let text = label(t::update::button(), TypeRole::Meta, Ink::Text, a);
            let button = button_with("update", text, ButtonKind::Ghost, PartState::Rest, a)
                .on_click(cx.listener(|_, _, _, cx| update_watch::install(cx)));
            (button, t::update::button_tip(&version))
        }
    };
    let element = gate::tip_text(shown, tip.into(), a)
        .part_at("Update Button", Corner::BottomTrailing, a, cx)
        .into_any_element();
    Some(element)
}

fn inbox_button(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> impl IntoElement {
    let unread = view.inbox.unread();
    let kind = if view.inbox_panel.is_some() {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let button = gate::tip_text(
        icon_button("inbox", Icon::Bell, kind, PartState::Rest, a),
        t::chat::inbox_tip().into(),
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_inbox(cx)))
    .part_at("Inbox Button", Corner::BottomTrailing, a, cx);
    let badge = (unread > 0).then(|| {
        let text = if unread > 9 {
            "9+".to_owned()
        } else {
            unread.to_string()
        };
        div()
            .absolute()
            .top(px(0.0))
            .right(px(0.0))
            .min_w(px(SPACE[3]))
            .h(px(SPACE[3]))
            .px(px(SPACE[0] / 2.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(SPACE[3]))
            .fill(Ink::Accent, a)
            .child(label(&text, TypeRole::Meta, Ink::OnAccent, a))
    });
    div().relative().child(button).children(badge)
}

pub fn render(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Div {
    let bar = div()
        .h(px(HEADER_ROW))
        .flex_shrink_0()
        .px(px(SIDE_PADDING))
        .flex()
        .items_center()
        .gap(px(4.0))
        .border_b(px(1.0))
        .border_color(hsla(Ink::Hairline.color(a)))
        .when(view.sidebar_hidden, |bar| bar.pl(px(HIDDEN_HEADER_START)));
    let Some(session) = view.selected_session() else {
        return bar
            .child(
                label(
                    t::chat::window_no_session(),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                )
                .flex_1(),
            )
            .child(details_button(view, a, cx))
            .child(super::terminal::button(view, a, cx))
            .child(super::simulator::button_in_header(view, a, cx))
            .child(phone_button(view, a, cx))
            .children(header_parts_toggle(view, a, cx))
            .children(update_button(a, cx))
            .child(inbox_button(view, a, cx))
            .window_region_badge(a, cx)
            .part_at("Header", Corner::Bottom, a, cx);
    };
    let h = header(
        session,
        &view.conversation,
        &view.root.home,
        view.session_catalog(),
    );
    bar.child(
        label(&h.title, TypeRole::Heading, Ink::Text, a)
            .flex_1()
            .min_w(px(0.0))
            .elide()
            .part_at("Session Name", Corner::Trailing, a, cx),
    )
    .child(more_button(view, &session.agent.id, a, cx))
    .child(details_button(view, a, cx))
    .child(super::terminal::button(view, a, cx))
    .child(super::simulator::button_in_header(view, a, cx))
    .child(phone_button(view, a, cx))
    .children(header_parts_toggle(view, a, cx))
    .children(update_button(a, cx))
    .child(inbox_button(view, a, cx))
    .window_region_badge(a, cx)
    .part_at("Header", Corner::Bottom, a, cx)
}
