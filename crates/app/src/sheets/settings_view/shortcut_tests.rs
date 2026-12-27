use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::acting::Acting;
use crate::actions::Actions;
use crate::search::shortcut::{INBOX_DEFAULT, SEARCH_DEFAULT};
use crate::sheets::agents::Page;
use crate::sheets::view::Acts;

fn settings(cx: &mut TestAppContext) -> Entity<SettingsView> {
    let acts = Acts {
        actions: Arc::new(Actions::fixed(Acting::Off)),
        sessions: None,
    };
    cx.new(|_| SettingsView::new(None, acts))
}

fn front_window(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let cx = cx.add_empty_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn record(view: &Entity<SettingsView>, slot: Slot, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.toggle_recording(slot, window, cx));
    });
}

fn taken(cx: &mut VisualTestContext, key: Shortcut) -> bool {
    cx.update(|_, cx| take_hot_key(cx, key))
}

#[gpui::test]
fn a_global_key_pressed_while_recording_is_recorded_and_ends_it(cx: &mut TestAppContext) {
    let view = settings(cx);
    let cx = front_window(cx);
    assert!(!taken(cx, INBOX_DEFAULT));
    record(&view, Slot::Search, cx);
    assert!(taken(cx, INBOX_DEFAULT));
    view.update(cx, |view, _| {
        assert!(view.shortcut.recording.is_none());
        let said = view
            .shortcut
            .note
            .as_ref()
            .map(|(slot, _, bad)| (*slot, *bad));
        assert_eq!(said, Some((Slot::Search, true)), "refused with its reason");
    });
    assert!(!taken(cx, INBOX_DEFAULT));
}

#[gpui::test]
fn a_recording_that_was_stopped_leaves_the_global_keys_their_job(cx: &mut TestAppContext) {
    let view = settings(cx);
    let cx = front_window(cx);
    record(&view, Slot::Inbox, cx);
    record(&view, Slot::Inbox, cx);
    assert!(!taken(cx, SEARCH_DEFAULT));
    record(&view, Slot::Inbox, cx);
    drop(view);
    cx.run_until_parked();
    assert!(!taken(cx, SEARCH_DEFAULT));
}

#[gpui::test]
fn a_recording_ends_when_its_window_is_no_longer_in_front(cx: &mut TestAppContext) {
    let view = settings(cx);
    let cx = front_window(cx);
    record(&view, Slot::Search, cx);
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!taken(cx, INBOX_DEFAULT), "the key opens the Inbox");
    view.update(cx, |view, _| assert!(view.shortcut.recording.is_none()));
}

#[gpui::test]
fn a_recording_ends_when_settings_shows_another_page(cx: &mut TestAppContext) {
    let view = settings(cx);
    let cx = front_window(cx);
    record(&view, Slot::Search, cx);
    view.update(cx, |view, cx| view.open_at("limitMode", cx));
    view.update(cx, |view, _| assert_ne!(view.page, Page::General));
    assert!(!taken(cx, INBOX_DEFAULT), "the key opens the Inbox");
    view.update(cx, |view, _| assert!(view.shortcut.recording.is_none()));
}
