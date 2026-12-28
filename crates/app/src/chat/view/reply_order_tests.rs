#![cfg(unix)]

use std::path::{Path, PathBuf};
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
use crate::chat::data::{DataRoot, Tool};
use crate::chat::run_command::RunHow;
use crate::chat::send_gate::Job;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, String)>>>;
type Failing = Arc<Mutex<Vec<&'static str>>>;
type Refusals = Arc<Mutex<Vec<(&'static str, ApiError)>>>;
type Only = Arc<Mutex<Option<&'static str>>>;

struct Gated {
    release: Mutex<Receiver<Result<Value, String>>>,
    calls: Calls,
    failing: Failing,
    refusals: Refusals,
    silent: Failing,
    only: Only,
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
        let only = *self.only.lock().unwrap();
        if only.is_none_or(|only| args.to_string().contains(only)) {
            if self.silent.lock().unwrap().contains(&op) {
                return Err(ClientError::Timeout);
            }
            let refused = self.refusals.lock().unwrap();
            if let Some((_, error)) = refused.iter().find(|(asked, _)| *asked == op) {
                return Err(ClientError::Api(error.clone()));
            }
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
    refusals: Refusals,
    silent: Failing,
    only: Only,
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
    let refusals: Refusals = Arc::default();
    let silent: Failing = Arc::default();
    let only: Only = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Gated {
        release: Mutex::new(release),
        calls: calls.clone(),
        failing: failing.clone(),
        refusals: refusals.clone(),
        silent: silent.clone(),
        only: only.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    cx.update(|cx| {
        if cx.has_global::<crate::chat::view::tools::SavedDrafts>() {
            cx.remove_global::<crate::chat::view::tools::SavedDrafts>();
        }
    });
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
                            .is_some_and(|s| s.tool == Tool::Claude)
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
        refusals,
        silent,
        only,
    };
    chat.go(0);
    chat.window.run_until_parked();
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

    fn type_more(&mut self, text: &str) {
        self.act(|view, cx| {
            view.tools
                .editor
                .update(cx, |editor, cx| editor.insert(text, cx))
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

    fn settle(&mut self, outboxes: &[&str]) {
        for outbox in outboxes {
            self.answers
                .send(Ok(json!({"outboxId": outbox, "state": "queued"})))
                .unwrap();
        }
        self.window.run_until_parked();
    }

    fn asked_the_bot(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(op, _)| op.clone())
            .filter(|op| op == "bots.chat.new" || op == "bots.say")
            .collect()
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

    fn error(&mut self) -> Option<String> {
        self.act(|view, _| view.tools.error.clone())
    }

    fn note(&mut self) -> Option<(String, &'static str)> {
        self.act(|view, _| view.tools.agy_note.clone())
    }

    fn row(&self, at: usize) -> String {
        self.rows[at].clone()
    }

    fn mark_starting(&mut self, first: &str) {
        let id = self.row(0);
        let starting =
            crate::chat::view::first_turn::Starting::new(first, &serde_json::Value::Null);
        self.act(|view, _| view.tools.starting.insert(id, starting));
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
fn enter_during_a_reply_keeps_the_text_and_sends_it_once_after(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.act(|view, cx| view.send_text(cx));
    assert_eq!(chat.box_text(), "two");
    chat.answer(&[Ok("o1"), Ok("o2"), Ok("o3")]);
    assert_eq!(chat.texts(), ["one", "two"]);
    assert_eq!(chat.box_text(), "");
}

#[gpui::test]
fn enter_during_a_model_change_sends_after_it(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.pick_claude(Kind::Model, "opus", cx));
    chat.enter("two");
    assert_eq!(chat.box_text(), "two");
    chat.answer(&[Ok("o1"), Ok("o2")]);
    let texts = chat.texts();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].starts_with("/model"), "{texts:?}");
    assert_eq!(texts[1], "two");
    assert_eq!(chat.box_text(), "");
}

#[gpui::test]
fn enter_during_a_stop_sends_after_it(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    assert_eq!(chat.box_text(), "two");
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.ops(), ["session.interrupt", "session.send"]);
    assert_eq!(chat.box_text(), "");
}

#[gpui::test]
fn a_model_cannot_be_picked_past_a_stop(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.act(|view, cx| view.pick_claude(Kind::Model, "opus", cx));
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), Vec::<String>::new());
}

#[gpui::test]
fn editing_the_text_after_enter_keeps_it_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.type_more("!");
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two!");
}

#[gpui::test]
fn changing_the_attachments_after_enter_keeps_it_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let row = chat.row(0);
    chat.act(|view, cx| view.set_attached(&row, &[PathBuf::from("/work/a.png")], cx));
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_failed_reply_goes_in_front_of_the_box_and_nothing_follows(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "one\n\ntwo");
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
    assert_eq!(chat.texts(), ["one"]);
}

