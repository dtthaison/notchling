use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use crate::chat::data::DataRoot;
use crate::chat::view::ChatView;
use crate::inbox::feed::InboxFeed;
use crate::inbox::model::InboxModel;

#[gpui::test]
fn closing_by_the_shortcut_names_the_app_to_go_back_to(cx: &mut TestAppContext) {
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::new(DataRoot::fixture(&fixture), window, cx)
        })
    });
    chat.update(window, |view, cx| {
        view.show_inbox_first(Some(42), cx);
        assert!(view.inbox_shown());
        assert_eq!(view.dismiss_inbox(cx), Some(42));
        assert!(!view.inbox_shown());
        view.show_inbox_first(Some(7), cx);
        view.toggle_inbox(cx);
        view.toggle_inbox(cx);
        assert_eq!(view.dismiss_inbox(cx), None, "opened by the bell since");
    });
}

fn chat_in_front(cx: &mut TestAppContext) -> (Entity<ChatView>, &mut VisualTestContext) {
    let cx = cx.add_empty_window();
    let chat = cx.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::new(DataRoot::fixture(&fixture), window, cx)
        })
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (chat, cx)
}

fn one_card() -> InboxModel {
    let mut model = InboxModel::default();
    let item = json!({
        "id": "a",
        "kind": "consent",
        "title": "A card",
        "detail": "",
        "source": {},
        "created_ms": 1,
        "expires_ms": null,
        "actions": [{"id": "deny", "label": "Deny", "primary": false}],
        "state": "open",
        "answer": null,
        "answered_by": null,
        "seen": false,
        "open": {"consent": "a"}
    });
    model.apply(&json!({"event": "inbox.changed", "data": {"item": item}}));
    model
}

fn selected(chat: &Entity<ChatView>, cx: &mut VisualTestContext) -> Option<String> {
    let panel = chat
        .read_with(cx, |view, _| view.inbox_panel.clone())
        .expect("an open Inbox");
    panel.read_with(cx, |panel, _| panel.selected().map(str::to_owned))
}

#[gpui::test]
fn an_agent_opening_an_inbox_that_is_open_selects_no_card(cx: &mut TestAppContext) {
    let (chat, cx) = chat_in_front(cx);
    chat.update(cx, |view, cx| {
        view.inbox = Arc::new(InboxFeed::fixed(one_card()));
        view.show_inbox_first(None, cx);
    });
    cx.run_until_parked();
    assert_eq!(selected(&chat, cx).as_deref(), Some("a"));
    chat.update(cx, |view, cx| view.show_inbox_asked(cx));
    cx.run_until_parked();
    assert_eq!(selected(&chat, cx), None);
}

#[gpui::test]
fn leaving_the_chat_window_forgets_the_app_to_go_back_to(cx: &mut TestAppContext) {
    let (chat, cx) = chat_in_front(cx);
    chat.update(cx, |view, cx| view.show_inbox_first(Some(42), cx));
    cx.run_until_parked();
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(chat.update(cx, |view, cx| view.dismiss_inbox(cx)), None);
}
