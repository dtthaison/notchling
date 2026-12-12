use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, ElementId, Entity, KeyDownEvent,
    ScrollHandle, SharedString, Stateful, Window,
};

use super::{
    card, editor_field, icon_button, icon_button_small, label, list_row, menu_panel_wide,
    scrollable, sheet_columns, sidebar_item, KitPart, KitStyled, SheetPart, TextEditor,
    TextEditorEvent,
};
use crate::browse::{Columns, Selection};
use crate::metric::{MENU_MAX_HEIGHT, SIDE_PADDING, SPACE, TITLE_BAR};
use crate::{Appearance, ButtonKind, Icon, Ink, PartState, TypeRole};

pub struct BrowseRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub mark: Icon,
    pub trailing: Option<AnyElement>,
}

pub struct BrowseList {
    pub toolbar: Div,
    pub rows: Vec<BrowseRow>,
}

pub struct BrowseContent {
    pub columns: Columns,
    pub header: Div,
    pub banner: Option<Div>,
    pub sidebar: Div,
    pub list: Option<BrowseList>,
    pub details: Option<Div>,
    pub empty: Div,
    pub overlay: Option<Div>,
}

#[derive(Default)]
pub struct BrowseSheet {
    selection: Selection,
    list_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    search: Option<Entity<TextEditor>>,
    filters_open: bool,
    filters: super::FocusCycle,
    single: bool,
}

