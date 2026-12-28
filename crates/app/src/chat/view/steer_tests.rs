#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::outbox::Tool as OutboxTool;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::tools::notchling_agent::lease;
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use notchling_local_api::{ApiError, ClientError, ErrorCode, Event};
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::outbox_rows::status_line;
use super::super::ChatView;
use crate::acting::Request;
use crate::actions::{Actions, Transport};
use crate::chat::busy::Busy;
use crate::chat::composer::{action, Action};
use crate::chat::data::{DataRoot, Session, Tool};
use crate::chat::outbox::{hidden_by_bubbles, Bubble, Status};
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Hosting = Arc<Mutex<Option<Value>>>;
type Others = Arc<Mutex<std::collections::HashMap<String, Value>>>;

struct Recording {
    calls: Calls,
    fail: Option<(&'static str, &'static str)>,
    hosting: Hosting,
    others: Others,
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
        if op == "agent.state" {
            let id = args["id"].as_str().unwrap_or_default().to_owned();
            if let Some(state) = self.others.lock().unwrap().get(&id) {
                return Ok(state.clone());
            }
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
    let (chat, window, calls, hosting, _) = open_all(cx, root, fail, state);
    (chat, window, calls, hosting)
}

fn open_all(
    cx: &mut TestAppContext,
    root: Option<&Path>,
    fail: Option<(&'static str, &'static str)>,
    state: Option<Value>,
) -> (Entity<ChatView>, VisualTestContext, Calls, Hosting, Others) {
    let source = Arc::new(SessionSource::attached());
    open_with(cx, root, fail, state, source)
}

fn open_with(
    cx: &mut TestAppContext,
    root: Option<&Path>,
    fail: Option<(&'static str, &'static str)>,
    state: Option<Value>,
    source: Arc<SessionSource>,
) -> (Entity<ChatView>, VisualTestContext, Calls, Hosting, Others) {
    let calls: Calls = Arc::default();
    let hosting: Hosting = Arc::new(Mutex::new(state));
    let others: Others = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Recording {
        calls: calls.clone(),
        fail,
        hosting: hosting.clone(),
        others: others.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(
                DataRoot::fixture(root.unwrap_or(&fixture)),
                source,
                window,
                cx,
            )
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls, hosting, others)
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
    let take_back = Request::outbox_remove("o1", "n1", "go left");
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
                unheard: None,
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

fn reads_of(calls: &Calls, id: &str) -> usize {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, args)| op == "agent.state" && args["id"] == id)
        .count()
}

#[gpui::test]
fn stopping_a_row_that_is_not_selected_follows_that_row_and_leaves_the_selected_one_alone(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls, _, others) = open_all(cx, None, None, Some(hosted(true)));
    others
        .lock()
        .unwrap()
        .insert("notchling:other".into(), hosted(true));
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.peek_notchling_row("notchling:other", cx)
        })
    });
    settle(&mut window);
    window
        .update(|_, cx| chat.update(cx, |view, cx| view.stop_host_session("notchling:other", cx)));
    settle(&mut window);
    settle(&mut window);
    window.update(|_, cx| assert!(chat.read(cx).notchling_row_open("notchling:other")));
    others
        .lock()
        .unwrap()
        .insert("notchling:other".into(), hosted(false));
    for _ in 0..4 {
        settle(&mut window);
    }
    window.update(|_, cx| assert!(!chat.read(cx).notchling_row_open("notchling:other")));
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
    calls.lock().unwrap().clear();
    window.update(|_, cx| chat.update(cx, |view, cx| view.fetch_notchling("notchling:s1", 0, cx)));
    for _ in 0..4 {
        settle(&mut window);
    }
    assert_eq!(reads_of(&calls, "notchling:s1"), 0);
}

fn long_agent_root(tag: &str) -> crate::testutil::Scratch {
    let root = crate::testutil::Scratch::new(tag);
    let meta = r#"{"v":1,"t":"meta","id":"cc77aa11","cwd":"/tmp/work","endpoint":"proxy","model":"m-0","mode":"plan","ts":1796420001000}"#;
    let config =
        r#"{"v":1,"t":"config","ts":1796420002000,"model":"m-2","mode":"edits","effort":"high"}"#;
    let turn = r#"{"v":1,"t":"turn_start","ts":1796420003000,"turn":1}"#;
    let padding = r#"{"v":1,"t":"tool_result","ts":1796420004000,"call":"c1","text":"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"}"#;
    let mut text = format!("{meta}\n{config}\n{turn}\n");
    for _ in 0..4_000 {
        text.push_str(padding);
        text.push('\n');
    }
    text.push_str("{\"v\":1,\"t\":\"turn_end\",\"ts\":1796420005000,\"reason\":\"done\"}\n");
    root.write("notchling/agent/sessions/2026/12/05/cc77aa11.jsonl", &text);
    root
}

