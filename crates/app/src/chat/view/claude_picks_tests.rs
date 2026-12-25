#![cfg(unix)]

use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use gpui::{AppContext, Context, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::{topics, ApiError, ClientError, ErrorCode, Event};
use serde_json::{json, Value};

use super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::claude_picker::{Kind, HINT_MS};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;
use crate::testutil::Scratch;

const SESSION: &str = "term-1";
const TRANSCRIPT: &str = "claude/projects/-work-app/term-1.jsonl";
const OPUS: &str = "claude-opus-5-5";
const SONNET: &str = "claude-sonnet-5-5";

#[derive(Default)]
struct Queues {
    replies: AtomicUsize,
    fails_from: Option<usize>,
    direct: bool,
}

impl Transport for Queues {
    fn call(&self, op: &str, _args: Value) -> Result<Value, ClientError> {
        match op {
            "daemon.status" => Ok(json!({"acting": true})),
            "session.reply" => {
                let n = self.replies.fetch_add(1, Ordering::SeqCst);
                if self.fails_from.is_some_and(|from| n >= from) {
                    return Err(ClientError::Api(ApiError::new(
                        ErrorCode::Failed,
                        "That failed.".to_owned(),
                    )));
                }
                Ok(if self.direct {
                    json!({"sent": true, "state": "sent"})
                } else {
                    json!({
                        "sent": true, "state": "queued", "waiting": 1,
                        "outboxId": format!("o{}", n + 1),
                    })
                })
            }
            _ => Ok(json!({})),
        }
    }
}

fn said(model: &str, effort: &str) -> String {
    let line = json!({
        "type": "assistant", "timestamp": "2026-11-08T08:00:01.000Z", "effort": effort,
        "message": {
            "role": "assistant", "model": model,
            "content": [{"type": "text", "text": "ok"}],
        },
    });
    format!("{line}\n")
}

fn world() -> Scratch {
    let scratch = Scratch::new("claude-picks");
    let asked = json!({
        "type": "user", "timestamp": "2026-11-08T08:00:00.000Z",
        "message": {"role": "user", "content": "hello"},
    });
    scratch.write(TRANSCRIPT, &format!("{asked}\n{}", said(OPUS, "medium")));
    scratch.write(
        "claude/jobs/aa11bb22/state.json",
        &json!({
            "state": "done", "sessionId": SESSION, "cwd": "/work/app", "name": "the picks",
            "updatedAt": "2026-11-08T08:00:00.000Z", "linkScanPath": TRANSCRIPT,
        })
        .to_string(),
    );
    scratch
}

struct Chat {
    view: Entity<ChatView>,
    window: VisualTestContext,
    transcript: PathBuf,
    _world: Scratch,
}

impl Chat {
    fn act<R>(&mut self, act: impl FnOnce(&mut ChatView, &mut Context<ChatView>) -> R) -> R {
        let view = self.view.clone();
        self.window
            .update(|_, cx| view.update(cx, |view, cx| act(view, cx)))
    }

    fn pick(&mut self, kind: Kind, value: &str) {
        self.act(|view, cx| view.pick_claude(kind, value, cx));
        self.window.run_until_parked();
    }

    fn fact(&mut self, model: &str, effort: &str) {
        std::fs::OpenOptions::new()
            .append(true)
            .open(&self.transcript)
            .and_then(|mut file| file.write_all(said(model, effort).as_bytes()))
            .expect("appended");
        self.act(|view, cx| view.reload_now(cx));
        self.window.run_until_parked();
        let facts = self.act(|view, _| view.conversation.facts.clone());
        assert_eq!(facts.model.as_deref(), Some(model), "loaded");
        assert_eq!(facts.effort.as_deref(), Some(effort), "loaded");
    }

    fn labels(&mut self) -> (Option<String>, Option<String>) {
        self.act(|view, _| {
            (
                view.claude_model().map(str::to_owned),
                view.claude_effort().map(str::to_owned),
            )
        })
    }

    fn model(&mut self) -> Option<String> {
        self.labels().0
    }

    fn effort(&mut self) -> Option<String> {
        self.labels().1
    }

    fn rows(&mut self, rows: &[(&str, &str, &str)]) {
        self.act(|view, cx| {
            let key = view.selected_session().unwrap().agent.outbox_key();
            let rows: Vec<Value> = rows
                .iter()
                .enumerate()
                .map(|(at, (id, state, text))| {
                    json!({
                        "id": id, "session": key, "tool": "claude", "kind": "command",
                        "text": text, "state": state, "position": at + 1,
                        "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
                    })
                })
                .collect();
            view.source.seed_outbox(&rows);
            view.sync_tools(cx);
        });
    }

    fn row(&mut self, state: &str, text: &str) {
        self.rows(&[("o1", state, text)]);
    }

    fn gone(&mut self, id: &str, why: &str) {
        self.act(|view, cx| {
            let key = view.selected_session().unwrap().agent.outbox_key();
            view.source.seed_event(Event {
                event: topics::OUTBOX_REMOVED.to_owned(),
                data: json!({"id": id, "session": key, "why": why}),
            });
            view.sync_tools(cx);
        });
    }

    fn removed(&mut self, why: &str) {
        self.gone("o1", why);
    }

    fn long_after(&mut self) {
        self.act(|view, _| {
            for hint in view
                .tools
                .model_hints
                .values_mut()
                .chain(view.tools.effort_hints.values_mut())
                .flat_map(|picks| picks.list.iter_mut())
            {
                hint.since_ms = hint.since_ms.map(|since| since - HINT_MS * 10);
            }
        });
    }

    fn tick(&mut self) {
        self.act(|view, cx| view.tick(cx));
        self.window.run_until_parked();
    }
}

fn open_with(cx: &mut TestAppContext, queues: Queues) -> Chat {
    let actions = Arc::new(Actions::over(Box::new(queues)));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let scratch = world();
    let root = DataRoot::fixture(scratch.path());
    let view = window.update(|window, cx| {
        cx.new(|cx| {
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(root, source, window, cx)
        })
    });
    window.run_until_parked();
    let mut chat = Chat {
        view,
        window: window.clone(),
        transcript: scratch.path().join(TRANSCRIPT),
        _world: scratch,
    };
    let ready = chat.act(|view, cx| {
        view.select(SESSION, cx);
        view.composer_control(cx).enabled
    });
    assert!(ready, "a session that takes replies");
    chat.window.run_until_parked();
    assert_eq!(
        chat.labels(),
        (Some(OPUS.to_owned()), Some("medium".to_owned()))
    );
    chat
}

fn open(cx: &mut TestAppContext) -> Chat {
    open_with(cx, Queues::default())
}

fn picked_and_waiting(cx: &mut TestAppContext) -> Chat {
    let mut chat = open(cx);
    chat.pick(Kind::Effort, "high");
    chat.row("queued", "/effort high");
    chat.long_after();
    chat
}

fn picked_twice(chat: &mut Chat) {
    chat.pick(Kind::Effort, "high");
    chat.row("queued", "/effort high");
    chat.pick(Kind::Effort, "low");
}

const BOTH: [(&str, &str, &str); 2] = [
    ("o1", "queued", "/effort high"),
    ("o2", "queued", "/effort low"),
];

#[gpui::test]
fn a_pick_stays_while_its_message_waits(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    for state in [
        "queued", "waiting", "sending", "in_queue", "box", "unsure", "stopped",
    ] {
        chat.row(state, "/effort high");
        chat.long_after();
        assert_eq!(chat.effort().as_deref(), Some("high"), "{state}");
    }
}

#[gpui::test]
fn a_model_pick_stays_while_its_message_waits(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.pick(Kind::Model, SONNET);
    chat.row("waiting", "/model claude-sonnet-5-5");
    chat.long_after();
    assert_eq!(chat.model().as_deref(), Some(SONNET));
    chat.removed("removed");
    assert_eq!(chat.model().as_deref(), Some(OPUS));
}

#[gpui::test]
fn a_removed_pick_goes_back_to_the_fact(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.removed("removed");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_pick_that_cannot_be_delivered_goes_back_to_the_fact(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.row("gone", "/effort high");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_pick_whose_message_was_edited_goes_back_to_the_fact(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.row("queued", "/effort max");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_refused_pick_goes_back_to_the_fact(cx: &mut TestAppContext) {
    let mut chat = open_with(
        cx,
        Queues {
            fails_from: Some(0),
            ..Queues::default()
        },
    );
    chat.pick(Kind::Effort, "high");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_sent_pick_stays_until_the_transcript_says_it(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.removed("sent");
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.fact(OPUS, "max");
    assert_eq!(chat.effort().as_deref(), Some("max"));
}

#[gpui::test]
fn a_waiting_pick_gives_way_to_a_changed_fact(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.fact(OPUS, "low");
    assert_eq!(chat.effort().as_deref(), Some("low"));
    chat.fact(OPUS, "medium");
    assert_eq!(chat.effort().as_deref(), Some("medium"), "not back again");
}

#[gpui::test]
fn a_pick_that_runs_out_leaves_the_label_and_repaints_once(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.removed("sent");
    let repaints = Rc::new(Cell::new(0));
    let seen = repaints.clone();
    let view = chat.view.clone();
    let _watch = chat
        .window
        .update(|_, cx| cx.observe(&view, move |_, _| seen.set(seen.get() + 1)));
    chat.tick();
    chat.tick();
    let idle = repaints.get();
    chat.tick();
    assert_eq!(repaints.get(), idle, "nothing to repaint yet");
    assert_eq!(chat.effort().as_deref(), Some("high"));

    chat.long_after();
    assert_eq!(chat.effort().as_deref(), Some("medium"));
    chat.tick();
    assert_eq!(repaints.get(), idle + 1, "one repaint as it runs out");
    chat.tick();
    chat.tick();
    assert_eq!(repaints.get(), idle + 1, "and no more");
}

#[gpui::test]
fn a_confirmed_pick_does_not_come_back(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.removed("sent");
    chat.fact(OPUS, "high");
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.fact(OPUS, "medium");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn the_newest_of_two_picks_stays_as_the_first_is_confirmed(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    picked_twice(&mut chat);
    chat.rows(&BOTH);
    assert_eq!(chat.effort().as_deref(), Some("low"));
    chat.gone("o1", "sent");
    chat.rows(&BOTH[1..]);
    chat.fact(OPUS, "high");
    chat.long_after();
    assert_eq!(chat.effort().as_deref(), Some("low"));
    chat.gone("o2", "sent");
    chat.fact(OPUS, "low");
    assert_eq!(chat.effort().as_deref(), Some("low"));
    chat.fact(OPUS, "medium");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_dropped_second_pick_leaves_the_confirmed_first(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    picked_twice(&mut chat);
    chat.rows(&BOTH);
    chat.gone("o1", "sent");
    chat.fact(OPUS, "high");
    chat.gone("o2", "removed");
    assert_eq!(chat.effort().as_deref(), Some("high"));
}

#[gpui::test]
fn a_removed_second_pick_goes_back_to_the_waiting_first(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    picked_twice(&mut chat);
    chat.rows(&BOTH);
    chat.long_after();
    chat.gone("o2", "removed");
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.gone("o1", "removed");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_refused_second_pick_goes_back_to_the_waiting_first(cx: &mut TestAppContext) {
    let mut chat = open_with(
        cx,
        Queues {
            fails_from: Some(1),
            ..Queues::default()
        },
    );
    picked_twice(&mut chat);
    chat.long_after();
    assert_eq!(chat.effort().as_deref(), Some("high"));
}

fn pick_while_loading(chat: &mut Chat, kind: Kind, value: &str) {
    chat.act(|view, cx| {
        view.selected = None;
        view.select(SESSION, cx);
        assert_eq!(view.conversation.facts.effort, None, "still loading");
        view.pick_claude(kind, value, cx);
    });
    chat.window.run_until_parked();
}

#[gpui::test]
fn a_pick_made_while_the_conversation_loads_stays(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    pick_while_loading(&mut chat, Kind::Effort, "high");
    assert_eq!(chat.effort().as_deref(), Some("high"));
    pick_while_loading(&mut chat, Kind::Model, SONNET);
    assert_eq!(chat.model().as_deref(), Some(SONNET));
    chat.fact(OPUS, "low");
    assert_eq!(chat.effort().as_deref(), Some("low"));
}

#[gpui::test]
fn a_reply_without_an_outbox_id_gives_the_pick_its_time(cx: &mut TestAppContext) {
    let mut chat = open_with(
        cx,
        Queues {
            direct: true,
            ..Queues::default()
        },
    );
    chat.pick(Kind::Effort, "high");
    chat.tick();
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.long_after();
    chat.tick();
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}
