use gpui::{px, size, Modifiers, TestAppContext};
use notchling_engine::outbox::IN_QUEUE;
use notchling_locale as t;

use super::edit_restart::*;
use super::edit_words::{draft, edit, rename, seed};
use super::*;
use crate::acting::{ops, Acting};
use crate::chat::drafts::unsure_key;
use crate::chat::loader::Loader;
use crate::chat::view::tools::{DraftsAt, SavedDrafts};
use crate::testutil::Scratch;

const SAVED: &str = "queued words and more";

fn unsure(chat: &mut Chat) -> String {
    let id = chat.row(0);
    chat.act(|view, _| view.tools.draft(&unsure_key(&id)).to_owned())
}

fn row_says(chat: &mut Chat, text: &str, state: &str, joined: u32) {
    let id = chat.row(0);
    chat.act(|view, cx| {
        let session = view
            .sessions
            .iter()
            .find(|s| s.agent.id == id)
            .map(|s| s.agent.outbox_key())
            .unwrap();
        let row = json!({
            "id": "q0", "session": session, "tool": "claude", "kind": "prompt", "text": text,
            "state": state, "position": 1, "queuedMs": 5, "updatedMs": 5, "joined": joined,
        });
        view.source
            .take_event("outbox.changed", json!({ "row": row }));
        view.sync_tools(cx);
    });
    chat.window.run_until_parked();
}

fn saved_without_an_answer(chat: &mut Chat, more: &str) {
    started(chat);
    typed(chat, more);
    unanswered(chat);
    press_return(chat);
    chat.window.run_until_parked();
    chat.silent.lock().unwrap().clear();
    assert!(editing(chat));
}

fn holds_released(chat: &Chat) -> usize {
    let calls = chat.calls.lock().unwrap();
    calls
        .iter()
        .filter(|(op, args)| {
            let args: Value = serde_json::from_str(args).unwrap_or_default();
            op == ops::OUTBOX_HOLD && args["on"] == json!(false)
        })
        .count()
}

#[gpui::test]
fn the_words_of_a_save_nobody_answered_stay_within_reach(cx: &mut TestAppContext) {
    for why in ["sent", "removed", "joined"] {
        let dir = Scratch::new("edit-reach");
        let mut chat = opened(cx, &dir);
        saved_without_an_answer(&mut chat, " and more");

        told_gone(&mut chat, why);
        assert!(!editing(&mut chat), "{why}");
        assert_eq!(chat.box_text(), "abc", "{why}");
        assert_eq!(unsure(&mut chat), SAVED, "{why}");

        restart(&mut chat);
        seed(&mut chat, &[]);
        chat.pass(1000);
        assert_eq!(chat.box_text(), "abc", "{why}");
        assert_eq!(unsure(&mut chat), SAVED, "{why}: after a restart");
    }
}

#[gpui::test]
fn a_changed_mind_after_an_unanswered_save_is_kept_whole_beside_the_box(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-rework");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    chat.act(|view, cx| {
        let editor = view.tools.editor.clone();
        editor.update(cx, |editor, cx| editor.set_text("", cx));
    });
    typed(&mut chat, "queued words, then more");

    told_gone(&mut chat, "sent");
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), "queued words, then more");
}

#[gpui::test]
fn a_saved_message_that_took_another_along_is_not_put_back(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-joined");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");

    restart(&mut chat);
    refused(&mut chat, ops::OUTBOX_HOLD, IN_QUEUE);
    chat.act(|view, _| view.source.seed_outbox(&[]));
    row_says(&mut chat, &format!("{SAVED}\n\nanother"), "in_queue", 2);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), SAVED);
}

#[gpui::test]
fn a_save_that_lands_after_the_app_came_back_is_not_put_back(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-late");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");

    restart(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    assert!(editing(&mut chat));
    told_gone(&mut chat, "sent");
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), SAVED);
}

