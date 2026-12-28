use std::path::PathBuf;

use gpui::TestAppContext;
use notchling_locale as t;

use super::edit_words::{draft, edit, half_typed, seed};
use super::*;
use crate::acting::ops;
use crate::chat::view::tools::{DraftsAt, SavedDrafts};
use crate::testutil::Scratch;

const SHOT: &str = "/tmp/shot.png";

fn opened(cx: &mut TestAppContext, dir: &Scratch) -> Chat {
    let at = dir.path().to_owned();
    cx.update(|cx| cx.set_global(DraftsAt(at)));
    let mut chat = open(cx);
    queued(&mut chat);
    half_typed(&mut chat, "abc");
    chat
}

fn queued(chat: &mut Chat) {
    seed(chat, &[("q0", 0, "queued words")]);
}

fn started(chat: &mut Chat) {
    edit(chat, 0);
    chat.window.run_until_parked();
}

fn typed(chat: &mut Chat, more: &str) {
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

fn restart(chat: &mut Chat) {
    chat.act(|_, cx| cx.remove_global::<SavedDrafts>());
    reopen(chat);
}

fn editing(chat: &mut Chat) -> bool {
    chat.act(|view, _| view.tools.editing.is_some())
}

fn attached(chat: &mut Chat) -> Vec<PathBuf> {
    let id = chat.row(0);
    chat.act(|view, _| view.attached(&id))
}

fn press_return(chat: &mut Chat) {
    chat.act(|view, cx| view.send_text(cx));
}

fn saved(chat: &Chat) -> Vec<String> {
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
