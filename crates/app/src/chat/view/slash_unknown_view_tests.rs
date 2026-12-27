#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::{topics, ApiError, ClientError, ErrorCode, Event};
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::accounts::model::CODEX;
use crate::actions::{Actions, Transport};
use crate::chat::data::{DataRoot, Session, Tool};
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Recording {
    calls: Calls,
    refusal: Option<&'static str>,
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
        match self.refusal {
            Some(why) if op == "session.command" => {
                Err(ClientError::Api(ApiError::new(ErrorCode::Failed, why)))
            }
            _ => Ok(json!({})),
        }
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, VisualTestContext, Calls) {
    open_refusing(cx, None)
}

fn open_refusing(
    cx: &mut TestAppContext,
    refusal: Option<&'static str>,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Recording {
        calls: calls.clone(),
        refusal,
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

fn open_agent_session(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = "notchling:s1".to_owned();
            agent.node = None;
            agent.config_dir = None;
            view.sessions.push(Session {
                agent,
                tool: Tool::Notchling,
                transcript: None,
            });
            view.selected = Some("notchling:s1".to_owned());
            cx.notify();
        })
    });
    settle(window);
}

fn commands_run(calls: &Calls) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "session.command")
        .map(|c| c.1.clone())
        .collect()
}

#[gpui::test]
fn compact_in_a_notchling_agent_chat_runs_the_compaction(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    open_agent_session(&chat, &mut window);
    type_text(&chat, &mut window, "/compact keep the tests");
    assert_eq!(
        commands_run(&calls),
        [json!({"id": "notchling:s1", "command": "/compact keep the tests"})]
    );
    assert!(sent(&calls).is_empty());
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(view.tools.unknown_slash.is_none());
        assert_eq!(view.tools.editor.read(cx).text(), "");
    });
}

#[gpui::test]
fn a_command_with_a_picker_names_the_picker_and_no_terminal_command(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    open_agent_session(&chat, &mut window);
    for (command, picker) in [
        ("/model b", "model picker"),
        ("/effort", "effort picker"),
        ("/mode plan", "mode picker"),
    ] {
        type_text(&chat, &mut window, command);
        let note = window.update(|_, cx| chat.read(cx).tools.command_note.clone());
        let note = note.unwrap_or_default();
        assert!(note.contains(picker), "{command}: {note}");
        assert!(!note.contains("notchling"), "{command}: {note}");
    }
    assert!(commands_run(&calls).is_empty());
    assert!(sent(&calls).is_empty());
}

#[gpui::test]
fn a_refused_compaction_puts_the_text_and_files_back(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open_refusing(cx, Some("not now"));
    open_agent_session(&chat, &mut window);
    let file = [PathBuf::from("/tmp/notes.txt")];
    window.update(|_, cx| chat.update(cx, |view, cx| view.set_attached("notchling:s1", &file, cx)));
    type_text(&chat, &mut window, "/compact keep the tests");
    assert_eq!(commands_run(&calls).len(), 1);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.error.as_deref(), Some("not now"));
        assert_eq!(view.tools.editor.read(cx).text(), "/compact keep the tests");
        assert_eq!(view.attached("notchling:s1"), file);
    });
}

#[gpui::test]
fn a_refused_compaction_leaves_what_was_typed_since(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open_refusing(cx, Some("not now"));
    open_agent_session(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("notchling:s1", "/compact".to_owned(), cx);
            view.send_text(cx);
            view.put_draft("notchling:s1", "something new".to_owned(), cx);
        })
    });
    settle(&mut window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.editor.read(cx).text(), "something new");
    });
}

fn daemon_says(chat: &Entity<ChatView>, window: &mut VisualTestContext, data: Value) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let event = topics::SESSION_CHANGED.to_owned();
            view.source.seed_event(Event { event, data });
            view.sync_tools(cx);
        })
    });
    settle(window);
}

fn said(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Option<String> {
    window.update(|_, cx| chat.read(cx).compact_failed_note())
}

#[gpui::test]
fn a_compaction_that_failed_is_said_in_its_chat(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx);
    open_agent_session(&chat, &mut window);
    let ended = |stop: &str, error: Option<&str>| {
        json!({"id": "notchling:s1", "row": null, "change": "compacted",
            "stop": stop, "compacted": false, "error": error})
    };
    daemon_says(
        &chat,
        &mut window,
        ended("end_turn", Some("The summary was cut off.")),
    );
    assert_eq!(
        said(&chat, &mut window),
        Some(t::chat::compact_failed("The summary was cut off."))
    );
    let again = json!({"id": "notchling:s1", "row": null, "change": "working", "kind": "compact"});
    daemon_says(&chat, &mut window, again);
    assert_eq!(said(&chat, &mut window), None);
    daemon_says(&chat, &mut window, ended("cancelled", None));
    assert_eq!(said(&chat, &mut window), None);
}
