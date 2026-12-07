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

struct Fake(Calls, String, Option<&'static str>);

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.0.lock().unwrap().push((op.to_owned(), args.clone()));
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        match args.get("id").and_then(Value::as_str) {
            Some(id) => match self.2 {
                Some(state) if op.ends_with(".send") => Ok(json!({"id": id, "state": state})),
                _ => Ok(json!({"id": id})),
            },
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
    open_replying(cx, real, None)
}

fn open_replying(
    cx: &mut TestAppContext,
    real: &str,
    state: Option<&'static str>,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let transport = Fake(calls.clone(), real.to_owned(), state);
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

const TYPED: &str = "typed after sending";
const PICTURE: &str = "/tmp/dropped-after-send.png";

fn fill_draft_state(view: &mut ChatView, draft: &str) {
    use crate::chat::claude_picker::Hint;
    use crate::chat::remote::BringBack;
    use crate::tools::requests::Pick;
    let attached = crate::chat::drops::attachments_key(draft);
    view.tools.drafts.insert(draft.to_owned(), TYPED.to_owned());
    view.tools.drafts.insert(attached, PICTURE.to_owned());
    view.tools.picks.insert(draft.to_owned(), Pick::default());
    view.tools
        .queued
        .insert(draft.to_owned(), vec!["queued".to_owned()]);
    view.tools
        .starting
        .insert(draft.to_owned(), "starting".to_owned());
    view.tools
        .model_hints
        .insert(draft.to_owned(), Hint::new("m", None, 1));
    view.tools
        .effort_hints
        .insert(draft.to_owned(), Hint::new("high", None, 1));
    view.tools.stopping = Some((draft.to_owned(), 1));
    view.tools.retrying = Some((draft.to_owned(), 1));
    view.tools.bring_back = Some((draft.to_owned(), BringBack::Busy));
    view.tools.editing = Some(super::super::outbox_rows::Editing {
        chat_row: draft.to_owned(),
        outbox_id: "o1".into(),
        session: "s1".into(),
        before: String::new(),
        was: String::new(),
        round: 1,
        sending: false,
    });
}

fn under(view: &ChatView, id: &str) -> Vec<&'static str> {
    let key = crate::chat::drops::attachments_key(id);
    let tools = &view.tools;
    let held = [
        ("drafts", tools.drafts.contains_key(id)),
        ("attachments", tools.drafts.contains_key(&key)),
        ("picks", tools.picks.contains_key(id)),
        ("outgoing", tools.outgoing.contains_key(id)),
        ("queued", tools.queued.contains_key(id)),
        ("starting", tools.starting.contains_key(id)),
        ("model_hints", tools.model_hints.contains_key(id)),
        ("effort_hints", tools.effort_hints.contains_key(id)),
        (
            "stopping",
            tools.stopping.as_ref().is_some_and(|(r, _)| r == id),
        ),
        (
            "retrying",
            tools.retrying.as_ref().is_some_and(|(r, _)| r == id),
        ),
        (
            "bring_back",
            tools.bring_back.as_ref().is_some_and(|(r, _)| r == id),
        ),
        (
            "editing",
            tools.editing.as_ref().is_some_and(|e| e.chat_row == id),
        ),
    ];
    held.into_iter()
        .filter_map(|(name, has)| has.then_some(name))
        .collect()
}

#[gpui::test]
fn adopting_a_new_session_moves_all_of_its_draft_state(cx: &mut TestAppContext) {
    let case = &CASES[2];
    let (chat, mut window, _calls) = open(cx, case.real);
    let scratch = crate::testutil::Scratch::new("adopt-all-state");
    let dir = scratch.path().join("notchling");
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            fill_draft_state(view, &draft);
            crate::chat::drafts::put(&dir, &draft, TYPED).unwrap();
            crate::chat::drafts::put(&dir, &crate::chat::drops::attachments_key(&draft), PICTURE)
                .unwrap();
        })
    });
    let real = real_row(&chat, &mut window, &draft, case.real);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut loader = crate::chat::loader::Loader::new(view.root.clone());
            let mut loaded = loader.load(None, crate::chat::view::now_ms());
            loaded.sessions.push(real);
            let kept = view.root.clone();
            view.root.data_dir = dir.clone();
            view.root.fixture = None;
            view.apply(Some(draft.clone()), loader, loaded, cx);
            view.root = kept;
        })
    });
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.selected.as_deref(), Some(case.real));
        assert_eq!(under(view, &draft), Vec::<&str>::new());
        let key = crate::chat::drops::attachments_key(case.real);
        assert_eq!(view.tools.draft(case.real), TYPED);
        assert_eq!(view.tools.draft(&key), PICTURE);
        assert_eq!(view.tools.resolved(&draft), case.real);
        assert!(view.tools.picks.contains_key(case.real));
        assert!(view.tools.outgoing.contains_key(case.real));
        assert!(view.tools.queued.contains_key(case.real));
        assert!(view.tools.model_hints.contains_key(case.real));
        assert!(view.tools.effort_hints.contains_key(case.real));
        assert!(view
            .tools
            .stopping
            .as_ref()
            .is_some_and(|(r, _)| r == case.real));
        assert!(view
            .tools
            .editing
            .as_ref()
            .is_some_and(|e| e.chat_row == case.real));
        assert!(view
            .tools
            .retrying
            .as_ref()
            .is_some_and(|(r, _)| r == case.real));
        assert!(view
            .tools
            .bring_back
            .as_ref()
            .is_some_and(|(r, _)| r == case.real));
        assert!(!view.tools.starting.contains_key(case.real));
        let saved = crate::chat::drafts::load(&dir);
        assert_eq!(saved.get(case.real).map(String::as_str), Some(TYPED));
        assert_eq!(saved.get(&key).map(String::as_str), Some(PICTURE));
        assert!(
            !saved.contains_key(&draft),
            "the draft-keyed file is removed"
        );
        assert!(!saved.contains_key(&crate::chat::drops::attachments_key(&draft)));
        assert!(!cx.global::<super::SavedDrafts>().0.contains_key(&draft));
    });
}

