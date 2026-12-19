use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Context, Div, Entity, Stateful, Window,
};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, editor_field, label, scrollable, sidebar_entry, sidebar_heading, TextEditor,
    TextEditorEvent,
};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::SettingsView;
use crate::sheets::agents::{Page, Tool};
use crate::sheets::agents_view::{agents_page, OwnSections};
use crate::sheets::settings::Section;
use crate::sheets::settings_pages::{
    changed, count, found, matches, page_of, reveal_offset, target,
};

impl SettingsView {
    pub(super) fn search_editor(&mut self, cx: &mut Context<Self>) -> Entity<TextEditor> {
        if let Some((editor, _)) = &self.search {
            return editor.clone();
        }
        let editor =
            cx.new(|cx| TextEditor::new(t::settings::search_placeholder(), 1, cx).single_line());
        if !self.query.is_empty() {
            let query = self.query.clone();
            editor.update(cx, |e, cx| e.set_text(&query, cx));
        }
        let events = cx.subscribe(&editor, |this, editor, event: &TextEditorEvent, cx| {
            if *event == TextEditorEvent::Changed {
                this.query = editor.read(cx).text().to_owned();
                cx.notify();
            }
        });
        self.search = Some((editor.clone(), events));
        editor
    }

    pub fn with_query(mut self, query: &str) -> SettingsView {
        self.query = query.to_owned();
        self
    }

    pub fn open_at(&mut self, key: &str, cx: &mut Context<Self>) {
        let values = self.values.clone();
        let read = move |k: &str| values.get(k).cloned();
        let (_, all) = self.indexed(&read, cx);
        let Some(page) = target(&all, key) else {
            return;
        };
        self.pick_page(page, cx);
        self.mark(page_of(&all, key).is_some().then(|| key.to_owned()));
        cx.notify();
    }

    pub fn with_mark(mut self, key: &str) -> SettingsView {
        self.mark(Some(key.to_owned()));
        self
    }

    pub(super) fn mark(&mut self, key: Option<String>) {
        self.reveal.set(key.is_some());
        self.highlight = key;
    }

    pub(super) fn marks(&self, key: &str) -> bool {
        !key.is_empty() && self.highlight.as_deref() == Some(key)
    }

