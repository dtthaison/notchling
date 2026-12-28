use std::path::PathBuf;

use gpui::TestAppContext;
use notchling_engine::outbox::{BUSY, NO_MESSAGE};
use notchling_locale as t;

use super::edit_words::{draft, edit, half_typed, seed};
use super::*;
use crate::acting::ops;
use crate::chat::view::tools::{DraftsAt, SavedDrafts};
use crate::testutil::Scratch;

const SHOT: &str = "/tmp/shot.png";

pub(super) fn refused(chat: &mut Chat, op: &'static str, message: &str) {
    let error = ApiError::new(ErrorCode::Failed, message);
    chat.refusals.lock().unwrap().push((op, error));
}

pub(super) fn unanswered(chat: &mut Chat) {
    chat.silent.lock().unwrap().push(ops::OUTBOX_EDIT);
}

pub(super) fn told_gone(chat: &mut Chat, why: &str) {
    let id = chat.row(0);
    chat.act(|view, cx| {
        let session = view
            .sessions
            .iter()
            .find(|s| s.agent.id == id)
            .map(|s| s.agent.outbox_key())
            .unwrap();
        let data = json!({"id": "q0", "session": session, "why": why});
        view.source.take_event("outbox.removed", data);
        view.sync_tools(cx);
    });
    chat.window.run_until_parked();
}

pub(super) fn edits_asked(chat: &Chat) -> Vec<Value> {
    chat.calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == ops::OUTBOX_EDIT)
        .map(|(_, args)| serde_json::from_str(args).unwrap())
        .collect()
}

pub(super) fn opened(cx: &mut TestAppContext, dir: &Scratch) -> Chat {
    let at = dir.path().to_owned();
    cx.update(|cx| cx.set_global(DraftsAt(at)));
    let mut chat = open(cx);
    queued(&mut chat);
    half_typed(&mut chat, "abc");
    chat
}

pub(super) fn queued(chat: &mut Chat) {
    seed(chat, &[("q0", 0, "queued words")]);
}

pub(super) fn started(chat: &mut Chat) {
    edit(chat, 0);
    chat.window.run_until_parked();
}

pub(super) fn typed(chat: &mut Chat, more: &str) {
    chat.type_more(more);
    chat.window.run_until_parked();
}

fn reopen(chat: &mut Chat) {
    let view = new_view(&mut chat.window);
    chat.view = view;
    chat.window.run_until_parked();
    chat.calls.lock().unwrap().clear();
    chat.go(0);
    chat.window.run_until_parked();
}

pub(super) fn restart(chat: &mut Chat) {
    chat.act(|_, cx| cx.remove_global::<SavedDrafts>());
    reopen(chat);
}

pub(super) fn editing(chat: &mut Chat) -> bool {
    chat.act(|view, _| view.tools.editing.is_some())
}

fn attached(chat: &mut Chat) -> Vec<PathBuf> {
    let id = chat.row(0);
    chat.act(|view, _| view.attached(&id))
}

pub(super) fn press_return(chat: &mut Chat) {
    chat.act(|view, cx| view.send_text(cx));
}

pub(super) fn saved(chat: &Chat) -> Vec<String> {
    chat.calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == ops::OUTBOX_EDIT)
        .map(|(_, args)| {
            let args: Value = serde_json::from_str(args).unwrap();
            args["text"].as_str().unwrap_or_default().to_owned()
        })
        .collect()
}

#[gpui::test]
fn after_a_restart_the_box_holds_what_was_typed_before_the_edit(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-restart");
    let mut chat = opened(cx, &dir);
    let id = chat.row(0);
    chat.act(|view, cx| view.set_attached(&id, &[PathBuf::from(SHOT)], cx));
    started(&mut chat);
    assert_eq!(chat.box_text(), "queued words");

    restart(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(attached(&mut chat), [PathBuf::from(SHOT)]);
    assert!(!editing(&mut chat));
    press_return(&mut chat);
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), [format!("abc\n\n{SHOT}")]);
}

