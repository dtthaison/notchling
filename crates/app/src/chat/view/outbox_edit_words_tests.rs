use gpui::TestAppContext;
use notchling_engine::outbox::{BEING_SENT, BUSY, CHANGED, DELIVERED, IN_QUEUE, NO_MESSAGE};
use notchling_kit::text_edit::TextEdit;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use serde_json::json;

use super::*;
use crate::acting::ops;
use crate::chat::outbox::Button;

const STARTED: &str = "It has already started.";

pub(super) fn seed(chat: &mut Chat, rows: &[(&str, usize, &str)]) {
    let rows: Vec<(String, String, String)> = rows
        .iter()
        .map(|(id, at, text)| ((*id).to_owned(), chat.row(*at), (*text).to_owned()))
        .collect();
    chat.act(|view, _| {
        let seeded: Vec<_> = rows
            .iter()
            .map(|(id, chat_row, text)| {
                let agent = &view
                    .sessions
                    .iter()
                    .find(|s| s.agent.id == *chat_row)
                    .unwrap()
                    .agent;
                json!({
                    "id": id, "session": agent.outbox_key(), "tool": "claude",
                    "kind": "prompt", "text": text, "state": "queued", "position": 1,
                    "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
                })
            })
            .collect();
        view.source.seed_outbox(&seeded);
    });
}

fn seed_rows(chat: &mut Chat, rows: &[usize]) {
    let ids: Vec<String> = rows.iter().map(|at| format!("q{at}")).collect();
    let rows: Vec<_> = ids
        .iter()
        .zip(rows)
        .map(|(id, at)| (id.as_str(), *at, "queued words"))
        .collect();
    seed(chat, &rows);
}

fn refuse(chat: &mut Chat, op: &'static str, message: &str, reason: Option<&str>) {
    let mut error = ApiError::new(ErrorCode::Failed, message);
    if let Some(reason) = reason {
        error = error.with_data(json!({ "reason": reason }));
    }
    chat.refusals.lock().unwrap().push((op, error));
}

pub(super) fn half_typed(chat: &mut Chat, text: &str) {
    chat.act(|view, cx| {
        let id = view.selected.clone().unwrap();
        view.put_draft(&id, String::new(), cx);
    });
    chat.type_more(text);
    chat.window.run_until_parked();
}

pub(super) fn edit(chat: &mut Chat, at: usize) {
    chat.act(|view, cx| view.outbox_press(&format!("q{at}"), Button::Edit, "", cx));
}

pub(super) const RENAMED: &str = "renamed";

pub(super) fn rename(chat: &mut Chat) {
    let old = chat.row(0);
    chat.act(|view, cx| {
        for session in view.sessions.iter_mut().filter(|s| s.agent.id == old) {
            session.agent.id = RENAMED.to_owned();
        }
        view.rekey_draft(&old, RENAMED, cx);
        if view.selected.as_deref() == Some(old.as_str()) {
            view.selected = Some(RENAMED.to_owned());
        }
        view.show_draft(cx);
    });
    chat.rows[0] = RENAMED.to_owned();
}

pub(super) fn hold_the_list(chat: &mut Chat) {
    chat.act(|view, _| view.loader = None);
}

fn renew(chat: &mut Chat) {
    chat.act(|view, cx| {
        view.tools.hold_sent_ms = 0;
        view.outbox_clock(cx);
    });
    chat.window.run_until_parked();
}

pub(super) fn draft(chat: &mut Chat, at: usize) -> String {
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
fn words_typed_while_a_save_was_on_its_way_stay(cx: &mut TestAppContext) {
    for (refusal, then, back) in [
        (
            Some(DELIVERED),
            Some(" then"),
            "queued words first then\n\nabc",
        ),
        (None, Some(" then"), "then\n\nabc"),
        (None, Some("er"), "queued words firster\n\nabc"),
        (None, Some(""), "abc"),
        (None, None, "abc"),
    ] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" first");
        if let Some(message) = refusal {
            refuse(&mut chat, ops::OUTBOX_EDIT, message, None);
        }
        chat.act(|view, cx| {
            view.send_text(cx);
            view.tools.editor.update(cx, |editor, cx| match then {
                Some(then) => editor.insert(then, cx),
                None => editor.set_edit(TextEdit::new(""), cx),
            });
        });
        chat.window.run_until_parked();
        assert!(!editing(&mut chat), "{refusal:?} {then:?}");
        assert_eq!(chat.box_text(), back, "{refusal:?} {then:?}");
    }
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
            let agent = view.selected_session().unwrap().agent.clone();
            let gone = json!({"id": "q0", "session": agent.outbox_key(), "why": "removed"});
            view.source.take_event("outbox.removed", gone);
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