    pub(super) fn reveal_probe(&self) -> impl IntoElement {
        let handle = self.scroll.clone();
        let pending = self.reveal.clone();
        let probe = canvas(
            move |row, window, _| {
                if !pending.get() {
                    return;
                }
                let view = handle.bounds();
                if view.size.height <= px(0.0) {
                    window.refresh();
                    return;
                }
                pending.set(false);
                let offset = handle.offset();
                let moved = reveal_offset(
                    f32::from(offset.y),
                    (f32::from(view.top()), f32::from(view.size.height)),
                    (f32::from(row.top()), f32::from(row.bottom())),
                    f32::from(handle.max_offset().height),
                );
                if let Some(y) = moved {
                    handle.set_offset(point(offset.x, px(y)));
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .size_full();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .debug_selector(|| "settings-marked".to_owned())
            .child(probe)
    }

    fn pick_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.pages_open = false;
        self.mark(None);
        if !self.query.is_empty() {
            self.query.clear();
            if let Some((editor, _)) = &self.search {
                editor.update(cx, |e, cx| e.set_text("", cx));
            }
        }
        self.show_page(page, cx);
    }

    fn search_field(
        &self,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (editor, _) = self.search.as_ref()?;
        let focused = editor.read(cx).is_focused(window);
        Some(
            div()
                .id("settings-search")
                .cursor_text()
                .child(editor_field(editor, focused, a))
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some((editor, _)) = &this.search {
                        editor.read(cx).focus(window);
                    }
                    cx.notify();
                })),
        )
    }

    pub(super) fn narrow_body(
        &mut self,
        shown: Vec<(Page, Section)>,
        all: Vec<(Page, Section)>,
        read: &dyn Fn(&str) -> Option<Value>,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.pages_open;
        let pages = div()
            .debug_selector(|| "settings-pages-button".to_owned())
            .child(
                button(
                    "settings-pages",
                    self.page.title(),
                    if open {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pages_open = !this.pages_open;
                    cx.notify();
                })),
            );
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(SIDE_PADDING))
            .pt(px(10.0))
            .child(pages)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .children(self.search_field(a, window, cx)),
            );
        let body = if open && self.query.trim().is_empty() {
            self.sidebar_body(&all, read, false, a, window, cx)
        } else {
            self.page_body(shown, all, read, a, cx)
        };
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h(px(0.0)).flex().flex_col().child(body))
            .into_any_element()
    }

    pub(super) fn sidebar_body(
        &self,
        all: &[(Page, Section)],
        read: &dyn Fn(&str) -> Option<Value>,
        with_search: bool,
        a: Appearance,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div()
            .id("settings-sidebar")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(2.0));
        if with_search {
            body = body.children(self.search_field(a, window, cx).map(|f| f.pb(px(6.0))));
        }
        let searching = !self.query.trim().is_empty();
        let changed_rows: usize = found(all.to_vec(), &|_, _, row| changed(row, read))
            .iter()
            .map(|(_, s)| s.rows.len())
            .sum();
        let mut group = None;
        for page in Page::ALL {
            if group != Some(page.group()) {
                group = Some(page.group());
                if let Some(title) = page.group().title() {
                    body = body.child(sidebar_heading(title, a));
                }
            }
            let shown = if page == Page::Changed {
                Some(changed_rows)
            } else {
                count(all, page)
            };
            body = body.child(
                sidebar_entry(
                    gpui::SharedString::from(format!("settings-page-{}", page.id())),
                    page.title(),
                    shown,
                    !searching && self.page == page,
                    a,
                )
                .debug_selector(move || format!("settings-page-{}", page.id()))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_page(page, cx))),
            );
        }
        scrollable(body).into_any_element()
    }

    pub(super) fn page_body(
        &mut self,
        shown: Vec<(Page, Section)>,
        all: Vec<(Page, Section)>,
        read: &dyn Fn(&str) -> Option<Value>,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self.query.trim().to_owned();
        if query.is_empty() && self.page == Page::Activity {
            return div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .children(
                    self.activity
                        .clone()
                        .map(|view| div().flex_1().min_h(px(0.0)).child(view)),
                )
                .into_any_element();
        }
        let mut list = div()
            .id("settings-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(SIDE_PADDING))
            .flex()
            .flex_col()
            .gap(px(14.0));
        let mut n = 0;
        if !query.is_empty() {
            let hits = found(all, &|page, section, row| {
                matches(page, section, row, &query)
            });
            if hits.is_empty() {
                list = list.child(label(
                    t::settings::search_none(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ));
            }
            for (_, section) in &hits {
                list = list.child(self.section_view(section, &mut n, a, cx));
            }
            return scrollable(list).into_any_element();
        }
        match self.page {
            Page::Changed => {
                let rows = found(all, &|_, _, row| changed(row, read));
                let note = if rows.is_empty() {
                    t::settings::changed_none()
                } else {
                    t::settings::changed_note()
                };
                list = list.child(label(note, TypeRole::Meta, Ink::TextFaint, a));
                for (_, section) in &rows {
                    list = list.child(self.section_view(section, &mut n, a, cx));
                }
            }
            Page::Agent(tool) => {
                let mut settings = Vec::new();
                for (_, section) in shown.iter().filter(|(p, _)| *p == Page::Agent(tool)) {
                    settings.push(self.section_view(section, &mut n, a, cx));
                    if tool == Tool::Antigravity {
                        settings.extend(self.sidecar_section(a, cx));
                    }
                    if tool == Tool::NotchlingAgent {
                        settings.push(self.mcp_section(a, cx));
                    }
                }
                let chrome = self.chrome_section(a, cx);
                let handlers = self.client_handlers(cx);
                list = list.child(agents_page(
                    tool,
                    OwnSections { settings, chrome },
                    &self.hooks,
                    self.client.as_ref(),
                    &handlers,
                    a,
                    cx,
                ));
            }
            page => {
                for (_, section) in shown.iter().filter(|(p, _)| *p == page) {
                    list = list.child(self.section_view(section, &mut n, a, cx));
                }
                if page == Page::Permissions {
                    list = list.children(self.cluster_section(a, cx));
                }
                list = list.children(self.organizations_page());
                list = list.children(self.costs_page());
                list = list.children(self.delivery_page());
                list = list.children(self.checks_page());
                list = list.children(self.autonomy_page());
                if page == Page::Costs {
                    list = list.child(self.render_skills(read, n + 1, a, cx));
                }
            }
        }
        scrollable(list).tracking(&self.scroll).into_any_element()
    }
}
