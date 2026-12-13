use gpui::{div, prelude::*, px, Context, Div, SharedString, Stateful, Window};
use notchling_kit::ui::{
    editor_field, icon, label, list_row_with, scrollable, sidebar_heading, sidebar_item, KitPart,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::assistant_page::status_ink;
use super::browse::{entries, Entry, Group, Selection};
use super::items_view::dot;
use super::model::Board;
use super::view::BotsView;

impl BotsView {
    fn bot_row(
        &self,
        row: &Entry,
        index: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.selected == row.selection;
        let ink = if selected {
            self.assistant
                .as_ref()
                .and_then(|(view, _)| view.read(cx).page.as_ref())
                .map(|page| status_ink(page.bot.paused, &page.turns))
                .unwrap_or(row.ink)
        } else {
            row.ink
        };
        let target = row.selection.clone();
        list_row_with(
            SharedString::from(format!("bots-entry-{index}")),
            dot(ink, a),
            &row.title,
            &row.subtitle,
            div(),
            selected,
            a,
        )
        .debug_selector(move || format!("bots-entry-{index}"))
        .on_click(cx.listener(move |this, _, _, cx| this.select(target.clone(), cx)))
    }

    pub(super) fn sidebar(&self, window: &Window, a: Appearance, cx: &mut Context<Self>) -> Div {
        let editor = self.search.read(cx);
        let query = editor.text().trim();
        let searching = !query.is_empty();
        let search = div()
            .id("bots-search")
            .debug_selector(|| "bots-search".into())
            .flex_shrink_0()
            .p(px(8.0))
            .cursor_text()
            .child(editor_field(&self.search, editor.is_focused(window), a))
            .on_click(cx.listener(|this, _, window, cx| {
                this.search.read(cx).focus(window);
                cx.notify();
            }));
        let rows = entries(self.board.as_ref(), &self.personal, query);
        let mut list = div()
            .id("bots-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(px(8.0))
            .pb(px(8.0))
            .gap(px(2.0));
        if !searching {
            if let Some(work) = &self.work {
                list = list.child(
                    sidebar_item(
                        "bots-work",
                        t::bots::work_title(),
                        work.rows.len(),
                        self.selected == Selection::Work,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.select(Selection::Work, cx))),
                );
            }
        }
        if rows.is_empty() {
            list = list.child(sidebar_heading(t::bots::work_no_match(), a));
        }
        let mut last = None;
        for (index, row) in rows.iter().enumerate() {
            let heading = match row.group {
                Group::Quiet if searching => Group::Active,
                group => group,
            };
            if last != Some(heading) {
                last = Some(heading);
                list = match row.group {
                    Group::Personal => list.child(sidebar_heading(t::bots::work_personal(), a)),
                    Group::Active => list.child(sidebar_heading(t::bots::work_projects(), a)),
                    Group::Quiet if searching => {
                        list.child(sidebar_heading(t::bots::work_projects(), a))
                    }
                    Group::Quiet => {
                        let count = self.board.as_ref().map_or(0, |b| b.quiet.len());
                        let glyph = if self.quiet_open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        };
                        list.child(
                            div()
                                .id("bots-quiet")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(10.0))
                                .py(px(8.0))
                                .child(icon(glyph, TypeRole::Meta.spec().size, Ink::TextMuted, a))
                                .child(label(
                                    &t::bots::board_quiet(count as i64),
                                    TypeRole::Meta,
                                    Ink::TextMuted,
                                    a,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.quiet_open = !this.quiet_open;
                                    cx.notify();
                                })),
                        )
                    }
                };
            }
            let shown = self.quiet_open || searching || self.selected == row.selection;
            if row.group != Group::Quiet || shown {
                list = list.child(self.bot_row(row, index, a, cx));
            }
        }
        if !searching
            && self.board.as_ref().is_some_and(Board::is_empty)
            && self.selected != Selection::Work
        {
            list = list
                .child(sidebar_heading(t::bots::work_projects(), a))
                .child(
                    label(t::bots::board_empty(), TypeRole::Meta, Ink::TextMuted, a).px(px(10.0)),
                );
        }
        div()
            .debug_selector(|| "bots-sidebar".into())
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .part("Bots Sidebar", a, cx)
            .child(search)
            .child(scrollable(list))
    }
}