#[gpui::test]
fn details_and_pickers_show_a_config_older_than_the_tail_window(cx: &mut TestAppContext) {
    let root = long_agent_root("steer-long");
    let (chat, mut window, _calls, _) = open_hosting(cx, Some(root.path()), None, None);
    window.update(|_, cx| chat.update(cx, |view, cx| view.select("notchling:cc77aa11", cx)));
    for _ in 0..200 {
        settle(&mut window);
        let loaded = window.update(|_, cx| chat.read(cx).conversation.facts.model.is_some());
        if loaded {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    window.update(|_, cx| {
        let view = chat.read(cx);
        let shown: Vec<String> = super::super::inspector::model(view, cx)
            .i
            .facts
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        for word in [
            t::chat::fact_model("m-2"),
            t::chat::fact_mode("edits"),
            t::chat::fact_effort("high"),
        ] {
            assert!(shown.contains(&word), "{word} not in {shown:?}");
        }
    });
}

#[gpui::test]
fn edit_does_not_start_while_a_steer_is_in_flight(cx: &mut TestAppContext) {
    let source = Arc::new(SessionSource::attached());
    let (chat, mut window, _calls, _, _) =
        open_with(cx, None, None, Some(json!({})), source.clone());
    let row = selected(&chat, &mut window);
    let key = window.update(|_, cx| {
        chat.read(cx)
            .selected_session()
            .map(|s| (s.agent.outbox_key(), s.tool.name()))
            .unwrap()
    });
    source.seed_outbox(&[json!({
        "id": "o2", "session": key.0, "tool": "claude", "kind": "prompt",
        "text": "other", "state": "sending", "position": 2,
        "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
    })]);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.steer_text("o1", "n1", &row, "go left".to_owned(), cx);
            view.outbox_press("o2", crate::chat::outbox::Button::Edit, "", cx);
            assert!(view.tools.editing.is_none());
        })
    });
    settle(&mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.outbox_press("o2", crate::chat::outbox::Button::Edit, "", cx);
            assert!(view.tools.editing.is_some());
        })
    });
}

#[gpui::test]
fn coming_back_to_the_window_reads_the_host_again(cx: &mut TestAppContext) {
    let (chat, mut window, calls, hosting) = open_hosting(cx, None, None, Some(hosted(true)));
    select_agent(&chat, &mut window);
    refresh(&chat, &mut window);
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
    *hosting.lock().unwrap() = Some(hosted(false));
    calls.lock().unwrap().clear();
    window.update(|_, cx| chat.update(cx, |view, cx| view.notchling_activated(cx)));
    settle(&mut window);
    assert_eq!(state_reads(&calls), 1);
    assert_eq!(host_of(&chat, &mut window), Some((false, false, false)));
}

#[gpui::test]
fn another_row_never_cancels_the_selected_rows_answer(cx: &mut TestAppContext) {
    let (chat, mut window, calls, _, others) = open_all(cx, None, None, Some(hosted(true)));
    others
        .lock()
        .unwrap()
        .insert("notchling:other".into(), hosted(true));
    select_agent(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.refresh_notchling("notchling:s1", cx);
            view.refresh_notchling("notchling:other", cx);
        })
    });
    settle(&mut window);
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
    assert_eq!(reads_of(&calls, "notchling:s1"), 1);
    window.update(|_, cx| assert!(chat.read(cx).notchling_row_open("notchling:other")));
}

fn agent_session(group: AgentGroup) -> Session {
    Session {
        agent: Agent {
            id: "notchling:s1".into(),
            name: "list the devices".into(),
            project: "api".into(),
            cwd: "/srv/api".into(),
            group,
            label: String::new(),
            detail: None,
            since_ms: 1,
            target: AgentTarget::Resume {
                session_id: "s1".into(),
                cwd: "/srv/api".into(),
            },
            suggested_reply: None,
            transcript_path: None,
            host: "Notchling Agent".into(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        },
        tool: Tool::Notchling,
        transcript: None,
    }
}

fn show_agent(chat: &Entity<ChatView>, window: &mut VisualTestContext, group: AgentGroup) {
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            view.sessions.retain(|s| s.agent.id != "notchling:s1");
            view.sessions.push(agent_session(group));
            view.selected = Some("notchling:s1".into());
            view.loading = false;
            view.conversation = Arc::new(Conversation {
                items: vec![ChatItem {
                    id: "u1".into(),
                    kind: ItemKind::User {
                        text: "list the devices".into(),
                        images: 0,
                        merged: false,
                        pastes: Vec::new(),
                    },
                    date: None,
                }],
                turn_start: Some(crate::chat::view::now_ms() as f64 / 1000.0 - 26.0),
                ..Conversation::default()
            });
        })
    });
}

