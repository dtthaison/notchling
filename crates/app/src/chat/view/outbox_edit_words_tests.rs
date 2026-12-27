use gpui::TestAppContext;
use notchling_engine::outbox::{BEING_SENT, BUSY, DELIVERED, IN_QUEUE, NO_MESSAGE};
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use serde_json::json;

use super::*;
use crate::acting::ops;
use crate::chat::outbox::Button;

const STARTED: &str = "It has already started.";

fn seed_rows(chat: &mut Chat, rows: &[usize]) {
    let ids: Vec<String> = rows.iter().map(|at| chat.row(*at)).collect();
    let rows = rows.to_vec();
    chat.act(|view, _| {
        let seeded: Vec<_> = ids
            .iter()
            .zip(&rows)
            .map(|(id, at)| {
                let agent = &view
                    .sessions
                    .iter()
                    .find(|s| s.agent.id == *id)
                    .unwrap()
                    .agent;
                json!({
                    "id": format!("q{at}"), "session": agent.outbox_key(), "tool": "claude",
                    "kind": "prompt", "text": "queued words", "state": "queued", "position": 1,
                    "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
                })
            })
            .collect();
        view.source.seed_outbox(&seeded);
    });
}

fn refuse(chat: &mut Chat, op: &'static str, message: &str, reason: Option<&str>) {
    let mut error = ApiError::new(ErrorCode::Failed, message);
    if let Some(reason) = reason {
        error = error.with_data(json!({ "reason": reason }));
    }
    chat.refusals.lock().unwrap().push((op, error));
}

fn half_typed(chat: &mut Chat, text: &str) {
    chat.act(|view, cx| {
        let id = view.selected.clone().unwrap();
        view.put_draft(&id, String::new(), cx);
    });
    chat.type_more(text);
    chat.window.run_until_parked();
}

fn edit(chat: &mut Chat, at: usize) {
    chat.act(|view, cx| view.outbox_press(&format!("q{at}"), Button::Edit, cx));
}

fn renew(chat: &mut Chat) {
    chat.act(|view, cx| {
        view.tools.hold_sent_ms = 0;
        view.outbox_clock(cx);
    });
    chat.window.run_until_parked();
}

fn draft(chat: &mut Chat, at: usize) -> String {
    let id = chat.row(at);
    chat.act(|view, _| view.tools.draft(&id).to_owned())
}

fn editing(chat: &mut Chat) -> bool {
    chat.act(|view, _| view.tools.editing.is_some())
}

fn opened(cx: &mut TestAppContext, before: &str) -> Chat {
    let mut chat = open(cx);
    seed_rows(&mut chat, &[0]);
    half_typed(&mut chat, before);
    chat
}

#[gpui::test]
fn a_refused_renewal_after_a_chat_switch_keeps_each_chats_own_text(cx: &mut TestAppContext) {
    for (message, reason) in [(NO_MESSAGE, None), (STARTED, Some("started"))] {
        for (before, typed, back) in [
            ("abc", " and more", "queued words and more\n\nabc"),
            ("abc", "", "abc"),
            ("", " and more", "queued words and more"),
            ("", "", ""),
        ] {
            let mut chat = opened(cx, before);
            edit(&mut chat, 0);
            chat.window.run_until_parked();
            chat.type_more(typed);
            chat.window.run_until_parked();
            chat.go(1);
            half_typed(&mut chat, "bbb");
            refuse(&mut chat, ops::OUTBOX_HOLD, message, reason);
            renew(&mut chat);
            assert!(!editing(&mut chat), "{message} {typed:?}");
            assert_eq!(draft(&mut chat, 0), back, "{message} {before:?} {typed:?}");
            assert_eq!(draft(&mut chat, 1), "bbb", "{message} {typed:?}");
            assert_eq!(chat.box_text(), "bbb", "{message} {typed:?}");
            chat.go(0);
            assert_eq!(chat.box_text(), back, "{message} {typed:?}");
        }
    }
}

#[gpui::test]
fn a_hold_refused_because_the_message_is_gone_puts_the_earlier_draft_back(cx: &mut TestAppContext) {
    for (message, reason) in [
        (STARTED, Some("started")),
        (NO_MESSAGE, None),
        (IN_QUEUE, None),
        (DELIVERED, None),
    ] {
        let mut chat = opened(cx, "abc");
        refuse(&mut chat, ops::OUTBOX_HOLD, message, reason);
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        assert!(!editing(&mut chat), "{message}");
        assert_eq!(chat.box_text(), "abc", "{message}");
    }
}