#[gpui::test]
fn a_second_send_in_the_window_queues_under_the_real_id(cx: &mut TestAppContext) {
    let case = &CASES[0];
    let (chat, mut window, calls) = open_replying(cx, case.real, Some("queued"));
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    send(&chat, &mut window, SECOND);
    assert_eq!(sent_ids(&calls).last().map(String::as_str), Some(case.real));
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(
            view.tools.queued.contains_key(case.real),
            "{:?}",
            view.tools.queued
        );
        assert!(!view.tools.queued.contains_key(&draft));
    });
}

#[gpui::test]
fn a_reply_that_lands_after_adoption_settles_on_the_real_id(cx: &mut TestAppContext) {
    let case = &CASES[2];
    let (chat, mut window, _calls) = open(cx, case.real);
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    let real = real_row(&chat, &mut window, &draft, case.real);
    refresh(&chat, &mut window, Some(draft.clone()), Some(real));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.tools
                .drafts
                .insert(case.real.to_owned(), "typed".to_owned());
            view.tools.outgoing.insert(
                case.real.to_owned(),
                vec![crate::chat::outgoing::Outgoing::new(
                    "late",
                    &view.conversation,
                    crate::chat::view::now_ms(),
                )],
            );
            let failure = crate::actions::SendFailure {
                message: "no luck".to_owned(),
                data: None,
            };
            view.finish_send(
                draft.clone(),
                "late".to_owned(),
                true,
                false,
                Err(failure),
                cx,
            );
            assert_eq!(view.tools.draft(case.real), "late\n\ntyped");
            assert!(view.tools.outgoing.get(case.real).is_none_or(Vec::is_empty));
            assert_eq!(under(view, &draft), Vec::<&str>::new());
        })
    });
}

#[gpui::test]
fn removing_a_pending_row_drops_its_draft_at_once(cx: &mut TestAppContext) {
    for case in &CASES {
        let (chat, mut window, _calls) = open(cx, case.real);
        let draft = start(&chat, &mut window, case);
        send(&chat, &mut window, FIRST);
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert!(!view.pending_agents.is_empty(), "{}", case.name);
            assert!(!view.new_drafts.is_empty(), "{}", case.name);
        });
        window.update(|_, cx| chat.update(cx, |view, cx| view.remove_row(draft.clone(), cx)));
        window.run_until_parked();
        window.update(|_, cx| {
            let view = chat.read(cx);
            assert!(view.pending_agents.is_empty(), "{}", case.name);
            assert!(view.new_drafts.is_empty(), "{}", case.name);
        });
    }
}