#[gpui::test]
fn a_working_agent_session_says_what_it_does_and_stops_from_the_reply_box(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(cx, None);
    show_agent(&chat, &mut window, AgentGroup::Working);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let line = view.activity_line().expect("the line over the reply box");
            assert_eq!(line.text, t::chat::thinking());
            assert!(line.stats.is_some(), "how long it works");
            assert_eq!(
                action(false, view.selected_working(), false, false),
                Action::Stop { dim: false }
            );
            view.stop(cx);
        })
    });
    settle(&mut window);
    let calls = calls.lock().unwrap().clone();
    let stop = Request::interrupt("notchling:s1");
    assert!(calls
        .iter()
        .any(|(op, args)| (op.as_str(), args) == (stop.op, &stop.args)));
}

#[gpui::test]
fn an_agent_session_that_waits_or_rests_has_no_working_line(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, None);
    for group in [AgentGroup::NeedsInput, AgentGroup::Completed] {
        show_agent(&chat, &mut window, group);
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert!(!view.selected_working());
            assert!(view.activity_line().is_none());
        });
    }
}

fn compacting_host() -> Value {
    json!({"id": "notchling:s1", "open": true, "working": true, "compacting": true, "options": [
        {"id": "mode", "name": "Mode", "current": "ask", "values": [
            {"value": "ask", "name": "Ask"}]}
    ]})
}

fn waiting_bubble() -> Bubble {
    Bubble {
        id: "o1".into(),
        text: "and the docs".into(),
        status: Status::Queued,
        buttons: Vec::new(),
        joined: 0,
    }
}

#[gpui::test]
fn a_compacting_agent_session_stops_and_says_why_a_message_waits(cx: &mut TestAppContext) {
    let (chat, mut window, calls, _) = open_hosting(cx, None, None, Some(compacting_host()));
    show_agent(&chat, &mut window, AgentGroup::Completed);
    refresh(&chat, &mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut bubbles = [waiting_bubble()];
            view.explain_busy(&mut bubbles);
            assert_eq!(bubbles[0].status, Status::Busy(Busy::Compacting));
            assert_eq!(
                status_line(&bubbles[0].status),
                t::chat::outbox_busy_compacting()
            );
            assert!(view.activity_line().is_none(), "no turn is running");
            let mut taken = [waiting_bubble()];
            taken[0].status = Status::QueuedInSession(OutboxTool::Notchling);
            view.explain_busy(&mut taken);
            assert_eq!(
                status_line(&taken[0].status),
                t::chat::outbox_in_queue_compacting(t::chat::outbox_tool_notchling()),
                "a message the host holds says what it waits for"
            );
            let queued = ["and the docs".to_string()];
            assert_eq!(hidden_by_bubbles(&queued, &taken), [0], "shown once");
            assert_eq!(
                action(false, view.selected_can_stop(), view.stopping(), false),
                Action::Stop { dim: false }
            );
            view.stop(cx);
            assert!(view.stopping(), "the button shows it was asked");
        })
    });
    settle(&mut window);
    let calls = calls.lock().unwrap().clone();
    let stop = Request::interrupt("notchling:s1");
    assert!(calls
        .iter()
        .any(|(op, args)| (op.as_str(), args) == (stop.op, &stop.args)));
}

fn changed(change: &str) -> Event {
    Event {
        event: "session.changed".into(),
        data: json!({"id": "notchling:s1", "session": "s1", "row": null, "change": change}),
    }
}

#[gpui::test]
fn a_change_to_an_agent_session_reads_its_state_again(cx: &mut TestAppContext) {
    let source = Arc::new(SessionSource::attached());
    let (chat, mut window, calls, hosting, _) =
        open_with(cx, None, None, Some(hosted(true)), source.clone());
    show_agent(&chat, &mut window, AgentGroup::Completed);
    refresh(&chat, &mut window);
    window.update(|_, cx| assert!(!chat.read(cx).selected_can_stop()));
    let reads = state_reads(&calls);
    source.seed_event(changed("chunk"));
    settle(&mut window);
    assert_eq!(state_reads(&calls), reads, "a chunk changes no state");
    *hosting.lock().unwrap() = Some(compacting_host());
    source.seed_event(changed("working"));
    settle(&mut window);
    settle(&mut window);
    assert_eq!(state_reads(&calls), reads + 1);
    window.update(|_, cx| assert!(chat.read(cx).selected_can_stop()));
    *hosting.lock().unwrap() = Some(hosted(true));
    source.seed_event(changed("compacted"));
    settle(&mut window);
    settle(&mut window);
    window.update(|_, cx| assert!(!chat.read(cx).selected_can_stop()));
}

