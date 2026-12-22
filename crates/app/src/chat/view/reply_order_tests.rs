#![cfg(unix)]

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, String)>>>;

struct Gated {
    release: Mutex<Receiver<Result<Value, String>>>,
    calls: Calls,
}

impl Transport for Gated {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        self.calls
            .lock()
            .unwrap()
            .push((op.to_owned(), args.to_string()));
        if op != "session.send" {
            return Ok(json!({}));
        }
        let answer = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| ClientError::Timeout)?;
        answer.map_err(|m| ClientError::Api(ApiError::new(ErrorCode::Failed, m)))
    }
}

struct Chat {
    view: Entity<ChatView>,
    window: VisualTestContext,
    answers: Sender<Result<Value, String>>,
    calls: Calls,
    rows: Vec<String>,
}

fn open(cx: &mut TestAppContext) -> Chat {
    let (answers, release) = channel();
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Gated {
        release: Mutex::new(release),
        calls: calls.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let view = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    window.run_until_parked();
    let mut window = window.clone();
    let rows = window.update(|_, cx| {
        view.update(cx, |view, cx| {
            let ids: Vec<String> = view.sessions.iter().map(|s| s.agent.id.clone()).collect();
            ids.into_iter()
                .filter(|id| {
                    view.select(id, cx);
                    view.selected.as_deref() == Some(id.as_str())
                        && view.composer_control(cx).enabled
                        && view
                            .selected_session()
                            .is_some_and(|s| s.tool == crate::chat::data::Tool::Claude)
                })
                .collect::<Vec<_>>()
        })
    });
    assert!(rows.len() >= 2, "two sessions that take replies: {rows:?}");
    calls.lock().unwrap().clear();
    let mut chat = Chat {
        view,
        window,
        answers,
        calls,
        rows,
    };
    chat.go(0);
    chat
}

impl Chat {
    fn go(&mut self, row: usize) {
        let id = self.rows[row].clone();
        let view = self.view.clone();
        self.window
            .update(|_, cx| view.update(cx, |view, cx| view.select(&id, cx)));
    }

    fn enter(&mut self, text: &str) {
        let view = self.view.clone();
        self.window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.tools.editor.update(cx, |e, cx| e.set_text(text, cx));
                view.send_text(cx);
            })
        });
    }

    fn answer(&mut self, answers: &[Result<&str, &str>]) {
        for answer in answers {
            self.answers
                .send(match answer {
                    Ok(outbox) => Ok(json!({"outboxId": outbox, "state": "queued"})),
                    Err(message) => Err((*message).to_owned()),
                })
                .unwrap();
        }
        self.window
            .executor()
            .advance_clock(Duration::from_millis(500));
        self.window.run_until_parked();
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(op, _)| op == "session.send")
            .map(|(_, args)| {
                let args: Value = serde_json::from_str(args).unwrap();
                (
                    args["row"]
                        .as_str()
                        .or_else(|| args["id"].as_str())
                        .or_else(|| args["sessionId"].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    args["text"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        self.sent().into_iter().map(|(_, text)| text).collect()
    }

    fn box_text(&mut self) -> String {
        let view = self.view.clone();
        self.window
            .update(|_, cx| view.read(cx).tools.editor.read(cx).text().to_owned())
    }
}

#[gpui::test]
fn a_reply_in_one_session_does_not_block_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("for the first");
    chat.go(1);
    chat.enter("for the second");
    assert_eq!(chat.box_text(), "");
    chat.answer(&[Ok("o1"), Ok("o2")]);
    let mut texts = chat.texts();
    texts.sort();
    assert_eq!(texts, ["for the first", "for the second"]);
}

#[gpui::test]
fn a_second_enter_takes_the_text_and_follows_the_first(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    assert_eq!(chat.box_text(), "");
    chat.enter("three");
    chat.answer(&[Ok("o1"), Ok("o2"), Ok("o3")]);
    assert_eq!(chat.texts(), ["one", "two", "three"]);
}

#[gpui::test]
fn a_waiting_reply_goes_to_its_own_session_after_the_user_moved(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.go(1);
    chat.answer(&[Ok("o1"), Ok("o2")]);
    let sent = chat.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].0, sent[1].0);
    assert_eq!(sent[1].1, "two");
    let view = chat.view.clone();
    let second = chat.rows[1].clone();
    chat.window
        .update(|_, cx| assert_eq!(view.read(cx).selected.as_deref(), Some(second.as_str())));
}

#[gpui::test]
fn a_failed_first_reply_keeps_the_second_until_the_next_one_goes(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "one");
    chat.enter("one");
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one", "one", "two"]);
}

#[gpui::test]
fn a_waiting_reply_still_goes_after_chat_is_closed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let Chat {
        view,
        mut window,
        answers,
        calls,
        ..
    } = chat;
    drop(view);
    window.update(|_, _| {});
    for outbox in ["o1", "o2"] {
        answers
            .send(Ok(json!({"outboxId": outbox, "state": "queued"})))
            .unwrap();
    }
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
    let sends = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == "session.send")
        .count();
    assert_eq!(sends, 2);
}

#[gpui::test]
fn stop_works_while_a_reply_is_on_its_way(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    let view = chat.view.clone();
    chat.window
        .update(|_, cx| view.update(cx, |view, cx| view.stop(cx)));
    chat.answer(&[Ok("o1")]);
    let ops: Vec<String> = chat
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|(op, _)| op.clone())
        .collect();
    assert!(ops.iter().any(|op| op.contains("interrupt")), "{ops:?}");
}

#[gpui::test]
fn enter_on_a_starting_session_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let view = chat.view.clone();
    let row = chat.rows[0].clone();
    chat.window.update(|_, cx| {
        view.update(cx, |view, _| {
            view.tools.starting.insert(row.clone(), "first".to_owned());
        })
    });
    chat.enter("second");
    assert_eq!(chat.box_text(), "second");
    assert_eq!(chat.sent(), Vec::new());
    chat.window.update(|_, cx| {
        assert_eq!(
            view.read(cx).tools.agy_note,
            Some((
                row.clone(),
                notchling_locale::chat::reply_session_starting()
            ))
        );
    });
}