#[gpui::test]
fn a_failed_run_command_leaves_the_text_and_sends_nothing(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.run_command("ls", RunHow::Send, cx));
    chat.enter("two");
    chat.answer(&[Err("The session is stopped.")]);
    assert_eq!(chat.texts().len(), 1);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_stop_after_enter_keeps_the_text_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.act(|view, cx| view.stop(cx));
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_stop_from_the_session_menu_keeps_the_text_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let row = chat.row(0);
    chat.act(|view, cx| view.stop_session(&row, cx));
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_second_stop_keeps_the_text_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.act(|view, cx| view.stop(cx));
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn another_sessions_marked_text_goes_to_it_with_its_attachments(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    let row = chat.row(0);
    chat.act(|view, cx| view.set_attached(&row, &[PathBuf::from("/work/a.png")], cx));
    chat.enter("two");
    chat.go(1);
    chat.type_more("mine");
    chat.answer(&[Ok("o1"), Ok("o2")]);
    let sent = chat.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1].0, sent[0].0);
    assert!(sent[1].1.contains("two"), "{sent:?}");
    assert!(sent[1].1.contains("/work/a.png"), "{sent:?}");
    assert_eq!(chat.box_text(), "mine");
    chat.go(0);
    assert_eq!(chat.box_text(), "");
    chat.act(|view, _| assert!(view.attached(&row).is_empty()));
}

#[gpui::test]
fn text_the_app_handles_stays_when_another_session_is_open(cx: &mut TestAppContext) {
    for text in ["/nosuchcommand", "/chrome", "/help"] {
        let mut chat = open(cx);
        chat.act(|view, cx| view.stop(cx));
        chat.enter(text);
        chat.go(1);
        chat.answer(&[]);
        assert_eq!(chat.ops(), ["session.interrupt"], "{text}");
        assert_eq!(chat.error(), None, "{text}");
        chat.go(0);
        assert_eq!(chat.box_text(), text);
        chat.act(|view, cx| view.stop(cx));
    }
}

#[gpui::test]
fn an_unknown_command_is_asked_about_when_the_session_is_free(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("/nosuchcommand");
    chat.answer(&[]);
    assert_eq!(chat.ops(), ["session.interrupt"]);
    assert_eq!(chat.box_text(), "/nosuchcommand");
    chat.act(|view, _| assert!(view.tools.unknown_slash.is_some()));
}

#[gpui::test]
fn send_anyway_while_busy_still_sends_when_free(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("/nosuchcommand");
    chat.act(|view, cx| view.stop(cx));
    chat.act(|view, cx| view.send_anyway(cx));
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), ["/nosuchcommand"]);
}

fn hand_off_to_antigravity(chat: &mut Chat, name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("nl-handoff-{name}-{}", std::process::id()));
    std::fs::create_dir_all(base.join("antigravity")).unwrap();
    std::fs::write(
        base.join("antigravity/antigravity_state.pbtxt"),
        "installation_uuid: \"00000000-0000-0000-0000-000000000000\"\n",
    )
    .unwrap();
    let (row, dir) = (chat.row(0), base.join("antigravity-cli"));
    chat.act(|view, _| {
        view.root.antigravity_dir = dir;
        view.tools.agy_channel = "remote".to_owned();
        view.tools.agy_remote_in = "browser".to_owned();
        for session in view.sessions.iter_mut().filter(|s| s.agent.id == row) {
            session.tool = Tool::Antigravity;
        }
    });
    base
}

#[gpui::test]
fn a_marked_antigravity_text_is_handed_over_and_not_sent(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let base = hand_off_to_antigravity(&mut chat, "open");
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.settle(&[]);
    std::fs::remove_dir_all(base).unwrap();
    assert_eq!(chat.texts(), Vec::<String>::new());
    let copied = chat.window.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("two"));
}