#[gpui::test]
fn a_hold_refused_after_typing_keeps_the_edit_text_and_the_earlier_draft(cx: &mut TestAppContext) {
    for (message, reason) in [(STARTED, Some("started")), (NO_MESSAGE, None)] {
        let mut chat = opened(cx, "abc");
        refuse(&mut chat, ops::OUTBOX_HOLD, message, reason);
        edit(&mut chat, 0);
        chat.act(|view, cx| {
            view.tools
                .editor
                .update(cx, |editor, cx| editor.insert(" and more", cx))
        });
        chat.window.run_until_parked();
        assert!(!editing(&mut chat), "{message}");
        assert_eq!(chat.box_text(), "queued words and more\n\nabc", "{message}");
    }
}

#[gpui::test]
fn a_save_refused_because_the_message_is_gone_keeps_every_word(cx: &mut TestAppContext) {
    for (message, reason) in [(STARTED, Some("started")), (DELIVERED, None)] {
        for (typed, back) in [("", "abc"), (" and more", "queued words and more\n\nabc")] {
            let mut chat = opened(cx, "abc");
            edit(&mut chat, 0);
            chat.window.run_until_parked();
            chat.type_more(typed);
            refuse(&mut chat, ops::OUTBOX_EDIT, message, reason);
            chat.act(|view, cx| view.send_text(cx));
            chat.window.run_until_parked();
            assert!(!editing(&mut chat), "{message} {typed:?}");
            assert_eq!(chat.box_text(), back, "{message} {typed:?}");
        }
    }
}

#[gpui::test]
fn a_save_refused_after_a_chat_switch_leaves_the_other_chats_box(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    refuse(&mut chat, ops::OUTBOX_EDIT, DELIVERED, None);
    chat.act(|view, cx| view.send_text(cx));
    chat.go(1);
    half_typed(&mut chat, "bbb");
    assert_eq!(chat.box_text(), "bbb");
    assert_eq!(draft(&mut chat, 0), "queued words and more\n\nabc");
    assert_eq!(draft(&mut chat, 1), "bbb");
}

#[gpui::test]
fn words_typed_while_a_refused_save_was_on_its_way_stay(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" first");
    refuse(&mut chat, ops::OUTBOX_EDIT, DELIVERED, None);
    chat.act(|view, cx| {
        view.send_text(cx);
        view.tools
            .editor
            .update(cx, |editor, cx| editor.insert(" then", cx));
    });
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "queued words first then\n\nabc");
}

#[gpui::test]
fn a_refused_renewal_leaves_a_save_on_its_way_to_answer(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    chat.window.run_until_parked();
    refuse(&mut chat, ops::OUTBOX_HOLD, STARTED, Some("started"));
    chat.act(|view, cx| {
        view.tools.hold_sent_ms = 0;
        view.outbox_clock(cx);
        view.send_text(cx);
    });
    chat.window.run_until_parked();
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn a_message_that_leaves_the_list_keeps_every_word(cx: &mut TestAppContext) {
    for (typed, back) in [("", "abc"), (" and more", "queued words and more\n\nabc")] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(typed);
        chat.window.run_until_parked();
        chat.act(|view, cx| {
            view.source.seed_outbox(&[]);
            let agent = view.selected_session().unwrap().agent.clone();
            view.leave_lost_edit(&agent, cx);
        });
        chat.window.run_until_parked();
        assert!(!editing(&mut chat), "{typed:?}");
        assert_eq!(chat.box_text(), back, "{typed:?}");
    }
}

#[gpui::test]
fn a_message_being_sent_is_not_called_already_sent(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    refuse(&mut chat, ops::OUTBOX_HOLD, BEING_SENT, None);
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(chat.error().as_deref(), Some(BEING_SENT));

    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    refuse(&mut chat, ops::OUTBOX_EDIT, BEING_SENT, None);
    chat.act(|view, cx| view.send_text(cx));
    chat.window.run_until_parked();
    assert!(editing(&mut chat));
    assert_eq!(chat.box_text(), "queued words and more");
    assert_eq!(chat.error().as_deref(), Some(BEING_SENT));
    assert_ne!(
        chat.error().as_deref(),
        Some(t::chat::outbox_already_sent())
    );
}

#[gpui::test]
fn a_busy_hold_leaves_the_earlier_draft_alone(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    refuse(&mut chat, ops::OUTBOX_HOLD, BUSY, None);
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn editing_in_another_chat_gives_the_first_chat_its_words_back(cx: &mut TestAppContext) {
    for (typed, back) in [("", "abc"), (" and more", "queued words and more\n\nabc")] {
        let mut chat = open(cx);
        seed_rows(&mut chat, &[0, 1]);
        half_typed(&mut chat, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(typed);
        chat.window.run_until_parked();
        chat.go(1);
        half_typed(&mut chat, "bbb");
        edit(&mut chat, 1);
        chat.window.run_until_parked();
        assert_eq!(draft(&mut chat, 0), back, "{typed:?}");
        assert_eq!(chat.box_text(), "queued words", "{typed:?}");
        chat.act(|view, cx| view.cancel_edit(cx));
        assert_eq!(chat.box_text(), "bbb", "{typed:?}");
    }
}
