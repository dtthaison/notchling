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

const SENT: &str = "hello from the box";

struct Gated {
    release: Mutex<Receiver<Result<Value, String>>>,
    calls: Mutex<Vec<String>>,
}

impl Transport for Gated {
    fn call(&self, op: &str, _args: Value) -> Result<Value, ClientError> {
        self.calls.lock().unwrap().push(op.to_owned());
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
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

fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<ChatView>,
    VisualTestContext,
    Sender<Result<Value, String>>,
) {
    let (tx, rx) = channel();
    let transport = Arc::new(Gated {
        release: Mutex::new(rx),
        calls: Mutex::new(Vec::new()),
    });
    struct Shared(Arc<Gated>);
    impl Transport for Shared {
        fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
            self.0.call(op, args)
        }
    }
    let actions = Arc::new(Actions::over(Box::new(Shared(transport))));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::new(DataRoot::fixture(&fixture), window, cx)
        })
    });
    window.run_until_parked();
    (chat, window.clone(), tx)
}

fn type_and_send(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let session = view.selected_session().unwrap().clone();
            view.tools.editor.update(cx, |e, cx| e.set_text(SENT, cx));
            view.dispatch(session, SENT.to_owned(), true, false, cx);
        })
    });
}

fn box_text(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> (String, String) {
    window.update(|_, cx| {
        let view = chat.read(cx);
        let id = view.selected.clone().unwrap();
        (
            view.tools.editor.read(cx).text().to_owned(),
            view.tools.draft(&id).to_owned(),
        )
    })
}

#[gpui::test]
fn the_box_stays_empty_while_the_send_is_in_flight_and_after_it_is_accepted(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, tx) = open(cx);
    type_and_send(&chat, &mut window);
    assert_eq!(box_text(&chat, &mut window), (String::new(), String::new()));
    tx.send(Ok(json!({"outboxId": "o1", "state": "queued"})))
        .unwrap();
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
    assert_eq!(box_text(&chat, &mut window), (String::new(), String::new()));
}

#[gpui::test]
fn a_failed_send_puts_the_text_back_with_the_reason(cx: &mut TestAppContext) {
    let (chat, mut window, tx) = open(cx);
    type_and_send(&chat, &mut window);
    tx.send(Err("The session is stopped.".into())).unwrap();
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
    assert_eq!(
        box_text(&chat, &mut window),
        (SENT.to_owned(), SENT.to_owned())
    );
    window.update(|_, cx| {
        assert_eq!(
            chat.read(cx).tools.error.as_deref(),
            Some("The session is stopped.")
        );
    });
}