impl BrowseSheet {
    pub fn new<V: 'static>(placeholder: &str, cx: &mut Context<V>) -> Self {
        let search = cx.new(|cx| {
            TextEditor::new(placeholder, 1, cx)
                .single_line()
                .arrows_pass()
                .tab_stop()
        });
        cx.subscribe(&search, |_, _, _: &TextEditorEvent, cx| cx.notify())
            .detach();
        Self {
            search: Some(search),
            ..Default::default()
        }
    }

    pub fn query<'a>(&'a self, cx: &'a App) -> &'a str {
        self.search
            .as_ref()
            .map_or("", |editor| editor.read(cx).text())
    }

    pub fn clear(&mut self, cx: &mut App) {
        if let Some(editor) = &self.search {
            editor.update(cx, |editor, cx| editor.set_text("", cx));
        }
    }

    pub fn search_focused(&self, window: &Window, cx: &App) -> bool {
        self.search
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_focused(window))
    }

    pub fn selected(&self) -> Option<&str> {
        self.selection.selected()
    }

    pub fn refresh(&mut self, ids: Vec<String>) {
        let old = self.selected().map(str::to_owned);
        if let Some(i) = self.selection.refresh(ids) {
            self.list_scroll.scroll_to_item(i);
        }
        if self.selected() != old.as_deref() {
            self.reset_detail();
        }
    }

    pub fn reset_detail(&mut self) {
        self.detail_scroll = ScrollHandle::new();
    }

    pub fn begin_filters(&mut self) {
        self.filters.begin();
    }

    pub fn focused_filter(&self, window: &Window) -> Option<&ElementId> {
        self.filters.focused(window)
    }

    pub fn filter_chosen(&mut self) {
        self.filters_open = false;
        self.selection.back();
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
        let k = &event.keystroke;
        let plain = !k.modifiers.platform && !k.modifiers.control && !k.modifiers.alt;
        match k.key.as_str() {
            "tab" if self.filters_open => {
                self.filters.advance(window, k.modifiers.shift);
            }
            "tab" if plain => {
                if k.modifiers.shift {
                    window.focus_prev();
                } else {
                    window.focus_next();
                }
            }
            "escape" if self.filters_open => self.filters_open = false,
            _ if self.filters_open => return false,
            "f" if k.modifiers.platform => {
                let Some(search) = &self.search else {
                    return false;
                };
                self.selection.back();
                search.read(cx).focus(window);
            }
            "escape" if !self.query(cx).is_empty() => self.clear(cx),
            "escape" if self.single && self.selection.opened() => self.selection.back(),
            "up" | "down" if plain && !k.modifiers.shift => {
                let old = self.selected().map(str::to_owned);
                if let Some(i) = self.selection.advance(k.key == "down") {
                    self.list_scroll.scroll_to_item(i);
                }
                if self.selected() != old.as_deref() {
                    self.reset_detail();
                }
            }
            "enter" if plain && self.selected().is_some() => self.selection.open(),
            _ => return false,
        }
        true
    }

    pub fn filter(
        &mut self,
        id: impl Into<ElementId>,
        title: &str,
        count: usize,
        selected: bool,
        a: Appearance,
        cx: &App,
    ) -> Stateful<Div> {
        self.filters.button(
            sidebar_item(id, title, count, selected, a).focus(move |s| s.focus_ring(a)),
            cx,
        )
    }

    pub fn section(title: &str, body: Div, a: Appearance) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE[1]))
            .child(label(title, TypeRole::Section, Ink::TextMuted, a))
            .child(card(a).p(px(SPACE[2])).child(body))
    }

    fn search_bar<V: 'static>(
        &self,
        collapsed: bool,
        get: fn(&mut V) -> &mut Self,
        a: Appearance,
        window: &Window,
        cx: &mut Context<V>,
    ) -> Div {
        let mut row = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .p(px(SPACE[1]))
            .gap(px(SPACE[0]));
        if collapsed {
            row = row.child(
                icon_button(
                    "browse-filters",
                    Icon::PanelLeft,
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .debug_selector(|| "browse-filters".into())
                .tab_index(0)
                .focus(move |s| s.focus_ring(a))
                .on_click(cx.listener(move |view, _, _, cx| {
                    get(view).filters_open = true;
                    cx.notify();
                })),
            );
        }
        if let Some(editor) = &self.search {
            row = row.child(
                editor_field(editor, editor.read(cx).is_focused(window), a)
                    .flex_1()
                    .min_w(px(0.0)),
            );
            if !editor.read(cx).is_empty() {
                row = row.child(
                    icon_button_small(
                        "browse-clear",
                        Icon::Close,
                        ButtonKind::Ghost,
                        PartState::Rest,
                        a,
                    )
                    .tab_index(0)
                    .focus(move |s| s.focus_ring(a))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let sheet = get(view);
                        sheet.clear(cx);
                        if let Some(editor) = &sheet.search {
                            editor.read(cx).focus(window);
                        }
                        cx.notify();
                    })),
                );
            }
        }
        row.debug_selector(|| "browse-search".into())
            .part("Browse Search", a, cx)
    }

    pub fn draw<V: 'static>(
        &mut self,
        content: BrowseContent,
        get: fn(&mut V) -> &mut Self,
        a: Appearance,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Div {
        let BrowseContent {
            columns,
            header,
            banner,
            sidebar,
            list,
            details,
            empty,
            overlay,
        } = content;
        let collapsed = columns.sidebar.is_none();
        self.single = list.is_some() && columns.details.is_none();
        self.filters_open &= collapsed && overlay.is_none();
        let mut search = Some(self.search_bar(collapsed, get, a, window, cx));
        let mut filters = Some(sidebar.part("Browse Sidebar", a, cx));
        let sidebar = columns.sidebar.map(|width| {
            let mut side = pane();
            if list.is_none() {
                side = side.children(search.take());
            }
            let body = side.child(scrollable(
                div()
                    .id("browse-sidebar")
                    .debug_selector(|| "browse-sidebar".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .p(px(SPACE[1]))
                    .children(filters.take()),
            ));
            SheetPart {
                width,
                body: body.into_any_element(),
            }
        });
        let show_back = self.single && self.selection.opened();
        let mut detail = pane().debug_selector(|| "browse-details".into());
        if show_back {
            detail = detail.child(
                div().px(px(SPACE[1])).child(
                    icon_button(
                        "browse-back",
                        Icon::ChevronLeft,
                        ButtonKind::Ghost,
                        PartState::Rest,
                        a,
                    )
                    .debug_selector(|| "browse-back".into())
                    .tab_index(0)
                    .focus(move |s| s.focus_ring(a))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        get(v).selection.back();
                        cx.notify();
                    })),
                ),
            );
        }
        let empty_list = list.as_ref().is_some_and(|l| l.rows.is_empty());
        let body = details.unwrap_or(empty);
        detail = detail
            .child(
                scrollable(
                    div()
                        .id("browse-detail")
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .p(px(SIDE_PADDING))
                        .child(body),
                )
                .tracking(&self.detail_scroll),
            )
            .part("Browse Details", a, cx);
        let mut main = pane().children(search);
        let mut right = None;
        if let Some(list) = list.filter(|_| !show_back && !empty_list) {
            let mut rows = div()
                .id("browse-rows")
                .debug_selector(|| "browse-rows".into())
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .px(px(SPACE[1]));
            for BrowseRow {
                id,
                title,
                subtitle,
                mark,
                trailing,
            } in list.rows
            {
                let selected = self.selected() == Some(&id);
                let key = SharedString::from(format!("browse-row-{id}"));
                let row = list_row(key.clone(), mark, &title, &subtitle, selected, a)
                    .debug_selector(|| key.to_string())
                    .tab_index(0)
                    .children(trailing)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let sheet = get(view);
                        if sheet.selected() != Some(&id) {
                            sheet.reset_detail();
                        }
                        sheet.selection.select(&id);
                        cx.notify();
                    }));
                rows = rows.child(row);
            }
            main = main
                .child(list.toolbar)
                .child(scrollable(rows).tracking(&self.list_scroll))
                .part("Browse List", a, cx);
            right = columns.details.map(|width| SheetPart {
                width,
                body: detail.into_any_element(),
            });
        } else {
            main = main.child(detail);
        }
        let mut sheet =
            pane()
                .relative()
                .fill(Ink::Window, a)
                .child(header.part("Browse Header", a, cx));
        if let Some(banner) = banner {
            sheet = sheet.child(scrollable(
                div()
                    .id("browse-banners")
                    .max_h(window.viewport_size().height * 0.25)
                    .overflow_y_scroll()
                    .child(banner.part("Browse Banner", a, cx)),
            ));
        }
        sheet = sheet.child(sheet_columns(sidebar, main.into_any_element(), right, a));
        if self.filters_open {
            if self.focused_filter(window).is_none() {
                self.filters.advance(window, false);
            }
            sheet = sheet.child(
                div()
                    .id("browse-filter-menu")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |view, _, _, cx| {
                            get(view).filters_open = false;
                            cx.notify();
                        }),
                    )
                    .child(
                        menu_panel_wide(a)
                            .mt(px(TITLE_BAR + SPACE[1]))
                            .ml(px(SPACE[1]))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(scrollable(
                                div()
                                    .id("browse-filter-options")
                                    .max_h(px(MENU_MAX_HEIGHT).min(
                                        window.viewport_size().height - px(TITLE_BAR + SPACE[5]),
                                    ))
                                    .overflow_y_scroll()
                                    .children(filters),
                            )),
                    ),
            );
        }
        sheet.children(overlay.map(|o| o.part("Browse Overlay", a, cx)))
    }
}

fn pane() -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h(px(0.0))
        .min_w(px(0.0))
}
