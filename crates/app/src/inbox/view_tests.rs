use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{point, AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use super::change::ChangeOpen;
use super::consent_card::ALLOW_DELAY_MS;
use super::feed::InboxFeed;
use super::model::{ChangeRoute, InboxModel};
use super::triage::{change_busy, key_action, key_target, KeyAction, Section};
use super::view::InboxPanelView;

const NOW: i64 = 10_000_000;

fn raw(id: &str, state: &str, extra: Value) -> Value {
    let mut item = json!({
        "id": id,
        "kind": "consent",
        "title": format!("Title {id}"),
        "detail": "",
        "source": {},
        "created_ms": NOW - 60_000,
        "expires_ms": null,
        "actions": [
            {"id": "allow", "label": "Allow", "primary": true},
            {"id": "deny", "label": "Deny", "primary": false}
        ],
        "state": state,
        "answer": null,
        "answered_by": null,
        "seen": false,
        "open": {"consent": id}
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        item[key] = value;
    }
    item
}

fn model_of(items: Vec<Value>) -> InboxModel {
    let mut model = InboxModel::default();
    model.set_now(NOW);
    for item in items {
        model.apply(&json!({"event": "inbox.changed", "data": {"item": item}}));
    }
    model
}

fn open_on(id: &str) -> ChangeOpen {
    ChangeOpen {
        id: id.to_owned(),
        route: ChangeRoute::Consent(id.to_owned()),
    }
}

fn view_of(items: Vec<Value>) -> InboxPanelView {
    let feed = Arc::new(InboxFeed::fixed(model_of(items)));
    InboxPanelView::fixed(feed, NOW, Section::Waiting)
}

#[gpui::test]
fn the_shortcut_selects_the_first_card_that_needs_the_user(cx: &mut gpui::TestAppContext) {
    let items = vec![
        raw("w", "open", json!({})),
        raw(
            "b",
            "open",
            json!({"blocking": true, "waiting_since": NOW - 1000}),
        ),
    ];
    let feed = Arc::new(InboxFeed::fixed(model_of(items)));
    let view = cx.new(|_| InboxPanelView::fixed(feed, NOW, Section::Done));
    view.update(cx, |view, cx| {
        view.focus_first(cx);
        assert_eq!(view.focus.as_deref(), Some("b"));
    });
}

#[test]
fn an_error_clears_when_its_item_changes_even_if_nothing_polled() {
    let mut view = view_of(vec![raw("a", "open", json!({}))]);
    view.errors
        .record(&view.feed.snapshot(NOW), "a", "The Vault did not answer.");
    view.sync_errors();
    assert!(view.errors.of("a").is_some());
    view.feed = Arc::new(InboxFeed::fixed(model_of(vec![raw(
        "a",
        "answered",
        json!({"answer": "deny"}),
    )])));
    view.sync_errors();
    assert!(view.errors.of("a").is_none());
}

#[test]
fn a_closed_row_or_one_on_another_tab_is_not_a_key_target() {
    let model = model_of(vec![
        raw(
            "blocked",
            "open",
            json!({"blocking": true, "waiting_since": 1}),
        ),
        raw("waits", "open", json!({})),
        raw("done", "answered", json!({"answer": "allow"})),
    ]);
    let triage = model.triage();
    let target = |tab, id| key_target(&triage, tab, id).map(|row| row.id.clone());
    assert_eq!(
        target(Section::Waiting, "blocked"),
        Some("blocked".to_owned())
    );
    assert_eq!(target(Section::Waiting, "waits"), Some("waits".to_owned()));
    assert_eq!(target(Section::Done, "waits"), None);
    assert_eq!(target(Section::Done, "done"), None);
    assert_eq!(target(Section::Waiting, "missing"), None);
}

#[test]
fn keys_do_nothing_while_a_field_has_focus_and_escape_only_cancels_the_note() {
    assert_eq!(key_action("d", true, false, true), KeyAction::Deny);
    assert_eq!(key_action("d", true, false, false), KeyAction::None);
    assert_eq!(key_action("enter", false, false, false), KeyAction::None);
    assert_eq!(key_action("enter", false, false, true), KeyAction::Open);
    assert_eq!(key_action("down", false, false, true), KeyAction::Step(1));
    assert_eq!(key_action("up", false, false, true), KeyAction::Step(-1));
    assert_eq!(
        key_action("escape", false, true, false),
        KeyAction::CancelNote
    );
    assert_eq!(key_action("d", true, true, true), KeyAction::None);
    assert_eq!(key_action("enter", false, true, true), KeyAction::None);
    assert_eq!(key_action("escape", false, false, true), KeyAction::None);
}

#[test]
fn changing_tab_clears_the_focus() {
    let mut view = view_of(vec![raw("waits", "open", json!({}))]);
    view.focus = Some("waits".to_owned());
    view.select_tab(Section::Done);
    assert_eq!(view.focus, None);
    assert_eq!(view.tab, Section::Done);
}

#[test]
fn escape_cancels_the_note_and_tells_chat_it_was_taken_once() {
    let mut view = view_of(vec![raw("a", "open", json!({}))]);
    assert!(!view.cancel_note());
    assert!(!view.took_escape());
    view.change = Some(open_on("a"));
    assert!(view.cancel_note());
    assert!(view.took_escape());
    assert!(!view.took_escape());
}

#[test]
fn send_is_busy_while_allow_or_deny_is_in_flight() {
    let route = ChangeRoute::Consent("c1".to_owned());
    let mut busy = HashSet::new();
    assert!(!change_busy(&busy, "consent:c1:1", &route));
    busy.insert("c1".to_owned());
    assert!(change_busy(&busy, "consent:c1:1", &route));
    let approval = ChangeRoute::Approval("t1".to_owned());
    assert!(!change_busy(&busy, "approval:t1", &approval));
    busy.insert("approval:t1".to_owned());
    assert!(change_busy(&busy, "approval:t1", &approval));
}

#[test]
fn the_note_editor_goes_when_its_row_is_no_longer_open() {
    let mut view = view_of(vec![raw("a", "answered", json!({"answer": "deny"}))]);
    view.change = Some(open_on("a"));
    view.drop_stale_change();
    assert!(!view.change.is_some());
    let mut open = view_of(vec![raw(
        "a",
        "open",
        json!({"alert_actions": ["deny", "change"]}),
    )]);
    open.change = Some(open_on("a"));
    open.drop_stale_change();
    assert!(open.change.is_some());
}

#[test]
fn changing_tab_closes_a_note_whose_row_is_no_longer_shown_but_keeps_a_blocking_one() {
    let mut view = view_of(vec![
        raw("waits", "open", json!({})),
        raw(
            "blocked",
            "open",
            json!({"blocking": true, "waiting_since": 1}),
        ),
    ]);
    view.change = Some(open_on("waits"));
    view.select_tab(Section::Done);
    assert!(view.change.is_none());
    view.change = Some(open_on("blocked"));
    view.select_tab(Section::Waiting);
    assert!(view.change.is_some());
    view.change = Some(open_on("waits"));
    view.select_tab(Section::Waiting);
    assert!(view.change.is_some());
}

#[test]
fn the_key_hint_is_short_enough_for_one_line_at_the_popover_width() {
    let chars = notchling_locale::inbox::keys_hint().chars().count();
    assert!(chars <= 58, "{chars} characters");
}

#[test]
fn a_tab_is_revealed_at_its_place_in_the_row_and_blocking_falls_back_to_the_first() {
    let places: Vec<usize> = Section::TABS.iter().map(|s| s.tab_index()).collect();
    assert_eq!(places, vec![0, 1, 2, 3, 4]);
    assert_eq!(Section::Blocking.tab_index(), 0);
}

#[test]
fn choosing_a_tab_or_focusing_a_row_in_another_one_reveals_that_tab_in_the_row() {
    let mut view = view_of(vec![raw("waits", "open", json!({}))]);
    assert_eq!(view.tab_reveal.map(|r| r.index), Some(view.tab.tab_index()));
    view.select_tab(Section::Info);
    assert_eq!(view.tab_reveal.map(|r| r.index), Some(3));
    view.tab_reveal = None;
    view.select_tab(Section::Done);
    assert_eq!(view.tab_reveal.map(|r| r.index), Some(4));
}

fn card(id: &str) -> Value {
    raw(
        id,
        "open",
        json!({"alert_actions": ["deny", "open", "change"]}),
    )
}

fn panel(
    items: Vec<Value>,
    cx: &mut TestAppContext,
) -> (Entity<InboxPanelView>, &mut VisualTestContext) {
    let feed = Arc::new(InboxFeed::fixed(model_of(items)));
    let (view, cx) =
        cx.add_window_view(|_, cx| InboxPanelView::live(feed, Rc::new(|_: &mut gpui::App| {}), cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    view.update(cx, |view, cx| view.focus_first(cx));
    cx.run_until_parked();
    (view, cx)
}

fn pass(cx: &mut VisualTestContext, ms: i64) {
    cx.executor()
        .advance_clock(Duration::from_millis(ms.unsigned_abs()));
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

fn acted(view: &Entity<InboxPanelView>, cx: &mut VisualTestContext, id: &str) -> bool {
    view.update(cx, |view, _| view.errors.of(id).is_some())
}

#[gpui::test]
fn a_key_does_nothing_until_the_card_has_been_up_as_long_as_allow_waits(cx: &mut TestAppContext) {
    let (view, cx) = panel(vec![card("a")], cx);
    press(cx, "cmd-d");
    assert!(!acted(&view, cx, "a"), "denied as it appeared");
    pass(cx, ALLOW_DELAY_MS - 100);
    press(cx, "cmd-d");
    assert!(!acted(&view, cx, "a"), "denied before the wait was over");
    pass(cx, 100);
    press(cx, "cmd-d");
    assert!(acted(&view, cx, "a"));
}

#[gpui::test]
fn return_waits_as_long_before_it_opens_a_card(cx: &mut TestAppContext) {
    let mut item = card("a");
    item["open"] = json!({"machines": "m1"});
    let (view, cx) = panel(vec![item], cx);
    press(cx, "enter");
    assert!(!acted(&view, cx, "a"), "opened as it appeared");
    pass(cx, ALLOW_DELAY_MS);
    press(cx, "enter");
    assert!(acted(&view, cx, "a"));
}

#[gpui::test]
fn the_wait_starts_again_when_the_window_comes_to_the_front(cx: &mut TestAppContext) {
    let (view, cx) = panel(vec![card("a")], cx);
    pass(cx, ALLOW_DELAY_MS * 3);
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    press(cx, "cmd-d");
    assert!(!acted(&view, cx, "a"), "denied as the window came back");
    pass(cx, ALLOW_DELAY_MS);
    press(cx, "cmd-d");
    assert!(acted(&view, cx, "a"));
}

#[gpui::test]
fn return_in_the_note_field_waits_before_it_sends(cx: &mut TestAppContext) {
    let (view, cx) = panel(vec![card("a")], cx);
    view.update_in(cx, |view, window, cx| {
        let route = ChangeRoute::Consent("a".to_owned());
        view.open_change("a".to_owned(), route, window, cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        let editor = view.editor.as_ref().expect("a note field").editor.clone();
        editor.update(cx, |editor, cx| editor.set_text("not that file", cx));
    });
    cx.run_until_parked();
    press(cx, "enter");
    assert!(!acted(&view, cx, "a"), "sent as the card appeared");
    pass(cx, ALLOW_DELAY_MS);
    press(cx, "enter");
    assert!(acted(&view, cx, "a"));
}

#[gpui::test]
fn a_card_below_the_fold_waits_from_when_it_is_scrolled_to(cx: &mut TestAppContext) {
    let items: Vec<Value> = (0..40).map(|n| card(&format!("c{n:02}"))).collect();
    let (view, cx) = panel(items, cx);
    pass(cx, ALLOW_DELAY_MS * 3);
    press(cx, "up");
    let last = view.update(cx, |view, _| view.focus.clone().expect("a selection"));
    press(cx, "cmd-d");
    assert!(!acted(&view, cx, &last), "denied as it scrolled in");
    pass(cx, ALLOW_DELAY_MS);
    press(cx, "cmd-d");
    assert!(acted(&view, cx, &last));
}

#[gpui::test]
fn return_in_a_note_field_on_screen_sends_though_most_of_its_card_is_not(cx: &mut TestAppContext) {
    let items: Vec<Value> = (0..40).map(|n| card(&format!("c{n:02}"))).collect();
    let (view, cx) = panel(items, cx);
    let id = view.update(cx, |view, _| view.focus.clone().expect("a selection"));
    view.update_in(cx, |view, window, cx| {
        let route = ChangeRoute::Consent(id.clone());
        view.open_change(id.clone(), route, window, cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        let editor = view.editor.as_ref().expect("a note field").editor.clone();
        editor.update(cx, |editor, cx| editor.set_text("not that file", cx));
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        let card = view.scroll.bounds_for_item(1).expect("the first card");
        let hidden = card.top() + card.size.height * 0.52 - view.scroll.bounds().top();
        let offset = view.scroll.offset();
        view.scroll.set_offset(point(offset.x, offset.y - hidden));
        cx.notify();
    });
    cx.run_until_parked();
    pass(cx, ALLOW_DELAY_MS);
    press(cx, "enter");
    assert!(acted(&view, cx, &id));
}

fn row_height(kind: &str, detail: &str, cx: &mut TestAppContext) -> gpui::Pixels {
    let mut item = raw("a", "open", json!({}));
    item["kind"] = json!(kind);
    item["detail"] = json!(detail);
    item["open"] = Value::Null;
    let (view, cx) = panel(vec![item], cx);
    view.update(cx, |view, _| {
        view.scroll
            .bounds_for_item(1)
            .expect("the first card")
            .size
            .height
    })
}

fn long_detail() -> String {
    "Could not wake the session: the folder is gone and nothing can start there. ".repeat(4)
}

#[gpui::test]
fn an_unsent_messages_card_shows_its_whole_detail(cx: &mut TestAppContext) {
    let short = row_height("outbox_unsent", "Short.", cx);
    let long = row_height("outbox_unsent", &long_detail(), cx);
    assert!(long > short + gpui::px(20.0), "{short:?} {long:?}");
}

#[gpui::test]
fn a_card_of_another_kind_keeps_its_detail_to_one_line(cx: &mut TestAppContext) {
    let short = row_height("notice", "Short.", cx);
    let long = row_height("notice", &long_detail(), cx);
    assert_eq!(short, long);
}
