#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::tools::notchling_agent::lease;
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::acting::Request;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Hosting = Arc<Mutex<Option<Value>>>;

struct Recording {
    calls: Calls,
    fail: Option<(&'static str, &'static str)>,
    hosting: Hosting,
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
        if op == "agent.state" {
            return match self.hosting.lock().unwrap().clone() {
                Some(state) => Ok(state),
                None => Err(ClientError::Api(ApiError::new(
                    ErrorCode::Failed,
                    "No answer.".to_owned(),
                ))),
            };
        }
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
    let (chat, window, calls, _) = open_hosting(cx, None, fail, Some(json!({})));
    (chat, window, calls)
}

fn open_hosting(
    cx: &mut TestAppContext,
    root: Option<&Path>,
    fail: Option<(&'static str, &'static str)>,
    state: Option<Value>,
) -> (Entity<ChatView>, VisualTestContext, Calls, Hosting) {
    let calls: Calls = Arc::default();
    let hosting: Hosting = Arc::new(Mutex::new(state));
    let actions = Arc::new(Actions::over(Box::new(Recording {
        calls: calls.clone(),
        fail,
        hosting: hosting.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(
                DataRoot::fixture(root.unwrap_or(&fixture)),
                Arc::new(SessionSource::attached()),
                window,
                cx,
            )
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls, hosting)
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

fn hosted(open: bool) -> Value {
    json!({"id": "notchling:s1", "open": open, "working": false, "options": [
        {"id": "mode", "name": "Mode", "current": "ask", "values": [
            {"value": "plan", "name": "Plan"}, {"value": "ask", "name": "Ask"}]}
    ]})
}

fn select_agent(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| chat.update(cx, |view, _| view.selected = Some("notchling:s1".into())));
}

fn host_of(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Option<(bool, bool, bool)> {
    window.update(|_, cx| {
        chat.read(cx)
            .notchling_host()
            .map(|host| (host.open, host.unavailable, host.terminal))
    })
}

fn refresh(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| chat.update(cx, |view, cx| view.refresh_notchling("notchling:s1", cx)));
    settle(window);
}

fn state_reads(calls: &Calls) -> usize {
    ops(calls).iter().filter(|op| *op == "agent.state").count()
}

#[gpui::test]
fn two_steer_clicks_before_the_first_ends_send_one_take_back(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, None);
    let row = selected(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.steer_text("o1", "n1", &row, "go left".to_owned(), cx);
            view.steer_text("o1", "n1", &row, "go left".to_owned(), cx);
        })
    });
    settle(&mut window);
    assert_eq!(
        ops(&calls),
        vec!["outbox.remove".to_owned(), "session.send".to_owned()]
    );
}

#[gpui::test]
fn steer_while_a_queued_message_is_open_for_editing_is_refused_and_loses_nothing(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls) = open(cx, Some(("session.send", "The session is stopped.")));
    let row = selected(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.tools.editing = Some(crate::chat::view::outbox_rows::Editing {
                chat_row: row.clone(),
                outbox_id: "o2".into(),
                session: "n1".into(),
                before: "kept".into(),
                was: "other".into(),
                round: 1,
                sending: false,
            });
            view.put_draft(&row, "other edited".to_owned(), cx);
        })
    });
    steer(&chat, &mut window, &row);
    assert!(ops(&calls)
        .iter()
        .all(|op| op != "outbox.remove" && op != "session.send"));
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.draft(&row), "other edited");
        assert_eq!(
            view.tools.error.as_deref(),
            Some(t::chat::steer_while_editing())
        );
    });
}

#[gpui::test]
fn picking_full_or_the_default_effort_sends_nothing(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, None);
    select_agent(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.set_notchling_option("mode", "full", cx);
            view.set_notchling_option("effort", "default", cx);
        })
    });
    settle(&mut window);
    assert!(ops(&calls).iter().all(|op| op != "agent.set_option"));
    window.update(|_, cx| assert!(chat.read(cx).tools.picker.is_none()));
}

#[gpui::test]
fn a_stop_that_is_still_closing_is_asked_again_until_the_host_is_gone(cx: &mut TestAppContext) {
    let (chat, mut window, calls, hosting) = open_hosting(cx, None, None, Some(hosted(true)));
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
    window.update(|_, cx| chat.update(cx, |view, cx| view.stop_host_session("notchling:s1", cx)));
    settle(&mut window);
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
    *hosting.lock().unwrap() = Some(hosted(false));
    for _ in 0..3 {
        settle(&mut window);
    }
    assert_eq!(host_of(&chat, &mut window), Some((false, false, false)));
    let reads = state_reads(&calls);
    for _ in 0..4 {
        settle(&mut window);
    }
    assert_eq!(state_reads(&calls), reads);
}

#[gpui::test]
fn a_host_that_never_closes_is_asked_a_few_times_and_no_more(cx: &mut TestAppContext) {
    let (chat, mut window, calls, _) = open_hosting(cx, None, None, Some(hosted(true)));
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    window.update(|_, cx| chat.update(cx, |view, cx| view.stop_host_session("notchling:s1", cx)));
    for _ in 0..30 {
        settle(&mut window);
    }
    assert!(state_reads(&calls) <= 2 + usize::from(crate::tools::agent_state::POLLS));
}

#[gpui::test]
fn a_state_that_cannot_be_read_is_unavailable_not_closed(cx: &mut TestAppContext) {
    let (chat, mut window, _calls, _) = open_hosting(cx, None, None, None);
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    assert_eq!(host_of(&chat, &mut window), Some((false, true, false)));
}

#[gpui::test]
fn a_terminal_that_holds_the_session_is_seen_even_when_the_state_cannot_be_read(
    cx: &mut TestAppContext,
) {
    let root = crate::testutil::Scratch::new("steer-lock");
    let home = crate::chat::notchling_list::home(&root.path().join("notchling"), true);
    let pid = std::process::id();
    let holder = lease::Holder {
        pid,
        start: lease::start_of(pid).unwrap_or_default(),
    };
    std::fs::create_dir_all(home.join("run")).unwrap();
    std::fs::write(lease::lock_path(&home, "s1"), lease::render(holder)).unwrap();
    let (chat, mut window, _calls, _) = open_hosting(cx, Some(root.path()), None, None);
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    assert_eq!(host_of(&chat, &mut window), Some((false, true, true)));
}

#[gpui::test]
fn a_remote_session_is_unavailable_without_asking_this_mac(cx: &mut TestAppContext) {
    let (chat, mut window, calls, _) = open_hosting(cx, None, None, Some(hosted(true)));
    window
        .update(|_, cx| chat.update(cx, |view, _| view.selected = Some("m1/notchling:s1".into())));
    window
        .update(|_, cx| chat.update(cx, |view, cx| view.refresh_notchling("m1/notchling:s1", cx)));
    settle(&mut window);
    assert_eq!(state_reads(&calls), 0);
    assert_eq!(host_of(&chat, &mut window), Some((false, true, false)));
}

#[gpui::test]
fn the_row_menu_knows_whether_a_row_that_is_not_selected_is_open(cx: &mut TestAppContext) {
    let (chat, mut window, _calls, _) = open_hosting(cx, None, None, Some(hosted(true)));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            assert!(!view.notchling_row_open("notchling:other"));
            view.peek_notchling_row("notchling:other", cx);
        })
    });
    settle(&mut window);
    window.update(|_, cx| assert!(chat.read(cx).notchling_row_open("notchling:other")));
}
