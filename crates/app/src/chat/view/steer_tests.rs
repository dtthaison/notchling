#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use super::super::ChatView;
use crate::acting::Request;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Recording {
    calls: Calls,
    fail: Option<(&'static str, &'static str)>,
}

impl Transport for Recording {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        if op == "session.chrome" {
            return Ok(json!({}));
        }
        self.calls.lock().unwrap().push((op.to_owned(), args));
        match self.fail {
            Some((failing, message)) if failing == op => Err(ClientError::Api(ApiError::new(
                ErrorCode::Failed,
                message.to_owned(),
            ))),
            _ => Ok(json!({})),
        }
    }
}

fn open(
    cx: &mut TestAppContext,
    fail: Option<(&'static str, &'static str)>,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Recording {
        calls: calls.clone(),
        fail,
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(
                DataRoot::fixture(&fixture),
                Arc::new(SessionSource::attached()),
                window,
                cx,
            )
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

fn selected(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> String {
    window.update(|_, cx| chat.read(cx).selected.clone().unwrap())
}

fn steer(chat: &Entity<ChatView>, window: &mut VisualTestContext, row: &str) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.steer_text("o1", "n1", row, "go left".to_owned(), cx)
        })
    });
    settle(window);
}

fn ops(calls: &Calls) -> Vec<String> {
    calls.lock().unwrap().iter().map(|c| c.0.clone()).collect()
}

#[gpui::test]
fn steer_takes_the_message_back_then_resends_it_as_a_steer(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, None);
    let row = selected(&chat, &mut window);
    steer(&chat, &mut window, &row);
    let calls = calls.lock().unwrap().clone();
    let take_back = Request::outbox_remove("o1", "n1");
    let send = Request::send(&row, "go left").with_delivery("steer");
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0].0.as_str(), &calls[0].1),
        (take_back.op, &take_back.args)
    );
    assert_eq!((calls[1].0.as_str(), &calls[1].1), (send.op, &send.args));
    assert_eq!(calls[1].1["delivery"], json!("steer"));
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.error, None);
        assert_eq!(view.tools.draft(&row), "");
    });
}

#[gpui::test]
fn a_take_back_that_fails_resends_nothing_and_shows_why(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, Some(("outbox.remove", "Already delivered.")));
    let row = selected(&chat, &mut window);
    steer(&chat, &mut window, &row);
    assert_eq!(ops(&calls), vec!["outbox.remove".to_owned()]);
    window.update(|_, cx| {
        assert_eq!(
            chat.read(cx).tools.error.as_deref(),
            Some("Already delivered.")
        );
    });
}

#[gpui::test]
fn a_resend_that_fails_puts_the_message_back_in_the_box(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, Some(("session.send", "The session is stopped.")));
    let row = selected(&chat, &mut window);
    window.update(|_, cx| chat.update(cx, |view, cx| view.put_draft(&row, "later".to_owned(), cx)));
    steer(&chat, &mut window, &row);
    assert_eq!(
        ops(&calls),
        vec!["outbox.remove".to_owned(), "session.send".to_owned()]
    );
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.draft(&row), "go left\n\nlater");
        assert_eq!(view.tools.editor.read(cx).text(), "go left\n\nlater");
        assert_eq!(view.tools.error.as_deref(), Some("The session is stopped."));
    });
}

#[gpui::test]
fn stop_session_sends_a_stop_for_that_session(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, None);
    window.update(|_, cx| chat.update(cx, |view, cx| view.stop_host_session("notchling-s1", cx)));
    settle(&mut window);
    let calls = calls.lock().unwrap().clone();
    let stop = Request::stop("notchling-s1");
    assert_eq!((calls[0].0.as_str(), &calls[0].1), (stop.op, &stop.args));
    window.update(|_, cx| assert_eq!(chat.read(cx).tools.error, None));
}

#[gpui::test]
fn stop_session_shows_why_when_it_fails(cx: &mut TestAppContext) {
    let (chat, mut window, _calls) = open(cx, Some(("session.stop", "No such session.")));
    window.update(|_, cx| chat.update(cx, |view, cx| view.stop_host_session("notchling-s1", cx)));
    settle(&mut window);
    window.update(|_, cx| {
        assert_eq!(
            chat.read(cx).tools.error.as_deref(),
            Some("No such session.")
        );
    });
}
