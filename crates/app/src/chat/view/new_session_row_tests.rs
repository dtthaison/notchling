#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::ClientError;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::data::{DataRoot, Session};
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

const FIRST: &str = "first message";
const SECOND: &str = "second message";

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Fake(Calls, String);

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.0.lock().unwrap().push((op.to_owned(), args.clone()));
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        match args.get("id").and_then(Value::as_str) {
            Some(id) => Ok(json!({"id": id})),
            None => Ok(json!({"id": self.1})),
        }
    }
}

struct Case {
    name: &'static str,
    provider: &'static str,
    real: &'static str,
    stop: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        name: "codex",
        provider: "codex",
        real: "codex:019a-new",
        stop: "codex.stop",
    },
    Case {
        name: "antigravity",
        provider: "antigravity",
        real: "agy:new-1",
        stop: "agy.cancel",
    },
    Case {
        name: "notchling",
        provider: "notchling",
        real: "notchling:5a8288cc",
        stop: "session.interrupt",
    },
];

fn open(cx: &mut TestAppContext, real: &str) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let transport = Fake(calls.clone(), real.to_owned());
    let actions = Arc::new(Actions::over(Box::new(transport)));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    window.run_until_parked();
    (chat, window.clone(), calls)
}

fn start(chat: &Entity<ChatView>, window: &mut VisualTestContext, case: &Case) -> String {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            if case.provider == "notchling" {
                view.show_started_agent(case.real, "/work/api", cx);
            } else {
                view.open_draft(case.provider, "/work/api", cx);
            }
            view.selected.clone().expect("the new row is selected")
        })
    })
}

fn send(chat: &Entity<ChatView>, window: &mut VisualTestContext, text: &str) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let session = view.selected_session().unwrap().clone();
            view.dispatch(session, text.to_owned(), true, cx);
        })
    });
    window.run_until_parked();
}

fn refresh(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    asked: Option<String>,
    real: Option<Session>,
) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut loader = crate::chat::loader::Loader::new(view.root.clone());
            let mut loaded = loader.load(None, crate::chat::view::now_ms());
            loaded.sessions.extend(real);
            view.apply(asked, loader, loaded, cx);
        })
    });
}

fn rows_named(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str) -> usize {
    window.update(|_, cx| {
        chat.read(cx)
            .sessions
            .iter()
            .filter(|s| s.agent.id == id)
            .count()
    })
}

fn real_row(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    draft: &str,
    id: &str,
) -> Session {
    let mut row = window.update(|_, cx| {
        chat.read(cx)
            .sessions
            .iter()
            .find(|s| s.agent.id == draft)
            .cloned()
            .expect("the pending row")
    });
    row.agent.id = id.to_owned();
    row
}

fn sent_ids(calls: &Calls) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op.ends_with(".send"))
        .map(|(_, args)| {
            args.get("id")
                .and_then(Value::as_str)
                .unwrap_or("(draft)")
                .to_owned()
        })
        .collect()
}

fn reached(calls: &Calls, op: &str, id: &str) -> bool {
    calls
        .lock()
        .unwrap()
        .iter()
        .any(|(o, args)| o == op && args["id"] == id)
}

#[gpui::test]
fn a_new_session_keeps_its_row_and_becomes_the_real_one_in_place(cx: &mut TestAppContext) {
    for case in &CASES {
        let (chat, mut window, calls) = open(cx, case.real);
        let draft = start(&chat, &mut window, case);
        assert_eq!(rows_named(&chat, &mut window, &draft), 1, "{}", case.name);

        send(&chat, &mut window, FIRST);
        for _ in 0..3 {
            refresh(&chat, &mut window, Some(draft.clone()), None);
        }
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert_eq!(
                view.selected.as_deref(),
                Some(draft.as_str()),
                "{}",
                case.name
            );
            assert_eq!(
                view.tools.outgoing.get(&draft).map_or(0, Vec::len),
                1,
                "{}: the first message shows as the user's turn",
                case.name
            );
        });
        assert_eq!(rows_named(&chat, &mut window, &draft), 1, "{}", case.name);

        send(&chat, &mut window, SECOND);
        let sent = sent_ids(&calls);
        assert_eq!(
            sent.last().map(String::as_str),
            Some(case.real),
            "{}: a second Send goes to the real session {sent:?}",
            case.name
        );

        let real = real_row(&chat, &mut window, &draft, case.real);
        refresh(&chat, &mut window, Some(draft.clone()), Some(real));
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert_eq!(view.selected.as_deref(), Some(case.real), "{}", case.name);
            assert!(view.pending_agents.is_empty(), "{}", case.name);
            assert!(
                view.tools
                    .outgoing
                    .get(case.real)
                    .is_some_and(|o| !o.is_empty()),
                "{}: the pending message moves with the row",
                case.name
            );
        });
        assert_eq!(rows_named(&chat, &mut window, &draft), 0, "{}", case.name);
        assert_eq!(
            rows_named(&chat, &mut window, case.real),
            1,
            "{}",
            case.name
        );
    }
}

#[gpui::test]
fn stop_remove_and_close_on_a_pending_row_reach_the_real_session(cx: &mut TestAppContext) {
    for case in &CASES {
        let (chat, mut window, calls) = open(cx, case.real);
        let draft = start(&chat, &mut window, case);
        send(&chat, &mut window, FIRST);

        window.update(|_, cx| chat.update(cx, |view, cx| view.stop(cx)));
        window.run_until_parked();
        assert!(
            reached(&calls, case.stop, case.real),
            "{} {:?}",
            case.name,
            calls.lock().unwrap()
        );

        window.update(|_, cx| chat.update(cx, |view, cx| view.remove_row(draft.clone(), cx)));
        window.run_until_parked();
        assert!(
            reached(&calls, "session.remove", case.real),
            "{}",
            case.name
        );

        window.update(|_, cx| chat.update(cx, |view, cx| view.close_rows(vec![draft.clone()], cx)));
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert!(view.pending_agents.is_empty(), "{}", case.name);
            assert!(view.new_drafts.is_empty(), "{}", case.name);
            assert_ne!(
                view.selected.as_deref(),
                Some(draft.as_str()),
                "{}",
                case.name
            );
        });
    }
}
