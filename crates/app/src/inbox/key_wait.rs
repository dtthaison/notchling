use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{canvas, prelude::*, px, App, Bounds, Canvas, Context, Pixels, Subscription, Window};

use super::consent_card::ALLOW_DELAY_MS;
use super::view::InboxPanelView;

pub(super) fn note_key(row: &str) -> String {
    format!("note:{row}")
}

#[derive(Default)]
struct Seen {
    before: HashMap<String, Instant>,
    since: HashMap<String, Instant>,
}

#[derive(Default)]
pub(super) struct KeyWait {
    seen: Rc<RefCell<Seen>>,
    activation: Option<Subscription>,
}

impl KeyWait {
    fn restart(&self) {
        *self.seen.borrow_mut() = Seen::default();
    }

    fn next_frame(&self) {
        let mut seen = self.seen.borrow_mut();
        seen.before = std::mem::take(&mut seen.since);
    }

    fn over(&self, id: &str, now: Instant) -> bool {
        let wait = Duration::from_millis(ALLOW_DELAY_MS.unsigned_abs());
        self.seen
            .borrow()
            .since
            .get(id)
            .is_some_and(|since| now.saturating_duration_since(*since) >= wait)
    }

    pub fn watch(&self, id: &str) -> Canvas<()> {
        let (seen, id) = (self.seen.clone(), id.to_owned());
        canvas(
            move |area, window, cx| {
                if !window.is_window_active() || !on_screen(area, window.content_mask().bounds) {
                    return;
                }
                let mut seen = seen.borrow_mut();
                let now = cx.background_executor().now();
                let since = seen.before.get(&id).copied().unwrap_or(now);
                seen.since.insert(id, since);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

fn on_screen(area: Bounds<Pixels>, clip: Bounds<Pixels>) -> bool {
    let shown = area.intersect(&clip).size.height;
    shown > px(0.0) && shown * 2.0 >= area.size.height.min(clip.size.height)
}

impl InboxPanelView {
    pub(super) fn start_key_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.activation.is_none() {
            self.keys.activation = Some(cx.observe_window_activation(window, |view, _, cx| {
                view.keys.restart();
                cx.notify();
            }));
        }
        self.keys.next_frame();
    }

    pub(super) fn keys_may_act_on(&self, id: Option<&str>, cx: &App) -> bool {
        id.is_some_and(|id| self.keys.over(id, cx.background_executor().now()))
    }

    pub(super) fn submit_change(&mut self, cx: &mut Context<Self>) {
        let field = self.change.as_ref().map(|open| note_key(&open.id));
        if self.keys_may_act_on(field.as_deref(), cx) {
            self.send_change(cx);
        }
    }

    #[cfg(test)]
    pub fn selected(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.focus = None;
        cx.notify();
    }
}
