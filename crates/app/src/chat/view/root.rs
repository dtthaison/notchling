use super::render_map::WindowRegion;
use super::*;
use crate::mac::dock::Copy as CopyAction;
use gpui::Div;
use notchling_kit::metric::SPACE;
use notchling_kit::ui::hsla;
use notchling_kit::Appearance;

impl ChatView {
    fn release_pictures(&mut self, cx: &mut Context<Self>) {
        let subagent = self
            .open_subagent
            .as_ref()
            .map(|open| open.agent.path.as_str());
        if self.pictures_of.0 == self.selected && self.pictures_of.1.as_deref() == subagent {
            return;
        }
        self.pictures_of = (self.selected.clone(), subagent.map(str::to_owned));
        crate::mac::images::released(cx);
    }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::pane::ROOT_RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let a = window_appearance(window);
        super::render_map::sync(self.chrome.entity_id(), cx);
        self.take_terminal_focus(window);
        if let Some(path) = self.source.take_open() {
            cx.defer_in(window, move |view, window, cx| {
                view.open_file(path, window, cx)
            });
        }
        if let Some(key) = self.source.take_settings_open() {
            cx.defer_in(window, move |view, _, cx| view.show_settings_at(&key, cx));
        }
        self.keys.hold(window, cx);
        if let Some(text) = self.slash_preview.clone() {
            if self.selected_session().is_some() && self.tools.editor.read(cx).text() != text {
                self.tools
                    .editor
                    .update(cx, |editor, cx| editor.set_text(&text, cx));
                self.slash_typed(&text);
                self.redraw_chrome(cx);
            }
        }
        self.release_pictures(cx);
        self.sync_prompt(cx);
        self.read_busy(cx);
        self.sync_asks(window, cx);
        self.sync_vault(window, cx);
        let inset = super::tasks::shown(self);
        self.sync_tasks(cx);
        if super::tasks::shown(self) != inset {
            self.refresh_conversation(cx);
        }
        let vault_sheet = self.vault_sheet_shown();
        self.overlay_open = self.sheet.is_some()
            || vault_sheet
            || self.account_menu
            || self.row_menu.is_some()
            || self.copy_menu.is_some()
            || self.phone.is_some()
            || self.inbox_panel.is_some()
            || self.tools.picker.is_some()
            || self.composer.is_open()
            || parts_on(cx);
        self.activity_drawn.set(None);
        self.asks.not_drawn();
        self.parts.root_spins.clear();
        self.parts.root_spins.seen();
        self.parts
            .native
            .set(!native_spin::covered(native_spin::Covers {
                sheet: self.sheet.is_some() || vault_sheet,
                menu: self.account_menu
                    || self.row_menu.is_some()
                    || self.copy_menu.is_some()
                    || self.phone.is_some(),
                composer_menu: self.tools.picker.is_some()
                    || self.composer.is_open()
                    || !self.slash_rows(cx).is_empty(),
                limit_card: self.limit_ring.card_open(),
                drop_hint: self.drop_preview,
                part_names: parts_on(cx),
                inbox: self.inbox_panel.is_some(),
            }));
        self.page_covered =
            crate::chat::page_panel::page_covered(crate::chat::page_panel::Covers {
                sheet: self.sheet.is_some() || vault_sheet,
                phone: self.phone.is_some(),
                inbox: self.inbox_panel.is_some(),
                parts: parts_on(cx),
            });
        let shown = self.lay_out_panels(window);
        let in_subagent = self.open_subagent.is_some();
        let takes_drops = crate::chat::composer::takes_drops(
            in_subagent,
            self.composer_control(cx).enabled && !self.attach_refused(),
            self.editing_here(),
        );
        let conversation = div()
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(self.parts.conversation(cx))
            .children(tasks::render(self, a, cx))
            .children(super::render_map::overlay(
                notchling_kit::render_map::Region::Conversation,
                super::render_map::Place::Bottom(12.0),
                a,
                cx,
            ))
            .part_at(
                if in_subagent {
                    "Subagent View"
                } else {
                    "Conversation"
                },
                Corner::Bottom,
                a,
                cx,
            );
        super::select::keep_only(self.page.is_open(), self.details_visible());
        let terminal_expanded =
            self.terminal.shown() && self.terminal.expanded && !self.page.is_open();
        let column = div()
            .id("chat-column")
            .group(drop::GROUP)
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .children(subagent::header(self, a, cx))
            .child(conversation)
            .children((!in_subagent).then(|| composer::render(self, a, window, cx)))
            .when(takes_drops, |column| {
                column.on_drop::<ExternalPaths>(cx.listener(
                    |this, paths: &ExternalPaths, w, cx| {
                        this.drop_paths(paths.paths(), w, cx);
                    },
                ))
            })
            .when(takes_drops || self.drop_preview, |column| {
                column.child(drop::hint(self.drop_preview, a))
            });
        Self::follow_panel_drags(div(), cx)
            .relative()
            .size_full()
            .flex()
            .fill(Ink::Window, a)
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.page.take_keys_back()))
            .on_action(cx.listener(|this, _: &CopyAction, window, cx| {
                if !this.copy_selection(window, cx) {
                    cx.propagate();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.capture_slash_key(event, window, cx)
            }))
            .child(self.keys.anchor())
            .children((!self.sidebar_hidden).then(|| self.parts.sidebar(shown.sidebar, a, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header::render(self, a, cx))
                    .child(page_panel::follows_edge(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .when(!terminal_expanded, |row| row.child(column))
                            .children(page_panel::render(self, a, window, cx))
                            .children(changes::render(self, a, window, cx))
                            .children(branches::render(self, a, window, cx))
                            .children(terminal::render(self, a, window, cx))
                            .children(
                                (!self.terminal.shown())
                                    .then(|| simulator::render(self, a, window, cx))
                                    .flatten(),
                            )
                            .children(
                                self.details_visible()
                                    .then(|| details_column(self, shown.details, a, cx)),
                            ),
                        cx,
                    )),
            )
            .child(self.parts.spins.clone())
            .children(self.panel_edges(shown, window, a, cx))
            .child(sidebar::toggle_button(self, a, cx))
            .child(sidebar::new_session_button(self, a, cx))
            .children(accounts::render_menu(self, a, cx))
            .children(row_menu::render(self, a, cx))
            .children(copy_menu::render(self, a, cx))
            .children(sheets::render(self, a, window, cx))
            .children(vault_cards::sheet(self, a, window, cx))
            .children(phone::render(self.phone.as_ref(), a, cx))
            .children(inbox::render(self.inbox_panel.as_ref(), cx))
            .child(resize_edges(window, TopBorder::InContent))
            .child(self.chrome.clone())
    }
}

fn details_column(view: &ChatView, width: f32, a: Appearance, cx: &mut Context<ChatView>) -> Div {
    div()
        .relative()
        .group(drop::OPEN_GROUP)
        .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, w, cx| {
            this.open_dropped(paths.paths(), w, cx);
        }))
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .child(view.parts.details(a, cx))
        .child(
            div()
                .min_h(px(sidebar::FOOTER_HEIGHT))
                .flex_shrink_0()
                .px(px(12.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .justify_end()
                .gap(px(SPACE[1]))
                .fill(Ink::Sidebar, a)
                .border_l(px(1.0))
                .border_color(hsla(Ink::Hairline.color(a)))
                .child(header::version_label(a, cx))
                .child(header::parts_toggle(a, cx))
                .window_region(a, cx)
                .part_at("Details Footer", Corner::TopLeading, a, cx),
        )
        .child(drop::open_hint(
            view.drop_open_preview && !view.page.is_open(),
            a,
        ))
}