#[gpui::test]
fn a_second_edit_in_the_same_chat_keeps_the_first_edits_words(cx: &mut TestAppContext) {
    for (typed, back) in [("", "abc"), (" and more", "queued words and more\n\nabc")] {
        let mut chat = open(cx);
        seed(
            &mut chat,
            &[("q0", 0, "queued words"), ("q2", 0, "second words")],
        );
        half_typed(&mut chat, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(typed);
        edit(&mut chat, 2);
        chat.window.run_until_parked();
        assert_eq!(chat.box_text(), "second words", "{typed:?}");
        chat.act(|view, cx| view.cancel_edit(cx));
        assert_eq!(chat.box_text(), back, "{typed:?}");
    }
}

#[gpui::test]
fn edit_pressed_again_on_the_open_message_keeps_the_typed_text(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "queued words and more");
    chat.act(|view, cx| view.cancel_edit(cx));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn another_edit_waits_for_a_save_on_its_way(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    seed_rows(&mut chat, &[0, 1]);
    chat.go(1);
    half_typed(&mut chat, "bbb");
    chat.go(0);
    half_typed(&mut chat, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    chat.act(|view, cx| view.send_text(cx));
    chat.go(1);
    edit(&mut chat, 1);
    assert_eq!(chat.box_text(), "bbb");
    assert_eq!(draft(&mut chat, 0), "queued words and more");
    assert_eq!(
        chat.note(),
        Some((chat.row(1), t::chat::session_action_busy()))
    );
    chat.window.run_until_parked();
    assert_eq!(draft(&mut chat, 0), "abc");
    assert_eq!(chat.box_text(), "bbb");
    assert!(!editing(&mut chat));
}

#[gpui::test]
fn edit_on_another_message_of_the_chat_being_saved_says_to_wait(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    seed(
        &mut chat,
        &[("q0", 0, "queued words"), ("q2", 0, "second words")],
    );
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" and more");
    chat.act(|view, cx| view.send_text(cx));
    edit(&mut chat, 2);
    assert_eq!(chat.box_text(), "queued words and more");
    assert_eq!(
        chat.note(),
        Some((chat.row(0), t::chat::session_action_busy()))
    );
}

#[gpui::test]
fn a_chat_renamed_while_a_save_is_on_its_way_keeps_its_edit(cx: &mut TestAppContext) {
    for (refusal, cancels, back) in [
        (None, false, "abc"),
        (Some(BUSY), false, "queued words first"),
        (Some(BUSY), true, "queued words first\n\nabc"),
    ] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" first");
        if let Some(message) = refusal {
            refuse(&mut chat, ops::OUTBOX_EDIT, message, None);
        }
        hold_the_list(&mut chat);
        chat.act(|view, cx| {
            view.send_text(cx);
            if cancels {
                view.cancel_edit(cx);
            }
        });
        rename(&mut chat);
        chat.window.run_until_parked();
        let open = chat.act(|view, _| {
            view.tools
                .editing
                .as_ref()
                .map(|edit| (edit.chat_row.clone(), edit.sending))
        });
        let stays = refusal.is_some() && !cancels;
        assert_eq!(
            open,
            stays.then(|| (RENAMED.to_owned(), false)),
            "{refusal:?} {cancels}"
        );
        assert_eq!(chat.box_text(), back, "{refusal:?} {cancels}");
        assert_eq!(draft(&mut chat, 0), back, "{refusal:?} {cancels}");
        assert_eq!(chat.error().as_deref(), refusal, "{refusal:?} {cancels}");
    }
}

#[gpui::test]
fn a_short_word_that_only_starts_another_is_put_back(cx: &mut TestAppContext) {
    for (now, back) in [("not now", "no\n\nnot now"), ("say no more", "say no more")] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.act(|view, cx| {
            view.tools
                .editor
                .update(cx, |editor, cx| editor.set_edit(TextEdit::new("no"), cx))
        });
        chat.window.run_until_parked();
        refuse(&mut chat, ops::OUTBOX_EDIT, BUSY, None);
        chat.act(|view, cx| view.send_text(cx));
        chat.act(|view, cx| {
            view.tools
                .editor
                .update(cx, |editor, cx| editor.set_edit(TextEdit::new(now), cx))
        });
        chat.window.run_until_parked();
        assert_eq!(chat.box_text(), back, "{now:?}");
    }
}

