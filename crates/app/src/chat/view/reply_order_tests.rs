#![cfg(unix)]

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Context, Entity, TestAppContext, VisualTestContext};
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::claude_picker::Kind;
use crate::chat::data::DataRoot;
use crate::chat::run_command::RunHow;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, String)>>>;
type Failing = Arc<Mutex<Vec<&'static str>>>;

struct Gated {
    release: Mutex<Receiver<Result<Value, String>>>,
    calls: Calls,
    failing: Failing,
}

fn replies(op: &str) -> bool {
    op == "session.send" || op == "session.reply"
}

fn failed(message: String) -> ClientError {
    ClientError::Api(ApiError::new(ErrorCode::Failed, message))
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
        if self.failing.lock().unwrap().contains(&op) {
            return Err(failed("That failed.".to_owned()));
        }
        if !replies(op) {
            return Ok(json!({}));
        }
        let answer = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| ClientError::Timeout)?;
        answer.map_err(failed)
    }
}

struct Chat {
    view: Entity<ChatView>,
    window: VisualTestContext,
    answers: Sender<Result<Value, String>>,
    calls: Calls,
    rows: Vec<String>,
    failing: Failing,
}

fn new_view(window: &mut VisualTestContext) -> Entity<ChatView> {
    window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    })
}

fn open(cx: &mut TestAppContext) -> Chat {
    let (answers, release) = channel();
    let calls: Calls = Arc::default();
    let failing: Failing = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Gated {
        release: Mutex::new(release),
        calls: calls.clone(),
        failing: failing.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let view = new_view(window);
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
        failing,
    };
    chat.go(0);
    chat
}

fn sends(calls: &Calls) -> Vec<(String, String)> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| replies(op))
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

impl Chat {
    fn act<R>(&mut self, act: impl FnOnce(&mut ChatView, &mut Context<ChatView>) -> R) -> R {
        let view = self.view.clone();
        self.window
            .update(|_, cx| view.update(cx, |view, cx| act(view, cx)))
    }

    fn go(&mut self, row: usize) {
        let id = self.rows[row].clone();
        self.act(|view, cx| view.select(&id, cx));
    }

    fn enter(&mut self, text: &str) {
        self.act(|view, cx| {
            view.tools.editor.update(cx, |e, cx| e.set_text(text, cx));
            view.send_text(cx);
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
        self.pass(500);
    }

    fn pass(&mut self, ms: u64) {
        self.window
            .executor()
            .advance_clock(Duration::from_millis(ms));
        self.window.run_until_parked();
    }

    fn sent(&self) -> Vec<(String, String)> {
        sends(&self.calls)
    }

    fn texts(&self) -> Vec<String> {
        self.sent().into_iter().map(|(_, text)| text).collect()
    }

    fn ops(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(op, _)| op.clone())
            .filter(|op| replies(op) || op == "session.interrupt")
            .collect()
    }

    fn box_text(&mut self) -> String {
        self.act(|view, cx| view.tools.editor.read(cx).text().to_owned())
    }

    fn waiting(&mut self, row: usize) -> usize {
        let id = self.rows[row].clone();
        self.act(|view, _| view.tools.gate.held(&id))
    }

    fn error(&mut self) -> Option<String> {
        self.act(|view, _| view.tools.error.clone())
    }

    fn mark_starting(&mut self, first: &str) {
        let id = self.rows[0].clone();
        self.act(|view, _| view.tools.starting.insert(id, first.to_owned()));
    }

    fn close(self) -> (VisualTestContext, Vec<String>) {
        let Chat {
            view,
            mut window,
            answers,
            calls,
            ..
        } = self;
        drop(view);
        window.update(|_, _| {});
        for outbox in ["o1", "o2"] {
            answers
                .send(Ok(json!({"outboxId": outbox, "state": "queued"})))
                .unwrap();
        }
        window.executor().advance_clock(Duration::from_millis(500));
        window.run_until_parked();
        window.update(|_, _| {});
        let texts = sends(&calls).into_iter().map(|(_, text)| text).collect();
        (window, texts)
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
    let second = chat.rows[1].clone();
    chat.act(|view, _| assert_eq!(view.selected.as_deref(), Some(second.as_str())));
}

#[gpui::test]
fn a_model_change_goes_before_the_message_typed_after_it(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.pick_claude(Kind::Model, "opus", cx));
    chat.enter("two");
    assert_eq!(chat.box_text(), "");
    assert_eq!(chat.waiting(0), 1);
    chat.answer(&[Ok("o1"), Ok("o2")]);
    let texts = chat.texts();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].starts_with("/model"), "{texts:?}");
    assert_eq!(texts[1], "two");
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_model_cannot_be_picked_past_a_waiting_message(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.act(|view, cx| view.pick_claude(Kind::Model, "opus", cx));
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), ["two"]);
}

#[gpui::test]
fn a_message_typed_after_stop_follows_the_stop(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    assert_eq!(chat.box_text(), "");
    assert_eq!(chat.waiting(0), 1);
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.ops(), ["session.interrupt", "session.send"]);
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_stop_in_one_session_does_not_hold_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.go(1);
    chat.enter("for the second");
    assert_eq!(chat.waiting(1), 0);
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), ["for the second"]);
}

