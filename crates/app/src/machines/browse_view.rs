use gpui::{div, prelude::*, px, Context, Div, ElementId, SharedString, Stateful, Window};
use notchling_engine::machines::morning::MorningEntry;
use notchling_kit::metric::{SIDE_PADDING, SPACE};
use notchling_kit::part::button_focus_look;
use notchling_kit::ui::{
    self, icon, icon_button, label, sidebar_heading, BrowseContent, BrowseList, BrowseRow,
    KitStyled,
};
use notchling_kit::{Appearance, ButtonKind, Icon, Ink, PartState, TypeRole};
use notchling_locale::{cluster, machine as t};

use super::browse::{Browser, Filter};
use super::view::MachinesView;
use crate::mac::gate;
use crate::sheets::layout;

pub(super) fn button(
    id: impl Into<ElementId>,
    title: &str,
    kind: ButtonKind,
    state: PartState,
    a: Appearance,
) -> Stateful<Div> {
    let id = id.into();
    ui::button(id.clone(), title, kind, state, a)
        .debug_selector(|| id.to_string())
        .when(state != PartState::Disabled, |b| {
            b.tab_index(0).focus(move |s| {
                s.kit_type(TypeRole::Label)
                    .look(&button_focus_look(kind, a))
                    .focus_ring(a)
            })
        })
}

impl MachinesView {
    pub(super) fn choose(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.typing = None;
        self.browser.filter_chosen();
        self.browser.reset_detail();
        cx.notify();
    }

    fn sidebar(&mut self, page: &Browser, a: Appearance, cx: &mut Context<Self>) -> Div {
        self.browser.begin_filters();
        let mut column = div().flex().flex_col();
        for &(filter, count) in &page.filters {
            if filter == Filter::Jobs {
                column = column.child(sidebar_heading(t::browser_jobs(), a));
            } else if filter == Filter::Joined {
                column = column.child(sidebar_heading(cluster::section_cluster(), a));
            }
            let key = match filter {
                Filter::All => "all-machines".to_owned(),
                Filter::Jobs => "worker-jobs".to_owned(),
                _ => format!("machines-{filter:?}"),
            };
            column = column.child(
                self.browser
                    .filter(
                        SharedString::from(key.clone()),
                        filter.title(),
                        count,
                        self.filter == filter,
                        a,
                        cx,
                    )
                    .debug_selector(|| key)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus);
                        this.choose(filter, cx);
                    })),
            );
        }
        if !page.organizations.is_empty() {
            column = column.child(sidebar_heading(t::browser_organizations(), a));
            for (org, count) in &page.organizations {
                let selected = self.organization.as_ref() == Some(org);
                let name = org.clone();
                column = column.child(
                    self.browser
                        .filter(
                            SharedString::from(format!("machines-org-{org}")),
                            org,
                            *count,
                            selected,
                            a,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.organization = (!selected).then(|| name.clone());
                            window.focus(&this.focus);
                            this.choose(this.filter, cx);
                        })),
                );
            }
        }
        column
    }

    fn toolbar(&self, count: usize, a: Appearance, cx: &mut Context<Self>) -> Div {
        let sort = icon_button(
            "machines-sort",
            if self.reverse {
                Icon::ArrowUp
            } else {
                Icon::ArrowDown
            },
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .tab_index(0)
        .focus(move |s| s.focus_ring(a))
        .debug_selector(|| "machines-sort".into())
        .on_click(cx.listener(|this, _, _, cx| {
            this.reverse = !this.reverse;
            cx.notify();
        }));
        div()
            .flex()
            .flex_shrink_0()
            .px(px(SIDE_PADDING))
            .pb(px(SPACE[1]))
            .items_center()
            .gap(px(SPACE[1]))
            .child(
                label(self.filter.title(), TypeRole::Heading, Ink::Text, a)
                    .elide()
                    .flex_1(),
            )
            .child(label(
                &t::browser_results(count),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(gate::tip_text(
                sort,
                if self.reverse {
                    t::browser_sort_descending()
                } else {
                    t::browser_sort_ascending()
                }
                .into(),
                a,
            ))
    }

    fn no_results(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        if self.model.machines.is_empty() {
            return self.empty(a, cx);
        }
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(SPACE[2]))
            .child(label(t::browser_empty(), TypeRole::Body, Ink::TextMuted, a))
            .child(
                button(
                    "machines-reset",
                    t::browser_reset(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.organization = None;
                    this.browser.clear(cx);
                    this.choose(Filter::All, cx);
                })),
            )
    }

    fn selected_details(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.browser.selected()?;
        Some(match self.filter {
            Filter::Morning(_) => {
                let item = self.model.items.iter().find(|i| i.id == id)?;
                match &item.entry {
                    MorningEntry::Ready(entry) => self.ready_card(item, entry, a, cx),
                    MorningEntry::NeedsYou(entry) => self.needs_you_card(item, entry, a, cx),
                    MorningEntry::Stuck(entry) => self.stuck_card(item, entry, a, cx),
                }
            }
            Filter::Jobs => {
                let m = self.model.machine(id)?;
                self.job_card(&self.model.engine().overlaid(&m), a, cx)
            }
            _ => self.machine_card(&self.model.machine(id)?, a, cx),
        })
    }

    pub(super) fn browse(
        &mut self,
        window: &mut Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = f32::from(window.viewport_size().width);
        let mut columns = layout::columns(width, true, true);
        if let Some(details) = &mut columns.details {
            let space =
                width - columns.sidebar.unwrap_or_default() - crate::chat::panels::COLUMN_MIN;
            *details = space.clamp(*details, layout::THREE_PART.0 / 2.0);
        }
        let page = Browser::cached(
            &mut self.registry,
            &self.model,
            self.filter,
            self.organization.as_deref(),
            self.browser.query(cx),
            self.reverse,
        );
        self.organization = page.organization.clone();
        self.browser
            .refresh(page.rows.iter().map(|row| row.id.clone()).collect());
        let sidebar = self.sidebar(&page, a, cx);
        let toolbar = self.toolbar(page.rows.len(), a, cx);
        let rows = page
            .rows
            .into_iter()
            .map(|row| BrowseRow {
                id: row.id,
                title: row.title,
                subtitle: row.subtitle,
                mark: row.mark,
                trailing: row.flag.map(|mark| {
                    icon(
                        mark,
                        TypeRole::Body.spec().size,
                        if mark == Icon::Warning {
                            Ink::Needs
                        } else {
                            Ink::AccentText
                        },
                        a,
                    )
                    .into_any_element()
                }),
            })
            .collect::<Vec<_>>();
        let empty = if rows.is_empty() {
            self.no_results(a, cx)
        } else {
            div().child(label(t::browser_pick(), TypeRole::Body, Ink::TextMuted, a))
        };
        if self
            .more
            .as_deref()
            .is_some_and(|id| Some(id) != self.browser.selected())
        {
            self.more = None;
        }
        let overlay = self
            .add_to_overlay(a, cx)
            .or_else(|| self.diff_overlay(a, cx))
            .or_else(|| self.confirm_overlay(a, cx))
            .or_else(|| self.sheet_overlay(a, cx));
        let content = BrowseContent {
            columns,
            header: self.top_bar(a, cx),
            banner: Some(self.banners(a, cx)),
            sidebar,
            list: Some(BrowseList { toolbar, rows }),
            details: self.selected_details(a, cx),
            empty,
            overlay,
        };
        self.browser
            .draw(content, |v| &mut v.browser, a, window, cx)
    }
}