#[gpui::test]
fn a_save_refused_as_changed_keeps_the_typed_words_before_the_current_text(
    cx: &mut TestAppContext,
) {
    for (typed, back) in [
        (" first", "queued words first\n\ntheir words"),
        ("", "their words"),
    ] {
        for stays in [true, false] {
            let mut chat = opened(cx, "abc");
            edit(&mut chat, 0);
            chat.window.run_until_parked();
            chat.type_more(typed);
            refuse(&mut chat, ops::OUTBOX_EDIT, CHANGED, None);
            chat.act(|view, cx| view.send_text(cx));
            seed(&mut chat, &[("q0", 0, "their words")]);
            if !stays {
                chat.go(1);
            }
            chat.window.run_until_parked();
            assert!(editing(&mut chat), "{typed:?} {stays}");
            assert_eq!(draft(&mut chat, 0), back, "{typed:?} {stays}");
            chat.go(0);
            assert_eq!(chat.box_text(), back, "{typed:?} {stays}");
            chat.act(|view, cx| view.cancel_edit(cx));
            assert_eq!(chat.box_text(), "abc", "{typed:?} {stays}");
        }
    }
}

#[gpui::test]
fn a_refusal_for_one_chats_edit_is_not_shown_over_another(cx: &mut TestAppContext) {
    for (op, message, note) in [
        (ops::OUTBOX_EDIT, DELIVERED, t::chat::outbox_already_sent()),
        (ops::OUTBOX_EDIT, BUSY, BUSY),
        (ops::OUTBOX_HOLD, NO_MESSAGE, t::chat::outbox_already_sent()),
    ] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" and more");
        refuse(&mut chat, op, message, None);
        chat.act(|view, cx| {
            if op == ops::OUTBOX_EDIT {
                view.send_text(cx);
            } else {
                view.tools.hold_sent_ms = 0;
                view.outbox_clock(cx);
            }
        });
        chat.go(1);
        chat.window.run_until_parked();
        assert_eq!(chat.error(), None, "{op} {message}");
        chat.go(0);
        chat.window.run_until_parked();
        assert_eq!(chat.error().as_deref(), Some(note), "{op} {message}");
        chat.go(1);
        chat.go(0);
        assert_eq!(chat.error(), None, "{op} {message}");
    }
}

#[gpui::test]
fn a_save_refused_after_the_edit_was_cancelled_brings_its_words_back(cx: &mut TestAppContext) {
    let mut chat = opened(cx, "abc");
    edit(&mut chat, 0);
    chat.window.run_until_parked();
    chat.type_more(" first");
    refuse(&mut chat, ops::OUTBOX_EDIT, DELIVERED, None);
    chat.act(|view, cx| {
        view.send_text(cx);
        view.cancel_edit(cx);
    });
    assert_eq!(chat.box_text(), "abc");
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "queued words first\n\nabc");
}

#[gpui::test]
fn a_changed_refusal_before_the_new_text_arrives_keeps_the_typed_words(cx: &mut TestAppContext) {
    for emptied in [false, true] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" first");
        refuse(&mut chat, ops::OUTBOX_EDIT, CHANGED, None);
        chat.act(|view, cx| {
            view.send_text(cx);
            if emptied {
                view.tools
                    .editor
                    .update(cx, |editor, cx| editor.set_edit(TextEdit::new(""), cx));
            }
        });
        chat.window.run_until_parked();
        assert!(editing(&mut chat), "{emptied}");
        assert_eq!(chat.box_text(), "queued words first", "{emptied}");
        assert_eq!(chat.error().as_deref(), Some(t::chat::outbox_changed()));
    }
}

#[gpui::test]
fn words_added_inside_a_refused_save_do_not_double_it(cx: &mut TestAppContext) {
    for (now, back) in [
        ("queued words first then", "queued words first then"),
        ("queued more words first", "queued more words first"),
        ("queued words firster", "queued words firster"),
        ("queued first", "queued words first\n\nqueued first"),
    ] {
        let mut chat = opened(cx, "abc");
        edit(&mut chat, 0);
        chat.window.run_until_parked();
        chat.type_more(" first");
        refuse(&mut chat, ops::OUTBOX_EDIT, BUSY, None);
        chat.act(|view, cx| {
            view.send_text(cx);
            view.tools
                .editor
                .update(cx, |editor, cx| editor.set_edit(TextEdit::new(now), cx));
        });
        chat.window.run_until_parked();
        assert_eq!(chat.box_text(), back, "{now:?}");
    }
}
