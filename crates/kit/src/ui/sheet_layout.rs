use gpui::{div, prelude::*, px, AnyElement, Div, ElementId, Stateful};

use super::icons::icon;
use super::widgets::{interactive, label};
use super::{hsla, KitStyled};
use crate::metric::RADIUS_MD;
use crate::part::{row_look, PartState};
use crate::{Appearance, Icon, Ink, TypeRole};

const LIST_ROW_HEIGHT: f32 = 44.0;
const SIDEBAR_ITEM_HEIGHT: f32 = 30.0;

pub struct SheetPart {
    pub width: f32,
    pub body: AnyElement,
}

fn side(part: SheetPart, a: Appearance) -> Div {
    div()
        .w(px(part.width))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .fill(Ink::Sidebar, a)
        .child(part.body)
}

pub fn sheet_columns(
    sidebar: Option<SheetPart>,
    main: AnyElement,
    details: Option<SheetPart>,
    a: Appearance,
) -> Div {
    let hairline = hsla(Ink::Hairline.color(a));
    let mut row = div().flex().flex_1().min_h(px(0.0));
    if let Some(part) = sidebar {
        row = row.child(side(part, a).border_r(px(1.0)).border_color(hairline));
    }
    row = row.child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .child(main),
    );
    if let Some(part) = details {
        row = row.child(side(part, a).border_l(px(1.0)).border_color(hairline));
    }
    row
}

fn selectable(
    id: impl Into<ElementId>,
    height: f32,
    selected: bool,
    a: Appearance,
) -> Stateful<Div> {
    let state = if selected {
        PartState::Selected
    } else {
        PartState::Rest
    };
    let element = div()
        .id(id)
        .w_full()
        .h(px(height))
        .flex_shrink_0()
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(RADIUS_MD))
        .look(&row_look(state, false, a));
    interactive(
        element,
        state,
        row_look(PartState::Hover, false, a),
        row_look(PartState::Pressed, false, a),
        None,
    )
}

pub fn list_row(
    id: impl Into<ElementId>,
    mark: Icon,
    title: &str,
    subtitle: &str,
    selected: bool,
    a: Appearance,
) -> Stateful<Div> {
    let lines = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(2.0))
        .overflow_hidden()
        .child(label(title, TypeRole::Heading, Ink::Text, a).elide())
        .child(label(subtitle, TypeRole::Meta, Ink::TextMuted, a).elide());
    selectable(id, LIST_ROW_HEIGHT, selected, a)
        .child(icon(mark, 14.0, Ink::TextMuted, a))
        .child(lines)
}

pub fn list_row_with(
    id: impl Into<ElementId>,
    lead: impl IntoElement,
    title: &str,
    subtitle: &str,
    trailing: impl IntoElement,
    selected: bool,
    a: Appearance,
) -> Stateful<Div> {
    let lines = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(2.0))
        .overflow_hidden()
        .child(label(title, TypeRole::Heading, Ink::Text, a).elide())
        .child(label(subtitle, TypeRole::Meta, Ink::TextMuted, a).elide());
    selectable(id, LIST_ROW_HEIGHT, selected, a)
        .child(lead)
        .child(lines)
        .child(trailing)
}

pub fn sidebar_item(
    id: impl Into<ElementId>,
    title: &str,
    count: usize,
    selected: bool,
    a: Appearance,
) -> Stateful<Div> {
    sidebar_entry(id, title, Some(count), selected, a)
}

pub fn sidebar_entry(
    id: impl Into<ElementId>,
    title: &str,
    count: Option<usize>,
    selected: bool,
    a: Appearance,
) -> Stateful<Div> {
    selectable(id, SIDEBAR_ITEM_HEIGHT, selected, a)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(label(title, TypeRole::Label, Ink::Text, a).elide()),
        )
        .children(count.map(|n| label(&n.to_string(), TypeRole::Meta, Ink::TextFaint, a)))
}

pub fn sidebar_heading(title: &str, a: Appearance) -> Div {
    label(title, TypeRole::Meta, Ink::TextFaint, a)
        .px(px(10.0))
        .pt(px(12.0))
        .pb(px(4.0))
}