fn open_agent(
    cx: &mut TestAppContext,
    state: Value,
    group: AgentGroup,
) -> (
    Entity<ChatView>,
    VisualTestContext,
    Calls,
    Hosting,
    Arc<SessionSource>,
) {
    let source = Arc::new(SessionSource::attached());
    let (chat, mut window, calls, hosting, _) =
        open_with(cx, None, None, Some(state), source.clone());
    show_agent(&chat, &mut window, group);
    refresh(&chat, &mut window);
    (chat, window, calls, hosting, source)
}

fn hear(source: &SessionSource, window: &mut VisualTestContext, changes: &[&str]) {
    for change in changes {
        source.seed_event(changed(change));
    }
    settle(window);
    settle(window);
}

#[gpui::test]
fn a_restart_of_the_daemon_reads_the_agent_state_again(cx: &mut TestAppContext) {
    let (chat, mut window, calls, hosting, source) =
        open_agent(cx, hosted(true), AgentGroup::Completed);
    hear(&source, &mut window, &["turn_ended"]);
    let reads = state_reads(&calls);
    *hosting.lock().unwrap() = None;
    source.seed_loss();
    hear(&source, &mut window, &[]);
    assert_eq!(state_reads(&calls), reads, "losing the daemon is no change");
    *hosting.lock().unwrap() = Some(hosted(true));
    source.seed_daemon(7);
    hear(&source, &mut window, &[]);
    assert_eq!(state_reads(&calls), reads + 1);
    assert_eq!(host_of(&chat, &mut window), Some((true, false, false)));
}

#[gpui::test]
fn a_compaction_gone_with_the_daemon_is_not_shown_after_the_restart(cx: &mut TestAppContext) {
    let (chat, mut window, _, hosting, source) =
        open_agent(cx, compacting_host(), AgentGroup::Completed);
    window.update(|_, cx| assert!(chat.read(cx).selected_compacting()));
    source.seed_loss();
    hear(&source, &mut window, &[]);
    *hosting.lock().unwrap() = Some(hosted(true));
    source.seed_daemon(7);
    hear(&source, &mut window, &[]);
    window.update(|_, cx| assert!(!chat.read(cx).selected_compacting()));
}

fn working_host() -> Value {
    json!({"id": "notchling:s1", "open": true, "working": true, "options": [
        {"id": "mode", "name": "Mode", "current": "ask", "values": [
            {"value": "ask", "name": "Ask"}]}
    ]})
}

fn interrupts(calls: &Calls) -> usize {
    let stop = Request::interrupt("notchling:s1");
    let calls = calls.lock().unwrap();
    calls
        .iter()
        .filter(|(op, args)| (op.as_str(), args) == (stop.op, &stop.args))
        .count()
}

fn press_stop(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            assert_eq!(
                action(false, view.selected_can_stop(), view.stopping(), false),
                Action::Stop { dim: false }
            );
            view.stop(cx);
            assert!(view.stopping(), "the button shows it was asked");
        })
    });
    settle(window);
}

#[gpui::test]
fn the_turn_after_a_stopped_compaction_can_be_stopped(cx: &mut TestAppContext) {
    let (chat, mut window, calls, hosting, source) =
        open_agent(cx, compacting_host(), AgentGroup::Completed);
    press_stop(&chat, &mut window);
    *hosting.lock().unwrap() = Some(working_host());
    show_agent(&chat, &mut window, AgentGroup::Working);
    hear(&source, &mut window, &["compacted", "working"]);
    press_stop(&chat, &mut window);
    assert_eq!(interrupts(&calls), 2);
}

#[gpui::test]
fn the_queued_turn_after_a_stopped_turn_can_be_stopped(cx: &mut TestAppContext) {
    let (chat, mut window, calls, _, source) = open_agent(cx, working_host(), AgentGroup::Working);
    press_stop(&chat, &mut window);
    hear(&source, &mut window, &["turn_ended", "working"]);
    press_stop(&chat, &mut window);
    assert_eq!(interrupts(&calls), 2);
}

#[gpui::test]
fn a_turn_that_ended_before_the_click_does_not_undo_the_stop(cx: &mut TestAppContext) {
    let (chat, mut window, _, _, source) = open_agent(cx, working_host(), AgentGroup::Working);
    source.seed_event(changed("turn_ended"));
    press_stop(&chat, &mut window);
    window.update(|_, cx| assert!(chat.read(cx).stopping()));
}

#[gpui::test]
fn a_stop_stays_shown_while_what_it_stops_still_runs(cx: &mut TestAppContext) {
    let (chat, mut window, _, _, source) = open_agent(cx, working_host(), AgentGroup::Working);
    press_stop(&chat, &mut window);
    hear(&source, &mut window, &["permission_gone", "config"]);
    window.update(|_, cx| assert!(chat.read(cx).stopping()));
}
