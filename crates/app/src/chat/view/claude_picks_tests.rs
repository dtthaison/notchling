#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext, Context, Entity, TestAppContext, VisualTestContext};
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::{topics, ApiError, ClientError, ErrorCode, Event};
use serde_json::{json, Value};

use super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::claude_picker::{Kind, HINT_MS};
use crate::chat::data::{DataRoot, Tool};
use crate::mac::shell::AppActions;
use crate::phone::bridge::now_ms;
use crate::session_source::SessionSource;

struct Queues {
    fails: bool,
}

impl Transport for Queues {
    fn call(&self, op: &str, _args: Value) -> Result<Value, ClientError> {
        match op {
            "daemon.status" => Ok(json!({"acting": true})),
            "session.reply" if self.fails => Err(ClientError::Api(ApiError::new(
                ErrorCode::Failed,
                "That failed.".to_owned(),
            ))),
            "session.reply" => Ok(json!({
                "sent": true, "state": "queued", "waiting": 1, "outboxId": "o1",
            })),
            _ => Ok(json!({})),
        }
    }
}

struct Chat {
    view: Entity<ChatView>,
    window: VisualTestContext,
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
        let (model, effort) = (model.to_owned(), effort.to_owned());
        self.act(|view, _| {
            let mut conversation = Conversation::default();
            conversation.facts.model = Some(model);
            conversation.facts.effort = Some(effort);
            view.conversation = Arc::new(conversation);
        });
    }

    fn labels(&mut self) -> (Option<String>, Option<String>) {
        self.act(|view, cx| {
            view.conversation_state(cx, |s| s.drawn_ms = now_ms());
            (
                view.claude_model(cx).map(str::to_owned),
                view.claude_effort(cx).map(str::to_owned),
            )
        })
    }

    fn effort(&mut self) -> Option<String> {
        self.labels().1
    }

    fn row(&mut self, state: &str, text: &str) {
        let (state, text) = (state.to_owned(), text.to_owned());
        self.act(|view, cx| {
            let key = view.selected_session().unwrap().agent.outbox_key();
            view.source.seed_outbox(&[json!({
                "id": "o1", "session": key, "tool": "claude", "kind": "command",
                "text": text, "state": state, "position": 1,
                "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
            })]);
            view.sync_tools(cx);
        });
    }

    fn removed(&mut self, why: &str) {
        let why = why.to_owned();
        self.act(|view, cx| {
            let key = view.selected_session().unwrap().agent.outbox_key();
            view.source.seed_event(Event {
                event: topics::OUTBOX_REMOVED.to_owned(),
                data: json!({"id": "o1", "session": key, "why": why}),
            });
            view.sync_tools(cx);
        });
    }

    fn long_after(&mut self) {
        self.act(|view, _| {
            for hint in view
                .tools
                .model_hints
                .values_mut()
                .chain(view.tools.effort_hints.values_mut())
            {
                hint.at_ms -= HINT_MS * 10;
            }
        });
    }
}

fn open_with(cx: &mut TestAppContext, fails: bool) -> Chat {
    let actions = Arc::new(Actions::over(Box::new(Queues { fails })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let view = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    window.run_until_parked();
    let mut chat = Chat {
        view,
        window: window.clone(),
    };
    let found = chat.act(|view, cx| {
        let ids: Vec<String> = view.sessions.iter().map(|s| s.agent.id.clone()).collect();
        ids.into_iter().find(|id| {
            view.select(id, cx);
            view.selected.as_deref() == Some(id.as_str())
                && view.composer_control(cx).enabled
                && view
                    .selected_session()
                    .is_some_and(|s| s.tool == Tool::Claude)
        })
    });
    assert!(found.is_some(), "a session that takes replies");
    chat.window.run_until_parked();
    chat.fact("claude-opus-5-5", "medium");
    chat
}

fn open(cx: &mut TestAppContext) -> Chat {
    open_with(cx, false)
}

fn picked_and_waiting(cx: &mut TestAppContext) -> Chat {
    let mut chat = open(cx);
    chat.pick(Kind::Effort, "high");
    chat.fact("claude-opus-5-5", "medium");
    chat.row("queued", "/effort high");
    chat.long_after();
    chat
}

#[gpui::test]
fn a_pick_stays_while_its_message_waits(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    for state in ["queued", "waiting", "sending", "in_queue", "box", "stopped"] {
        chat.row(state, "/effort high");
        chat.long_after();
        assert_eq!(chat.effort().as_deref(), Some("high"), "{state}");
    }
}

#[gpui::test]
fn a_model_pick_stays_while_its_message_waits(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.pick(Kind::Model, "claude-sonnet-5-5");
    chat.fact("claude-opus-5-5", "medium");
    chat.row("waiting", "/model claude-sonnet-5-5");
    chat.long_after();
    assert_eq!(chat.labels().0.as_deref(), Some("claude-sonnet-5-5"));
    chat.removed("removed");
    assert_eq!(chat.labels().0.as_deref(), Some("claude-opus-5-5"));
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
    let mut chat = open_with(cx, true);
    chat.pick(Kind::Effort, "high");
    chat.fact("claude-opus-5-5", "medium");
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_sent_pick_stays_until_the_transcript_says_it(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.removed("sent");
    assert_eq!(chat.effort().as_deref(), Some("high"));
    chat.fact("claude-opus-5-5", "max");
    assert_eq!(chat.effort().as_deref(), Some("max"));
    chat.fact("claude-opus-5-5", "medium");
    chat.long_after();
    assert_eq!(chat.effort().as_deref(), Some("medium"));
}

#[gpui::test]
fn a_waiting_pick_gives_way_to_a_changed_fact(cx: &mut TestAppContext) {
    let mut chat = picked_and_waiting(cx);
    chat.fact("claude-opus-5-5", "low");
    assert_eq!(chat.effort().as_deref(), Some("low"));
}
