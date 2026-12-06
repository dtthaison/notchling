use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful, Window};
use notchling_engine::vault::entry::{Kind, VaultEntry};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{
    button, editor_field, label, list_row, scrollable, sheet_columns, SheetPart,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::browse::{self, Filter};
use super::copy_name;
use super::form::Form;
use super::list::{kind_label, List};
use super::view::VaultSheetView;
use crate::mac::gate;
use crate::sheets::layout;

impl VaultSheetView {
    pub(super) fn list_view(
        &self,
        l: &List,
        entries: &[VaultEntry],
        width: f32,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let have = !entries.is_empty();
        let columns = layout::columns(width, have, have);
        let query = self.search.read(cx).text().to_owned();
        let shown = browse::visible(entries, &self.filter, &query, self.today());
        let count = if query.trim().is_empty() && self.filter == Filter::All {
            t::vault::count_total(entries.len())
        } else {
            t::vault::count_of(shown.len(), entries.len())
        };
        let main = self.main_part(l, &shown, &count, a, window, cx);
        let sidebar = columns.sidebar.map(|width| SheetPart {
            width,
            body: self.sidebar_body(entries, a, cx),
        });
        let details = columns.details.map(|width| SheetPart {
            width,
            body: self.details_body(l, a, cx),
        });
        sheet_columns(sidebar, main, details, a).into_any_element()
    }

    fn main_part(
        &self,
        l: &List,
        shown: &[usize],
        count: &str,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = scrollable(self.list_inner(l, shown, a, cx));
        if l.rows.is_empty() {
            return list.into_any_element();
        }
        let focused = self.search.read(cx).is_focused(window);
        let bar = div()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .py(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .id("vault-search")
                    .flex_1()
                    .min_w(px(0.0))
                    .cursor_text()
                    .child(editor_field(&self.search, focused, a))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.search.read(cx).focus(window);
                        cx.notify();
                    })),
            )
            .child(label(count, TypeRole::Meta, Ink::TextMuted, a).flex_shrink_0());
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(bar)
            .child(list)
            .into_any_element()
    }

    fn list_inner(
        &self,
        l: &List,
        shown: &[usize],
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let compact = !l.rows.is_empty();
        let mut body = div()
            .id("vault-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        body = if compact {
            body.p(px(8.0)).gap(px(2.0))
        } else {
            body.p(px(SIDE_PADDING)).gap(px(8.0))
        };
        if let Some(off) = l.off {
            body = body.child(
                label(off, TypeRole::Meta, Ink::TextMuted, a)
                    .when(compact, |note| note.px(px(10.0)).pb(px(6.0))),
            );
        }
        if let Some((empty, add)) = &l.empty {
            let b = button(
                "add-secret",
                "Add Secret",
                ButtonKind::Primary,
                gate::state(*add),
                a,
            );
            let b = gate::tip(b, *add, a).when(add.enabled, |b| {
                b.on_click(
                    cx.listener(|this, _, window, cx| this.open_form(Form::add(), window, cx)),
                )
            });
            body = body
                .child(label(empty, TypeRole::Body, Ink::Text, a).pt(px(20.0)))
                .child(label(l.usage, TypeRole::Meta, Ink::TextMuted, a))
                .child(div().flex().child(b));
        }
        for index in shown {
            let Some(row) = l.rows.get(*index) else {
                continue;
            };
            let selected = self.selected.as_deref() == Some(row.name.as_str());
            let mark = if row.kind == kind_label(Kind::Token) {
                Icon::Key
            } else {
                Icon::Account
            };
            let name = row.name.clone();
            body = body.child(
                list_row(
                    SharedString::from(format!("vault-row-{}", row.name)),
                    mark,
                    &row.name,
                    &row.subtitle,
                    selected,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select(&name, cx))),
            );
        }
        if compact && shown.is_empty() {
            body = body
                .child(label(t::vault::no_match(), TypeRole::Body, Ink::TextMuted, a).p(px(10.0)));
        }
        if compact {
            body = body.child(label(l.usage, TypeRole::Meta, Ink::TextFaint, a).pt(px(6.0)));
        }
        if let Some(e) = l.error.as_deref().or(self.note.as_deref()) {
            body = body.child(label(e, TypeRole::Meta, Ink::Needs, a));
        }
        body
    }
}

pub(super) fn copy_button(
    name: &str,
    copied: bool,
    a: Appearance,
    cx: &mut Context<VaultSheetView>,
) -> Div {
    let n = name.to_owned();
    let button = copy_name::button(
        SharedString::from(format!("copy-name-{name}")),
        copied,
        true,
        a,
    )
    .on_click(cx.listener(move |this, _, _, cx| this.copy_name(&n, cx)));
    div()
        .h(px(0.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .child(button)
}

pub(super) fn notice(text: &str, ink: Ink, a: Appearance) -> AnyElement {
    scrollable(div().id("vault-notice").p(px(SIDE_PADDING)).child(label(
        text,
        TypeRole::Body,
        ink,
        a,
    )))
    .into_any_element()
}