#[gpui::test]
fn a_failed_stop_lets_the_message_go_and_still_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.failing.lock().unwrap().push("session.interrupt");
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    assert_eq!(chat.waiting(0), 1);
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), ["two"]);
    assert_eq!(chat.error().as_deref(), Some("That failed."));
}

fn stall(chat: &mut Chat) {
    chat.act(|view, cx| {
        let row = view.selected.clone().unwrap_or_default();
        view.tools.live.codex_running.insert(row);
        view.loading = false;
        view.conversation = Arc::new(Conversation {
            turn_start: Some(0.0),
            items: vec![ChatItem {
                id: "asked".to_owned(),
                kind: ItemKind::User {
                    text: "stalled".to_owned(),
                    images: 0,
                    merged: false,
                    pastes: Vec::new(),
                },
                date: None,
            }],
            ..Conversation::default()
        });
        assert_eq!(view.stalled_prompt().as_deref(), Some("stalled"));
        view.retry_stalled(cx);
    });
}

#[gpui::test]
fn a_message_typed_during_a_retry_follows_the_retried_one(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    stall(&mut chat);
    chat.enter("two");
    chat.answer(&[]);
    assert_eq!(chat.ops(), ["session.interrupt"]);
    assert_eq!(chat.waiting(0), 1);
    for outbox in ["o1", "o2"] {
        chat.answers.send(Ok(json!({"outboxId": outbox}))).unwrap();
    }
    chat.pass(1500);
    assert_eq!(chat.texts(), ["stalled", "two"]);
}

#[gpui::test]
fn a_failed_retry_gives_back_the_prompt_and_what_waited(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    stall(&mut chat);
    chat.enter("two");
    chat.answer(&[]);
    chat.answers.send(Err("That failed.".to_owned())).unwrap();
    chat.pass(1500);
    assert_eq!(chat.texts(), ["stalled"]);
    assert_eq!(chat.box_text(), "stalled\n\ntwo");
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_failed_reply_gives_everything_back_in_the_order_typed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.enter("three");
    chat.act(|view, cx| {
        view.tools
            .editor
            .update(cx, |editor, cx| editor.insert("new", cx))
    });
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "one\n\ntwo\n\nthree\n\nnew");
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_failed_reply_fills_the_box_of_its_own_session(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.go(1);
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.box_text(), "");
    chat.go(0);
    assert_eq!(chat.box_text(), "one\n\ntwo");
    assert_eq!(chat.waiting(0), 0);
    assert_eq!(chat.texts(), ["one"]);
}

#[gpui::test]
fn a_failed_run_command_gives_back_only_what_was_typed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.run_command("ls", RunHow::Send, cx));
    chat.enter("two");
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.texts().len(), 1);
    assert_eq!(chat.box_text(), "two");
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_session_that_never_started_gives_back_what_waited(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("first");
    chat.enter("two");
    chat.mark_starting("first");
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.waiting(0), 1);
    let row = chat.rows[0].clone();
    chat.act(|view, cx| {
        view.tools.live.unstarted.insert(row, "No.".to_owned());
        view.follow_starting_drafts(cx);
    });
    assert_eq!(chat.box_text(), "first\n\ntwo");
    assert_eq!(chat.waiting(0), 0);
}

#[gpui::test]
fn a_waiting_reply_still_goes_after_chat_is_closed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let (_, texts) = chat.close();
    assert_eq!(texts, ["one", "two"]);
}

#[gpui::test]
fn a_message_waiting_behind_a_stop_still_goes_after_chat_is_closed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    assert_eq!(chat.waiting(0), 1);
    let (_, texts) = chat.close();
    assert_eq!(texts, ["two"]);
}

#[gpui::test]
fn closing_chat_keeps_a_message_waiting_for_a_start_in_its_draft(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.mark_starting("one");
    let row = chat.rows[0].clone();
    let (mut window, texts) = chat.close();
    assert_eq!(texts, ["one"]);
    let view = new_view(&mut window);
    window.run_until_parked();
    window.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.select(&row, cx);
            assert_eq!(view.tools.editor.read(cx).text(), "two");
        })
    });
}

#[gpui::test]
fn stop_works_while_a_reply_is_on_its_way(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.act(|view, cx| view.stop(cx));
    chat.answer(&[Ok("o1")]);
    let ops = chat.ops();
    assert!(ops.iter().any(|op| op == "session.interrupt"), "{ops:?}");
}

#[gpui::test]
fn enter_on_a_starting_session_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.mark_starting("first");
    chat.enter("second");
    assert_eq!(chat.box_text(), "second");
    assert_eq!(chat.sent(), Vec::new());
    let row = chat.rows[0].clone();
    assert_eq!(
        chat.act(|view, _| view.tools.agy_note.clone()),
        Some((row, notchling_locale::chat::reply_session_starting()))
    );
}
