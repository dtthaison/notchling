use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, prelude::*, px, App, Context, DispatchPhase, Div, Entity, FileDropEvent, Stateful,
};
use notchling_kit::metric::{SIDE_PADDING, SPACE};

use super::sidebar::HEADER_ROW;
use super::ChatView;
use crate::inbox::feed::InboxFeed;
use crate::inbox::renders::{model, NOW_MS};
use crate::inbox::triage::Section;
use crate::inbox::view::InboxPanelView;
use crate::inbox::WIDTH;
use crate::mac::shell::AppInbox;

pub fn app_inbox(cx: &Context<ChatView>) -> Arc<InboxFeed> {
    cx.try_global::<AppInbox>()
        .map(|i| i.0.clone())
        .unwrap_or_else(|| Arc::new(InboxFeed::none()))
}

impl ChatView {
    pub(super) fn toggle_inbox(&mut self, cx: &mut Context<Self>) {
        if self.inbox_panel.take().is_none() {
            let feed = self.inbox.clone();
            let chat = cx.entity().downgrade();
            let close: Rc<dyn Fn(&mut gpui::App)> = Rc::new(move |cx| {
                chat.update(cx, |this, cx| this.close_inbox(cx)).ok();
            });
            self.inbox_panel = Some(cx.new(|cx| InboxPanelView::live(feed, close, cx)));
            self.inbox_return = None;
        }
        cx.notify();
    }

    pub fn inbox_shown(&self) -> bool {
        self.inbox_panel.is_some()
    }

    pub fn show_inbox_first(&mut self, from: Option<i32>, cx: &mut Context<Self>) {
        self.show_inbox(cx);
        self.inbox_return = from;
        if let Some(panel) = self.inbox_panel.clone() {
            panel.update(cx, |view, cx| view.focus_first(cx));
        }
    }

    pub fn show_inbox_asked(&mut self, cx: &mut Context<Self>) {
        self.show_inbox(cx);
        if let Some(panel) = self.inbox_panel.clone() {
            panel.update(cx, |view, cx| view.clear_selection(cx));
        }
    }

    pub fn dismiss_inbox(&mut self, cx: &mut Context<Self>) -> Option<i32> {
        self.close_inbox(cx);
        self.inbox_return.take()
    }

    pub fn show_inbox(&mut self, cx: &mut Context<Self>) {
        if self.inbox_panel.is_none() {
            self.toggle_inbox(cx);
        }
    }

    pub fn show_inbox_at(&mut self, id: &str, cx: &mut Context<Self>) {
        self.show_inbox(cx);
        if let Some(panel) = self.inbox_panel.clone() {
            panel.update(cx, |view, cx| view.focus_row(id, cx));
        }
    }

    fn close_inbox(&mut self, cx: &mut Context<Self>) {
        self.inbox_panel = None;
        cx.notify();
    }

    pub(super) fn inbox_tick(&mut self, cx: &mut Context<Self>) {
        let generation = self.inbox.generation();
        if generation != self.seen_inbox {
            self.seen_inbox = generation;
            self.access.changed();
            self.access_ask(cx);
            self.redraw_chrome(cx);
        }
    }

    pub(super) fn preview_inbox(&mut self, cx: &mut Context<Self>) {
        let feed = Arc::new(InboxFeed::fixed(model()));
        self.inbox = feed.clone();
        self.inbox_panel = Some(cx.new(|_| InboxPanelView::fixed(feed, NOW_MS, Section::Waiting)));
    }
}

pub fn drags_pass(cx: &App) -> bool {
    cx.has_active_drag()
}

pub fn click_away(passes: bool) -> Stateful<Div> {
    div()
        .id("inbox-click-away")
        .absolute()
        .size_full()
        .when(!passes, |layer| layer.occlude())
        .when(passes, |layer| layer.child(redraw_when_drag_leaves()))
}

fn redraw_when_drag_leaves() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|event: &FileDropEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && matches!(event, FileDropEvent::Exited) {
                    window.refresh();
                }
            })
        },
    )
    .absolute()
}

pub fn render(panel: Option<&Entity<InboxPanelView>>, cx: &mut Context<ChatView>) -> Option<Div> {
    let panel = panel?;
    let passes = drags_pass(cx);
    Some(
        div()
            .absolute()
            .size_full()
            .child(click_away(passes).on_click(cx.listener(|this, _, _, cx| this.close_inbox(cx))))
            .child(
                div()
                    .absolute()
                    .right(px(SIDE_PADDING))
                    .top(px(HEADER_ROW + SPACE[0]))
                    .bottom(px(SPACE[2]))
                    .w(px(WIDTH))
                    .flex()
                    .flex_col()
                    .justify_start()
                    .child(
                        div()
                            .when(!passes, |held| held.occlude())
                            .min_h(px(0.0))
                            .flex()
                            .flex_col()
                            .child(panel.clone()),
                    ),
            ),
    )
}

#[cfg(test)]
#[path = "inbox_drop_tests.rs"]
mod inbox_drop_tests;

#[cfg(test)]
#[path = "inbox_shortcut_tests.rs"]
mod inbox_shortcut_tests;
