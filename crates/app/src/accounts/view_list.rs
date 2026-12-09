use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful, Window};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::ui::{avatar, editor_field, label, list_row_with, scrollable, KitStyled};
use notchling_kit::{sentence, Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::browse::{self, Entry, Filter};
use super::limits::Zone;
use super::model::{title_of, Page, CLAUDE_CODE};
use super::store::Snapshot;
use super::view::AccountsView;
use super::view_rows::{add_panel, bar, AddEvent, Handler};
use crate::mac::gate;

const ROW_AVATAR: f32 = 26.0;
const MARK_WIDTH: f32 = 34.0;
const DOT: f32 = 8.0;

pub(super) struct Shown {
    pub pages: Vec<Page>,
    pub entries: Vec<Entry>,
    pub shown: Vec<usize>,
    pub picked: Option<usize>,
    pub query: String,
    pub providers: Vec<String>,
    pub endpoints: usize,
    pub cost_accounts: usize,
}

impl Shown {
    pub fn page(&self, provider: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.provider == provider)
    }

    pub fn entry(&self) -> Option<&Entry> {
        self.picked.and_then(|i| self.entries.get(i))
    }
}

impl AccountsView {
    pub(super) fn shown(&self, s: &Snapshot, cx: &Context<Self>) -> Shown {
        let pages = browse::pages(s, &self.switches(), self.busy, self.now(), Zone::LOCAL);
        let entries = browse::entries(s, &pages);
        let query = self.search.read(cx).text().to_owned();
        let shown = browse::visible(&entries, &self.filter, &query);
        let picked = browse::picked(&entries, &shown, self.selected.as_deref());
        Shown {
            providers: browse::providers(s),
            endpoints: s.endpoints.len(),
            cost_accounts: s.cost.as_ref().map(|c| c.by_account.len()).unwrap_or(0),
            pages,
            entries,
            shown,
            picked,
            query,
        }
    }

    pub(super) fn main_part(
        &self,
        b: &Shown,
        inline_details: bool,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = scrollable(self.list_inner(b, inline_details, a, cx));
        let total = b.entries.len();
        let count = if b.query.trim().is_empty() && self.filter == Filter::All {
            t::accounts::count_total(total)
        } else {
            t::accounts::count_of(b.shown.len(), total)
        };
        let focused = self.search.read(cx).is_focused(window);
        let bar = (total > 0).then(|| {
            div()
                .flex_shrink_0()
                .px(px(SIDE_PADDING))
                .py(px(8.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .id("accounts-search")
                        .flex_1()
                        .min_w(px(0.0))
                        .cursor_text()
                        .child(editor_field(&self.search, focused, a))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.search.read(cx).focus(window);
                            cx.notify();
                        })),
                )
                .child(label(&count, TypeRole::Meta, Ink::TextMuted, a).flex_shrink_0())
        });
        let panel = self.sign_in_footer(b, a, cx);
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .children(bar)
            .child(list)
            .children(panel)
            .into_any_element()
    }

    pub(super) fn sign_in_footer(
        &self,
        b: &Shown,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (provider, panel) = browse::sign_in_panel(&b.pages)?;
        let provider = provider.to_owned();
        let on: Handler<Self, AddEvent> =
            Rc::new(move |this, event, cx| this.add_event(provider.clone(), event, cx));
        Some(add_panel(panel, a, cx, on))
    }

    fn list_inner(
        &self,
        b: &Shown,
        inline_details: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut body = div()
            .id("accounts-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(8.0))
            .gap(px(2.0));
        if let Some(off) = b.pages.first().and_then(|p| p.off) {
            body = body.child(
                label(&sentence(off), TypeRole::Meta, Ink::TextMuted, a)
                    .px(px(10.0))
                    .pb(px(6.0)),
            );
        }
        let by_provider = matches!(self.filter, Filter::Provider(_));
        for index in &b.shown {
            let Some(entry) = b.entries.get(*index) else {
                continue;
            };
            let selected = b.picked == Some(*index);
            body = body.child(self.account_row(entry, selected, !by_provider, a, cx));
            if selected && inline_details {
                if let Some(details) = self.details_content(b, a, cx) {
                    body = body.child(details.px(px(10.0)).pt(px(4.0)).pb(px(10.0)));
                }
            }
        }
        if b.shown.is_empty() {
            let empty = match &self.filter {
                Filter::Provider(p) if b.query.trim().is_empty() => b.page(p).and_then(|p| p.empty),
                Filter::All if b.entries.is_empty() => b.page(CLAUDE_CODE).and_then(|p| p.empty),
                _ => None,
            };
            body = body.child(
                label(
                    empty.unwrap_or(t::accounts::no_match()),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                )
                .p(px(10.0)),
            );
        }
        for page in &b.pages {
            let mine = match &self.filter {
                Filter::Provider(p) => *p == page.provider,
                _ => true,
            };
            if let Some(note) = page.note.as_deref().filter(|_| mine) {
                body = body.child(
                    label(note, TypeRole::Meta, Ink::TextMuted, a)
                        .px(px(10.0))
                        .pt(px(6.0)),
                );
            }
        }
        if let Some(banner) = &self.banner {
            let ink = if banner.warning {
                Ink::Needs
            } else {
                Ink::TextMuted
            };
            body = body.child(
                label(&banner.text, TypeRole::Meta, ink, a)
                    .px(px(10.0))
                    .pt(px(6.0)),
            );
        }
        let error = b.pages.first().and_then(|p| p.error.clone());
        if let Some(e) = error.as_deref().or(self.note.as_deref()) {
            body = body.child(
                label(e, TypeRole::Meta, Ink::Needs, a)
                    .px(px(10.0))
                    .pt(px(6.0)),
            );
        }
        body
    }

    fn account_row(
        &self,
        entry: &Entry,
        selected: bool,
        with_provider: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row = &entry.row;
        let key = entry.key();
        let subtitle = match (with_provider, row.subtitle.is_empty()) {
            (true, true) => title_of(&row.provider).to_owned(),
            (true, false) => format!("{} · {}", title_of(&row.provider), row.subtitle),
            (false, _) => row.subtitle.clone(),
        };
        let mut trailing = div().flex().items_center().gap(px(8.0)).flex_shrink_0();
        if let Some(line) = browse::mark(row) {
            let tip = SharedString::from(format!("{} {}", line.label, line.percent_text));
            let mark = div()
                .id(SharedString::from(format!("accounts-mark-{key}")))
                .w(px(MARK_WIDTH))
                .flex()
                .child(bar(line.percent, line.fill, 4.0, a));
            trailing = trailing.child(gate::tip_text(mark, tip, a));
        }
        let dot = div()
            .id(SharedString::from(format!("accounts-in-use-{key}")))
            .size(px(DOT))
            .rounded_full()
            .when(row.in_use, |d| d.fill(Ink::Accent, a));
        trailing = trailing.child(if row.in_use {
            gate::tip_text(dot, t::accounts::in_use().into(), a)
        } else {
            dot
        });
        list_row_with(
            SharedString::from(format!("accounts-row-{key}")),
            avatar(&row.email, ROW_AVATAR, None, Ink::Window, a),
            &row.email,
            &subtitle,
            trailing,
            selected,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx)))
    }
}