#[gpui::test]
fn a_crash_in_the_middle_of_an_edit_reopens_it_and_sends_nothing_twice(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-crash");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    restart(&mut chat);
    chat.pass(1000);
    assert_eq!(chat.box_text(), "abc", "no rows are known yet");
    assert_eq!(chat.error(), None);
    queued(&mut chat);
    chat.pass(1000);
    assert!(editing(&mut chat));
    assert_eq!(chat.box_text(), "queued words and more");
    press_return(&mut chat);
    chat.window.run_until_parked();
    assert_eq!(saved(&chat), ["queued words and more"]);
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");

    restart(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn cancel_after_a_restart_gives_the_earlier_draft_back(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-cancel");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    restart(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    chat.act(|view, cx| view.cancel_edit(cx));
    assert_eq!(chat.box_text(), "abc");

    restart(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn a_message_gone_while_the_app_was_away_leaves_the_change_in_the_box(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-gone");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    restart(&mut chat);
    refused(&mut chat, ops::OUTBOX_HOLD, NO_MESSAGE);
    seed(&mut chat, &[]);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "queued words and more\n\nabc");
    assert_eq!(
        chat.error().as_deref(),
        Some(t::chat::outbox_already_sent())
    );
}

#[gpui::test]
fn a_change_the_message_already_has_is_not_offered_again(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-saved");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    restart(&mut chat);
    seed(&mut chat, &[("q0", 0, "queued words and more")]);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(chat.error(), None);
}

#[gpui::test]
fn each_chat_keeps_its_own_draft_over_a_restart(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-chats");
    let mut chat = opened(cx, &dir);
    seed(
        &mut chat,
        &[("q0", 0, "queued words"), ("q1", 1, "other words")],
    );
    started(&mut chat);
    typed(&mut chat, " and more");
    chat.go(1);
    half_typed(&mut chat, "bbb");
    edit(&mut chat, 1);
    chat.window.run_until_parked();

    restart(&mut chat);
    assert_eq!(draft(&mut chat, 0), "queued words and more\n\nabc");
    assert_eq!(draft(&mut chat, 1), "bbb");
}

#[gpui::test]
fn an_edit_opened_again_still_knows_the_words_it_began_with(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-base");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    chat.act(|_, cx| cx.remove_global::<SavedDrafts>());
    let view = new_view(&mut chat.window);
    chat.view = view;
    chat.window.run_until_parked();
    chat.go(1);
    let rows = [("q0", 0, "changed elsewhere"), ("q1", 1, "other words")];
    seed(&mut chat, &rows);
    edit(&mut chat, 1);
    chat.window.run_until_parked();
    chat.go(0);
    chat.window.run_until_parked();
    started(&mut chat);
    assert_eq!(chat.box_text(), "queued words and more");
    press_return(&mut chat);
    chat.window.run_until_parked();
    let asked = edits_asked(&chat);
    let asked = asked.last().expect("a save");
    assert_eq!(asked["text"], "queued words and more");
    assert_eq!(asked["from"], "queued words");
}

#[gpui::test]
fn a_window_closed_in_the_middle_of_an_edit_opens_with_the_edit(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-window");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    reopen(&mut chat);
    queued(&mut chat);
    chat.pass(1000);
    assert!(editing(&mut chat));
    assert_eq!(chat.box_text(), "queued words and more");
    chat.act(|view, cx| view.cancel_edit(cx));
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn a_message_not_listed_yet_keeps_the_edit(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-unlisted");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");

    restart(&mut chat);
    seed(&mut chat, &[]);
    chat.pass(1000);
    assert!(editing(&mut chat));
    assert_eq!(chat.box_text(), "queued words and more");
    assert_eq!(chat.error(), None);
    queued(&mut chat);
    chat.pass(1000);
    press_return(&mut chat);
    chat.window.run_until_parked();
    assert_eq!(saved(&chat), ["queued words and more"]);
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert_eq!(chat.box_text(), "abc");
}

#[gpui::test]
fn an_open_edit_outlives_a_row_that_is_only_missing(cx: &mut TestAppContext) {
    for (why, typed_on, back, note) in [
        (
            "sent",
            " and more",
            "queued words and more\n\nabc",
            t::chat::outbox_already_sent(),
        ),
        ("removed", "", "abc", t::chat::outbox_not_queued()),
    ] {
        let dir = Scratch::new("edit-missing");
        let mut chat = opened(cx, &dir);
        started(&mut chat);
        typed(&mut chat, typed_on);
        seed(&mut chat, &[]);
        chat.pass(1000);
        assert!(editing(&mut chat), "{why}");
        assert_eq!(chat.error(), None, "{why}");

        told_gone(&mut chat, why);
        assert!(!editing(&mut chat), "{why}");
        assert_eq!(chat.box_text(), back, "{why}");
        assert_eq!(chat.error().as_deref(), Some(note), "{why}");
    }
}

#[gpui::test]
fn a_save_nobody_answered_is_not_put_back_as_unsent(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-unheard");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    unanswered(&mut chat);
    press_return(&mut chat);
    let id = chat.row(0);
    let on_disk = crate::chat::drafts::split(&crate::chat::drafts::load(dir.path())).1;
    let kept = on_disk.get(&id).and_then(|kept| kept.unheard.as_deref());
    assert_eq!(kept, Some("queued words and more"), "kept before asking");
    chat.window.run_until_parked();

    restart(&mut chat);
    refused(&mut chat, ops::OUTBOX_HOLD, NO_MESSAGE);
    seed(&mut chat, &[]);
    chat.pass(1000);
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "abc");
    assert_eq!(chat.error(), None);
    assert!(chat.act(|view, _| view.unsure_here().is_some()));
}

#[gpui::test]
fn words_typed_after_an_unanswered_save_stay_in_the_box(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-unheard-more");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    unanswered(&mut chat);
    press_return(&mut chat);
    chat.window.run_until_parked();
    assert!(editing(&mut chat));
    typed(&mut chat, " also");

    told_gone(&mut chat, "sent");
    assert!(!editing(&mut chat));
    assert_eq!(chat.box_text(), "also\n\nabc");
    assert_eq!(chat.error(), None);
    assert!(chat.act(|view, _| view.unsure_here().is_some()));
}

#[gpui::test]
fn a_save_the_daemon_refused_leaves_the_words_unsent(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-refused");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    refused(&mut chat, ops::OUTBOX_EDIT, BUSY);
    press_return(&mut chat);
    chat.window.run_until_parked();

    told_gone(&mut chat, "sent");
    assert_eq!(chat.box_text(), "queued words and more\n\nabc");
    let note = chat.error();
    assert_eq!(note.as_deref(), Some(t::chat::outbox_already_sent()));
}

#[gpui::test]
fn a_save_that_went_in_unanswered_is_the_base_of_the_next(cx: &mut TestAppContext) {
    let dir = Scratch::new("edit-went-in");
    let mut chat = opened(cx, &dir);
    started(&mut chat);
    typed(&mut chat, " and more");
    unanswered(&mut chat);
    press_return(&mut chat);
    chat.window.run_until_parked();
    typed(&mut chat, " also");

    restart(&mut chat);
    chat.silent.lock().unwrap().clear();
    seed(&mut chat, &[("q0", 0, "queued words and more")]);
    chat.pass(1000);
    assert!(editing(&mut chat));
    press_return(&mut chat);
    chat.window.run_until_parked();
    let asked = edits_asked(&chat);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["from"], "queued words and more");
    assert_eq!(asked[0]["text"], "queued words and more also");
}