#[gpui::test]
fn a_save_that_went_in_is_known_whatever_space_was_typed_around_it(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-space");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more \n");
    typed(&mut chat, "also");

    restart(&mut chat);
    seed(&mut chat, &[("q0", 0, SAVED)]);
    chat.pass(1000);
    assert!(editing(&mut chat));
    press_return(&mut chat);
    chat.window.run_until_parked();
    let asked = edits_asked(&chat);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["from"], SAVED);
    assert_eq!(asked[0]["text"], "queued words and more \nalso");
}

#[gpui::test]
fn the_message_showing_the_saved_words_closes_the_edit(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-shown");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    let before = holds_released(&chat);

    row_says(&mut chat, SAVED, "queued", 1);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), "");
    assert_eq!(chat.error(), None);
    assert_eq!(holds_released(&chat), before + 1);
}

#[gpui::test]
fn the_message_showing_the_saved_words_is_the_base_of_what_was_typed_since(
    cx: &mut TestAppContext,
) {
    let dir = Scratch::new("edit-shown-more");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    typed(&mut chat, " also");

    row_says(&mut chat, SAVED, "queued", 1);
    assert!(editing(&mut chat));
    chat.calls.lock().unwrap().clear();
    press_return(&mut chat);
    chat.window.run_until_parked();
    let asked = edits_asked(&chat);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["from"], SAVED);
    assert_eq!(asked[0]["text"], "queued words and more also");
}

#[gpui::test]
fn a_message_gone_during_a_save_nobody_answers_ends_the_edit_at_once(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-gone-first");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    unanswered(&mut chat);
    press_return(&mut chat);
    let id = chat.row(0);
    chat.act(|view, cx| {
        let session = view
            .sessions
            .iter()
            .find(|s| s.agent.id == id)
            .map(|s| s.agent.outbox_key())
            .unwrap();
        let gone = json!({"id": "q0", "session": session, "why": "sent"});
        view.source.take_event("outbox.removed", gone);
        view.sync_tools(cx);
        view.seen_generation = view.source.generation();
        assert!(view.tools.editing.is_some(), "the answer is still awaited");
    });
    chat.window.run_until_parked();
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), SAVED);
}

#[gpui::test]
fn cancel_during_a_save_nobody_answers_does_not_put_the_words_back(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-cancel-saving");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    unanswered(&mut chat);
    press_return(&mut chat);
    chat.act(|view, cx| view.cancel_edit(cx));
    chat.window.run_until_parked();
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), SAVED);
}

#[gpui::test]
fn another_edit_never_takes_unanswered_words_for_unsent_ones(cx: &mut TestAppContext) {
    for at in [0, 1] {
        let dir = Scratch::new("edit-next");
        let mut chat = opened(cx, &dir);
        seed(
            &mut chat,
            &[("q0", 0, "queued words"), ("q1", at, "other words")],
        );
        saved_without_an_answer(&mut chat, " and more");
        if at == 1 {
            chat.go(1);
        }
        edit(&mut chat, 1);
        chat.window.run_until_parked();
        assert_eq!(chat.box_text(), "other words");
        chat.act(|view, cx| view.cancel_edit(cx));
        assert_eq!(draft(&mut chat, 0), "abc", "chat {at}");
        assert_eq!(unsure(&mut chat), SAVED, "chat {at}");
    }
}

#[gpui::test]
fn an_edit_kept_from_before_never_takes_unanswered_words_for_unsent_ones(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-kept-next");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    chat.go(1);

    chat.act(|_, cx| cx.remove_global::<SavedDrafts>());
    chat.view = new_view(&mut chat.window);
    chat.window.run_until_parked();
    seed(
        &mut chat,
        &[
            ("q0", 0, "queued words"),
            ("q1", 1, "far words"),
            ("q2", 0, "third words"),
        ],
    );
    chat.go(1);
    chat.pass(1000);
    edit(&mut chat, 1);
    chat.window.run_until_parked();
    chat.go(0);
    chat.pass(1000);
    edit(&mut chat, 2);
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "third words");
    chat.act(|view, cx| view.cancel_edit(cx));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(unsure(&mut chat), SAVED);
}

