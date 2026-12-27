use gpui::TestAppContext;
use notchling_engine::outbox::CHANGED;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};

use super::edit_words::{draft, half_typed, seed};
use super::*;
use crate::acting::ops;
use crate::chat::outbox::Button;

const ALL: &str = "one\n\ntwo\n\nthree";

fn press(chat: &mut Chat, button: Button) {
    chat.act(|view, cx| view.outbox_press("q0", button, ALL, cx));
}

fn removes(chat: &Chat) -> Vec<Value> {
    let calls = chat.calls.lock().unwrap();
    let removes = calls.iter().filter(|(op, _)| op == ops::OUTBOX_REMOVE);
    removes
        .map(|(_, args)| serde_json::from_str(args).unwrap())
        .collect()
}

fn shown(cx: &mut TestAppContext) -> Chat {
    let mut chat = open(cx);
    seed(&mut chat, &[("q0", 0, ALL), ("q9", 0, "another")]);
    half_typed(&mut chat, "half a line");
    chat
}

#[gpui::test]
fn take_back_asks_for_all_the_bubble_shows_and_puts_it_in_the_box(cx: &mut TestAppContext) {
    for (button, boxed) in [
        (Button::TakeBack, format!("{ALL}\n\nhalf a line")),
        (Button::Remove, "half a line".to_owned()),
    ] {
        let mut chat = shown(cx);
        press(&mut chat, button);
        chat.window.run_until_parked();
        let asked = removes(&chat);
        assert_eq!(asked.len(), 1, "{button:?}");
        assert_eq!(
            (&asked[0]["id"], &asked[0]["from"]),
            (&json!("q0"), &json!(ALL))
        );
        assert_eq!(chat.box_text(), boxed, "{button:?}");
    }
}

#[gpui::test]
fn a_refused_take_back_leaves_the_box_as_it_was(cx: &mut TestAppContext) {
    let mut chat = shown(cx);
    let refused = ApiError::new(ErrorCode::Failed, CHANGED);
    let refusal = (ops::OUTBOX_REMOVE, refused);
    chat.refusals.lock().unwrap().push(refusal);
    press(&mut chat, Button::TakeBack);
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "half a line");
    let error = chat.act(|view, _| view.tools.error.clone());
    assert_eq!(error.as_deref(), Some(CHANGED));
}

#[gpui::test]
fn text_taken_back_goes_to_the_chat_it_was_in(cx: &mut TestAppContext) {
    let mut chat = shown(cx);
    press(&mut chat, Button::TakeBack);
    chat.go(1);
    half_typed(&mut chat, "bbb");
    chat.window.run_until_parked();
    assert_eq!(draft(&mut chat, 0), format!("{ALL}\n\nhalf a line"));
    assert_eq!(chat.box_text(), "bbb");
}

#[gpui::test]
fn text_taken_back_during_an_edit_waits_for_the_edit_to_end(cx: &mut TestAppContext) {
    let mut chat = shown(cx);
    chat.act(|view, cx| view.outbox_press("q9", Button::Edit, "another", cx));
    press(&mut chat, Button::TakeBack);
    chat.window.run_until_parked();
    assert_eq!(chat.box_text(), "another", "the edit is still open");
    chat.act(|view, cx| view.cancel_edit(cx));
    assert_eq!(chat.box_text(), format!("{ALL}\n\nhalf a line"));
}

#[gpui::test]
fn steer_asks_for_the_words_it_sends(cx: &mut TestAppContext) {
    let mut chat = shown(cx);
    press(&mut chat, Button::Steer);
    chat.answer(&[Ok("o1")]);
    assert_eq!(removes(&chat)[0]["from"], json!(ALL));
    assert_eq!(chat.texts(), [ALL]);
}