#[gpui::test]
fn a_marked_antigravity_text_stays_when_another_session_is_open(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let base = hand_off_to_antigravity(&mut chat, "other");
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.go(1);
    chat.settle(&[]);
    std::fs::remove_dir_all(base).unwrap();
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert!(chat.window.read_from_clipboard().is_none());
    chat.go(0);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_refusal_at_send_time_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let row = chat.row(0);
    chat.act(|view, _| {
        for session in view.sessions.iter_mut().filter(|s| s.agent.id == row) {
            session.agent.label = crate::chat::markers::EXITED.to_owned();
        }
    });
    chat.settle(&["o1", "o2"]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two");
    assert_eq!(
        chat.note(),
        Some((row, notchling_locale::chat::session_exited()))
    );
}

fn stall(chat: &mut Chat) {
    stalled(chat);
    chat.act(|view, cx| view.retry_stalled(cx));
}

fn stalled(chat: &mut Chat) {
    chat.act(|view, _| {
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
    });
}

#[gpui::test]
fn a_message_entered_during_a_retry_follows_the_retried_one(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    stall(&mut chat);
    chat.enter("two");
    chat.answer(&[]);
    assert_eq!(chat.ops(), ["session.interrupt"]);
    assert_eq!(chat.box_text(), "two");
    for outbox in ["o1", "o2"] {
        chat.answers.send(Ok(json!({"outboxId": outbox}))).unwrap();
    }
    chat.pass(1500);
    assert_eq!(chat.texts(), ["stalled", "two"]);
}

#[gpui::test]
fn a_failed_retry_puts_the_prompt_in_front_of_a_marked_text(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    stall(&mut chat);
    chat.enter("two");
    chat.answer(&[]);
    chat.answers.send(Err("That failed.".to_owned())).unwrap();
    chat.pass(1500);
    assert_eq!(chat.texts(), ["stalled"]);
    assert_eq!(chat.box_text(), "stalled\n\ntwo");
}

#[gpui::test]
fn a_failed_stop_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.failing.lock().unwrap().push("session.interrupt");
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert_eq!(chat.box_text(), "two");
    assert_eq!(chat.error().as_deref(), Some("That failed."));
}

#[gpui::test]
fn a_session_that_never_started_keeps_the_text_and_sends_nothing(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.mark_starting("first");
    chat.enter("two");
    assert_eq!(chat.box_text(), "two");
    let row = chat.row(0);
    chat.act(|view, cx| {
        view.tools.live.unstarted.insert(row, "No.".to_owned());
        view.follow_starting_drafts(cx);
    });
    chat.answer(&[]);
    assert_eq!(chat.box_text(), "first\n\ntwo");
    assert_eq!(chat.sent(), Vec::new());
}

#[gpui::test]
fn enter_while_a_session_is_removed_keeps_the_text_and_says_why(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let row = chat.row(0);
    let removing = chat.act(|view, _| view.tools.gate.start(&row, Job::Remove));
    chat.enter("two");
    assert_eq!(chat.box_text(), "two");
    assert_eq!(
        chat.note(),
        Some((row, notchling_locale::chat::session_action_busy()))
    );
    chat.act(|view, _| view.tools.gate.end(removing));
    chat.answer(&[]);
    assert_eq!(chat.sent(), Vec::new());
    chat.act(|view, cx| view.send_text(cx));
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), ["two"]);
    assert_eq!(chat.note(), None);
}

#[gpui::test]
fn a_marked_text_stays_when_the_session_is_being_removed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let row = chat.row(0);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    chat.act(|view, _| view.tools.gate.start(&row, Job::Remove));
    chat.settle(&[]);
    assert_eq!(chat.sent(), Vec::new());
    assert_eq!(chat.box_text(), "two");
    assert_eq!(
        chat.note(),
        Some((row, notchling_locale::chat::session_action_busy()))
    );
}

#[gpui::test]
fn a_bots_new_chat_goes_before_the_message(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let row = "bot:personal/helper/0".to_owned();
    chat.act(|view, cx| {
        let mut session = view.selected_session().unwrap().clone();
        session.agent.id = row.clone();
        session.agent.at_prompt = true;
        view.sessions.insert(0, session.clone());
        view.selected = Some(row.clone());
        crate::chat::view::tool::adapter(&session).pick(view, "bot-conversation", "new-chat", cx);
    });
    chat.enter("two");
    assert_eq!(chat.box_text(), "two");
    chat.settle(&[]);
    assert_eq!(chat.asked_the_bot(), ["bots.chat.new", "bots.say"]);
}

#[gpui::test]
fn closing_chat_keeps_a_marked_text_in_its_draft_and_sends_nothing(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    let row = chat.row(0);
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
fn stop_goes_out_while_a_reply_is_unanswered(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.act(|view, cx| view.stop(cx));
    let row = chat.row(0);
    chat.act(|view, _| {
        assert!(view.tools.gate.flying(&row, &[Job::Reply]));
        assert!(view.tools.gate.flying(&row, &[Job::Stop]));
    });
    chat.answer(&[Ok("o1")]);
    let ops = chat.ops();
    assert!(ops.iter().any(|op| op == "session.interrupt"), "{ops:?}");
}

#[path = "reply_order_review_tests.rs"]
mod review;

#[path = "outbox_edit_words_tests.rs"]
mod edit_words;

#[path = "outbox_edit_table_tests.rs"]
mod edit_table;

#[path = "outbox_edit_restart_tests.rs"]
mod edit_restart;

#[path = "outbox_edit_unanswered_tests.rs"]
mod edit_unanswered;

#[path = "outbox_take_back_tests.rs"]
mod take_back;
