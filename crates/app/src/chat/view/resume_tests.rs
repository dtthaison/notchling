#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::contract::SessionAction;
use notchling_local_api::{topics, ClientError, Event};
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Recording(Calls);

impl Transport for Recording {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        self.0.lock().unwrap().push((op.to_owned(), args));
        Ok(json!({}))
    }
}

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Recording(calls.clone()))));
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
    (chat, window, calls)
}

fn row(id: &str, label: &str, over: bool) -> Value {
    let mut row = json!({
        "id": id, "name": id, "project": "app", "cwd": "/w/app", "group": "completed",
        "label": label, "detail": null, "sinceMs": 1, "target": {"job": format!("job-{id}")},
        "suggestedReply": null, "transcriptPath": null, "host": "Background",
        "headless": false, "configDir": null, "command": null, "resumeSessionId": null
    });
    if over {
        row["jobOver"] = json!(true);
    }
    row
}

fn list(chat: &Entity<ChatView>, window: &mut VisualTestContext, rows: Vec<Value>) {
    let event = Event {
        event: topics::SESSIONS_CHANGED.to_owned(),
        data: Value::Array(rows),
    };
    window.update(|_, cx| chat.read(cx).source.seed_event(event));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.sync_tools(cx);
            view.reload_now(cx);
        })
    });
    settle(window);
}

fn resume(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str) -> Option<String> {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.tools.error = None;
            view.run_session_action(id, SessionAction::Resume, cx);
        })
    });
    settle(window);
    window.update(|_, cx| chat.read(cx).tools.error.clone())
}

fn resumed(calls: &Calls) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == "session.resume")
        .filter_map(|(_, args)| args["id"].as_str().map(str::to_owned))
        .collect()
}

#[gpui::test]
fn resume_reaches_the_daemon_for_a_background_job_that_has_ended(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    list(
        &chat,
        &mut window,
        vec![row("stopped", "Stopped", true), row("done", "Done", true)],
    );
    for id in ["stopped", "done"] {
        assert_eq!(resume(&chat, &mut window, id), None, "{id}");
    }
    assert_eq!(resumed(&calls), ["stopped", "done"]);
}

#[gpui::test]
fn resume_stays_greyed_out_with_the_reason_for_a_job_that_has_not_ended(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    list(
        &chat,
        &mut window,
        vec![row("idle", "Idle", false), row("failed", "Failed", false)],
    );
    assert_eq!(
        resume(&chat, &mut window, "idle").as_deref(),
        Some("This session is still running.")
    );
    assert_eq!(
        resume(&chat, &mut window, "failed").as_deref(),
        Some("A failed session can’t resume.")
    );
    assert_eq!(resumed(&calls), Vec::<String>::new());
}

#[gpui::test]
fn resume_says_when_nobody_can_tell_and_is_never_for_a_shell_job(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    let mut crashed = row("crashed", "Working", false);
    crashed["jobUnsure"] = json!(true);
    let mut shell = row("shell", "Done", false);
    shell["command"] = json!("npm test");
    list(&chat, &mut window, vec![crashed, shell]);
    assert_eq!(
        resume(&chat, &mut window, "crashed").as_deref(),
        Some("Notchling can't tell whether this session is still running.")
    );
    assert_ne!(
        resume(&chat, &mut window, "shell").as_deref(),
        Some("This session is still running.")
    );
    assert_eq!(resumed(&calls), Vec::<String>::new());
}

#[gpui::test]
fn resume_of_a_job_whose_conversation_went_on_says_so(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    let mut old = row("old", "Stopped", false);
    old["jobContinued"] = json!({"id": "new", "name": "lane copy"});
    list(&chat, &mut window, vec![old]);
    assert_eq!(
        resume(&chat, &mut window, "old").as_deref(),
        Some("This conversation continued in another session.")
    );
    assert_eq!(resumed(&calls), Vec::<String>::new());
}

#[gpui::test]
fn a_job_that_starts_again_loses_resume(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx);
    list(&chat, &mut window, vec![row("done", "Done", true)]);
    assert_eq!(resume(&chat, &mut window, "done"), None);
    list(&chat, &mut window, vec![row("done", "Done", false)]);
    assert!(resume(&chat, &mut window, "done").is_some());
    assert_eq!(resumed(&calls), ["done"]);
}
