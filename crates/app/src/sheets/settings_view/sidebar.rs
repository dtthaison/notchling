use gpui::{div, prelude::*, px, AnyElement, Context, Entity, Window};
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::ui::{
    editor_field, label, scrollable, sidebar_entry, sidebar_heading, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::SettingsView;
use crate::sheets::agents::{Page, Tool};
use crate::sheets::agents_view::{agents_page, OwnSections};
use crate::sheets::settings::{sections, Section};
use crate::sheets::settings_pages::{changed, count, found, index, matches, page_of};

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
        let named = Page::from_id(key);
        let page = named
            .or_else(|| {
                let values = self.values.clone();
                let read = move |k: &str| values.get(k).cloned();
                let daemon = self.daemon(cx);
                let all = index(sections(&read, &daemon), &read, &[]);
                page_of(&all, key)
            })
            .or_else(|| key.starts_with("delegate").then_some(Page::Delegation));
        let Some(page) = page else {
            return;
        };
        self.pick_page(page, cx);
        self.highlight = named.is_none().then(|| key.to_owned());
        self.reveal = self.highlight.is_some();
        cx.notify();
    }

    fn pick_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.highlight = None;
        if !self.query.is_empty() {
            self.query.clear();
            if let Some((editor, _)) = &self.search {
                editor.update(cx, |e, cx| e.set_text("", cx));
            }
        }
        self.show_page(page, cx);
    }

    pub(super) fn sidebar_body(
        &self,
        all: &[(Page, Section)],
        read: &dyn Fn(&str) -> Option<Value>,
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
        if let Some((editor, _)) = &self.search {
            let focused = editor.read(cx).is_focused(window);
            body = body.child(
                div()
                    .id("settings-search")
                    .pb(px(6.0))
                    .cursor_text()
                    .child(editor_field(editor, focused, a))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some((editor, _)) = &this.search {
                            editor.read(cx).focus(window);
                        }
                        cx.notify();
                    })),
            );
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
                self.reveal_in(rows.iter().map(|(_, s)| s), 1);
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
                self.reveal_in(shown.iter().filter(|(p, _)| *p == page).map(|(_, s)| s), 0);
                for (_, section) in shown.iter().filter(|(p, _)| *p == page) {
                    list = list.child(self.section_view(section, &mut n, a, cx));
                }
                if page == Page::Permissions {
                    list = list.children(self.cluster_section(a, cx));
                }
                list = list.children(self.organizations_page());
                list = list.children(self.costs_page());
                list = list.children(self.delivery_page());
                if page == Page::Costs {
                    list = list.child(self.render_skills(read, n + 1, a, cx));
                }
            }
        }
        self.reveal = false;
        scrollable(list).tracking(&self.scroll).into_any_element()
    }

    fn reveal_in<'s>(&self, sections: impl Iterator<Item = &'s Section>, before: usize) {
        if !self.reveal {
            return;
        }
        let Some(key) = self.highlight.as_deref() else {
            return;
        };
        let at = sections
            .enumerate()
            .find(|(_, s)| s.rows.iter().any(|r| r.key == key))
            .map(|(i, _)| i + before);
        if let Some(ix) = at {
            self.scroll.scroll_to_item(ix);
        }
    }
}
