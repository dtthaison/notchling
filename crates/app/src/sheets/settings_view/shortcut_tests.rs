use std::sync::Arc;

use gpui::TestAppContext;

use super::*;
use crate::acting::Acting;
use crate::actions::Actions;
use crate::search::shortcut::{INBOX_DEFAULT, SEARCH_DEFAULT};
use crate::sheets::view::Acts;

fn settings(cx: &mut TestAppContext) -> gpui::Entity<SettingsView> {
    let acts = Acts {
        actions: Arc::new(Actions::fixed(Acting::Off)),
        sessions: None,
    };
    cx.new(|_| SettingsView::new(None, acts))
}

#[gpui::test]
fn a_global_key_pressed_while_recording_is_recorded_and_ends_it(cx: &mut TestAppContext) {
    let view = settings(cx);
    assert!(!cx.update(|cx| take_hot_key(cx, INBOX_DEFAULT)));
    view.update(cx, |view, cx| view.toggle_recording(Slot::Search, cx));
    assert!(cx.update(|cx| take_hot_key(cx, INBOX_DEFAULT)));
    view.update(cx, |view, _| {
        assert!(view.shortcut.recording.is_none());
        let said = view
            .shortcut
            .note
            .as_ref()
            .map(|(slot, _, bad)| (*slot, *bad));
        assert_eq!(said, Some((Slot::Search, true)), "refused with its reason");
    });
    assert!(!cx.update(|cx| take_hot_key(cx, INBOX_DEFAULT)));
}

#[gpui::test]
fn a_recording_that_was_stopped_leaves_the_global_keys_their_job(cx: &mut TestAppContext) {
    let view = settings(cx);
    view.update(cx, |view, cx| {
        view.toggle_recording(Slot::Inbox, cx);
        view.toggle_recording(Slot::Inbox, cx);
    });
    assert!(!cx.update(|cx| take_hot_key(cx, SEARCH_DEFAULT)));
    view.update(cx, |view, cx| view.toggle_recording(Slot::Inbox, cx));
    drop(view);
    cx.run_until_parked();
    assert!(!cx.update(|cx| take_hot_key(cx, SEARCH_DEFAULT)));
}