#[gpui::test]
fn rows_no_longer_followed_leave_the_edit_open(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-unfollowed");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    told_gone(&mut chat, "unfollowed");
    assert!(editing(&mut chat));
    assert_eq!(chat.box_text(), SAVED);
    assert_eq!(chat.error(), None);
    queued(&mut chat);
    press_return(&mut chat);
    chat.window.run_until_parked();
    assert_eq!(saved(&chat), [SAVED]);
    assert_eq!(chat.texts(), Vec::<String>::new());
}

#[gpui::test]
fn a_message_removed_elsewhere_is_not_called_sent(cx: &mut TestAppContext) {
    for why in ["removed", "discarded", "session_removed"] {
        let dir = Scratch::new("edit-removed");
        let mut chat = opened(cx, &dir);
        started(&mut chat);
        typed(&mut chat, " and more");
        told_gone(&mut chat, why);
        assert!(!editing(&mut chat), "{why}");
        assert_eq!(chat.box_text(), "queued words and more\n\nabc", "{why}");
        let note = chat.error();
        assert_ne!(note.as_deref(), Some(t::chat::outbox_already_sent()));
        assert!(note.is_some(), "{why}");
    }
}

#[gpui::test]
fn copying_the_words_puts_them_on_the_clipboard_and_ends_the_note(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-copy");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    told_gone(&mut chat, "sent");
    assert_eq!(chat.error(), None);
    chat.go(1);
    assert!(chat.act(|view, _| view.unsure_here().is_none()));
    chat.go(0);

    chat.act(|view, cx| view.copy_unsure(cx));
    let copied = chat.window.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(SAVED));
    assert_eq!(chat.note(), Some((chat.row(0), t::chat::copy_done())));
    assert_eq!(chat.box_text(), "abc");

    restart(&mut chat);
    assert!(chat.act(|view, _| view.unsure_here().is_none()));
}

#[gpui::test]
fn the_note_has_a_copy_button_and_moves_nothing(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-note");
    let at = dir.path().to_owned();
    cx.update(|cx| {
        cx.set_global(DraftsAt(at));
        cx.set_global(AppActions(Arc::new(Actions::fixed(Acting::On))));
    });
    let (view, window) = cx.add_window_view(|window, cx| {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
        let root = DataRoot::fixture(&fixture);
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, crate::chat::view::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        view.loading = false;
        notchling_kit::ui::set_parts(cx, true);
        view
    });
    window.simulate_resize(size(px(1000.0), px(700.0)));
    let mut drawn = |words: &str| {
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                let row = view.selected.clone().unwrap();
                view.put_draft(&unsure_key(&row), words.to_owned(), cx);
                cx.notify();
            });
            window.draw(cx).clear();
        });
        (
            window.debug_bounds("chat-reply-card").unwrap(),
            window.debug_bounds("chat-unsure-copy"),
        )
    };
    let (plain, none) = drawn("");
    assert_eq!(none, None);
    let (noted, button) = drawn(SAVED);
    assert_eq!(plain, noted);

    window.simulate_click(button.unwrap().center(), Modifiers::default());
    let copied = window.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(SAVED));
}

#[gpui::test]
fn the_words_follow_a_chat_that_gets_another_id_and_go_with_a_removed_one(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-moves");
    let mut chat = opened(cx, &dir);
    saved_without_an_answer(&mut chat, " and more");
    told_gone(&mut chat, "sent");
    let old = chat.row(0);
    rename(&mut chat);
    assert_eq!(unsure(&mut chat), SAVED);
    let left = chat.act(|view, _| view.tools.draft(&unsure_key(&old)).to_owned());
    assert_eq!(left, "");

    let id = chat.row(0);
    chat.act(|view, cx| {
        view.put_draft(&id, String::new(), cx);
        assert!(view.holds_text(&id), "its row stays in the list");
        view.forget_draft(&id, cx);
        assert!(!view.holds_text(&id));
    });
    assert_eq!(unsure(&mut chat), "");
}