#[gpui::test]
fn a_starting_reply_that_lands_after_adoption_does_not_block_send(cx: &mut TestAppContext) {
    let case = &CASES[0];
    let (chat, mut window, _calls) = open(cx, case.real);
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    let real = real_row(&chat, &mut window, &draft, case.real);
    refresh(&chat, &mut window, Some(draft.clone()), Some(real));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let reply = json!({"id": case.real, "state": "starting"});
            view.finish_send(draft.clone(), "late".to_owned(), true, true, Ok(reply), cx);
            assert!(view.tools.starting.is_empty(), "{:?}", view.tools.starting);
        })
    });
}

#[gpui::test]
fn adoption_merges_queued_and_outgoing_under_both_keys(cx: &mut TestAppContext) {
    let case = &CASES[0];
    let (chat, mut window, _calls) = open(cx, case.real);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            let out = |text: &str| {
                crate::chat::outgoing::Outgoing::new(
                    text,
                    &view.conversation,
                    crate::chat::view::now_ms(),
                )
            };
            let (a, b) = (out("a"), out("b"));
            view.tools.queued.insert("d".into(), vec!["a".into()]);
            view.tools.queued.insert("r".into(), vec!["b".into()]);
            view.tools.outgoing.insert("d".into(), vec![a]);
            view.tools.outgoing.insert("r".into(), vec![b]);
            view.tools.rekey("d", "r");
            assert_eq!(view.tools.queued["r"], vec!["a", "b"]);
            let texts: Vec<_> = view.tools.outgoing["r"]
                .iter()
                .map(|o| o.text.as_str())
                .collect();
            assert_eq!(texts, vec!["a", "b"]);
            assert!(!view.tools.queued.contains_key("d"));
            assert!(!view.tools.outgoing.contains_key("d"));
        })
    });
}

#[gpui::test]
fn a_draft_adopted_while_another_row_is_selected_keeps_its_state(cx: &mut TestAppContext) {
    let case = &CASES[0];
    let (chat, mut window, _calls) = open(cx, case.real);
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    let other = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let other = view
                .sessions
                .iter()
                .find(|s| s.agent.id != draft)
                .map(|s| s.agent.id.clone())
                .expect("another row");
            view.pending_agents.clear();
            fill_draft_state(view, &draft);
            view.select(&other, cx);
            view.tools.starting.insert(draft.clone(), "x".into());
            view.tools
                .live
                .named
                .insert(draft.clone(), case.real.to_owned());
            view.follow_starting_drafts(cx);
            assert_eq!(view.pending_agents.len(), 1);
            assert_eq!(view.selected.as_deref(), Some(other.as_str()));
            other
        })
    });
    let real = real_row(&chat, &mut window, &draft, case.real);
    refresh(&chat, &mut window, Some(other.clone()), Some(real));
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.selected.as_deref(), Some(other.as_str()));
        assert_eq!(under(view, &draft), Vec::<&str>::new());
        assert_eq!(view.tools.draft(case.real), TYPED);
        assert!(view.tools.queued.contains_key(case.real));
    });
}

#[gpui::test]
fn removing_a_pending_row_forgets_its_own_state_and_follows_the_real_id(cx: &mut TestAppContext) {
    let case = &CASES[2];
    let (chat, mut window, calls) = open(cx, case.real);
    let scratch = crate::testutil::Scratch::new("remove-draft-state");
    let dir = scratch.path().join("notchling");
    let draft = start(&chat, &mut window, case);
    send(&chat, &mut window, FIRST);
    let real = real_row(&chat, &mut window, &draft, case.real);
    refresh(&chat, &mut window, Some(draft.clone()), Some(real));
    let attached = crate::chat::drops::attachments_key(case.real);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            assert_eq!(view.selected.as_deref(), Some(case.real));
            fill_draft_state(view, case.real);
            view.tools
                .adopted
                .insert(draft.clone(), case.real.to_owned());
            crate::chat::drafts::put(&dir, case.real, TYPED).unwrap();
            crate::chat::drafts::put(&dir, &attached, PICTURE).unwrap();
            view.root.data_dir = dir.clone();
            view.root.fixture = None;
        })
    });
    window.update(|_, cx| chat.update(cx, |view, cx| view.remove_row(draft.clone(), cx)));
    window.run_until_parked();
    assert!(reached(&calls, "session.remove", case.real));
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_ne!(view.selected.as_deref(), Some(case.real));
        assert_ne!(view.selected.as_deref(), Some(draft.as_str()));
        assert_eq!(under(view, case.real), Vec::<&str>::new());
        let saved = crate::chat::drafts::load(&dir);
        assert!(!saved.contains_key(case.real));
        assert!(!saved.contains_key(&attached));
    });
}
