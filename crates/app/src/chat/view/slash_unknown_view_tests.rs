#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::ClientError;
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::accounts::model::CODEX;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Recording {
    calls: Calls,
}

impl Transport for Recording {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        if op == "session.chrome" {
            return Ok(json!({}));
        }
        self.calls
            .lock()
            .unwrap()
            .push((op.to_owned(), args.clone()));
        Ok(json!({}))
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Recording {
        calls: calls.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls)
}

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn type_text(chat: &Entity<ChatView>, window: &mut VisualTestContext, text: &str) -> String {
    let row = window.update(|_, cx| chat.read(cx).selected.clone().unwrap());
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft(&row, text.to_owned(), cx);
            view.send_text(cx);
        })
    });
    settle(window);
    row
}

fn sent(calls: &Calls) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "session.send")
        .map(|c| c.1.clone())
        .collect()
}

#[gpui::test]
fn an_unknown_command_is_held_with_its_text_in_the_box_and_nothing_is_sent(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls) = open(cx);
    let row = type_text(&chat, &mut window, "/approve c320237");
    assert!(sent(&calls).is_empty());
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.editor.read(cx).text(), "/approve c320237");
        assert!(!view.sending_here());
        assert_eq!(
            view.tools.unknown_slash,
            Some((row.clone(), "approve".to_owned(), false))
        );
    });
}

#[gpui::test]
fn send_as_text_sends_the_words_behind_the_lead_in(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    let row = type_text(&chat, &mut window, "/approve c320237");
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_as_text(cx)));
    settle(&mut window);
    let text = format!("{} /approve c320237", t::chat::slash_text_lead());
    assert_eq!(sent(&calls), [json!({"id": row, "text": text})]);
}

#[gpui::test]
fn send_anyway_sends_the_command_as_typed(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    let row = type_text(&chat, &mut window, "/approve c320237");
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_anyway(cx)));
    settle(&mut window);
    assert_eq!(
        sent(&calls),
        [json!({"id": row, "text": "/approve c320237"})]
    );
}

fn open_codex_draft(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.open_draft(CODEX, "work/codex-draft", None, cx)
        })
    });
    settle(window);
}

fn codex_sends(calls: &Calls) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "codex.send")
        .filter_map(|c| c.1["text"].as_str().map(str::to_owned))
        .collect()
}

#[gpui::test]
fn a_command_codex_would_read_as_text_is_held_and_never_sent_as_typed(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    open_codex_draft(&chat, &mut window);
    type_text(&chat, &mut window, "/review");
    assert_eq!(codex_sends(&calls), Vec::<String>::new());
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.editor.read(cx).text(), "/review");
        assert!(view.tools.unknown_slash.is_some());
    });
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_anyway(cx)));
    settle(&mut window);
    assert_eq!(codex_sends(&calls), Vec::<String>::new());
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_as_text(cx)));
    settle(&mut window);
    let text = format!("{} /review", t::chat::slash_text_lead());
    assert_eq!(codex_sends(&calls), [text]);
}

#[gpui::test]
fn a_known_command_is_not_held(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    type_text(&chat, &mut window, "/compact");
    assert_eq!(sent(&calls).len(), 1);
    window.update(|_, cx| assert!(chat.read(cx).tools.unknown_slash.is_none()));
}
