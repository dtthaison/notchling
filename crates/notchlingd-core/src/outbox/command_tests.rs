use crate::acting::Acting;
use crate::acting_ops_tests::{app, sessions, FakeRoom};
use crate::op_group::OpGroup;
use crate::outbox_ops::OutboxOps;
use crate::outbox_runners::{Back, Hosted};
use notchling_engine::outbox::OutboxStore;
use notchling_engine::sessions::Roots;
use notchling_engine::tools::notchling_agent::{Delivery, Route};
use notchling_engine::transcript::agent::landed::Landed;
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

struct Host;

impl Hosted for Host {
    fn known(&self, _id: &str) -> bool {
        true
    }
    fn working(&self, _id: &str) -> bool {
        false
    }
    fn open(&self, _id: &str) -> bool {
        true
    }
    fn answers(&self, _id: &str) -> bool {
        true
    }
    fn prompt(&self, _: &str, _: &str, _: &str, _: Delivery) -> Result<Route, ApiError> {
        Ok(Route::Prompt)
    }
    fn take_back(&self, _: &str, _: &str) -> Result<Back, ApiError> {
        Ok(Back::Absent)
    }
    fn landed(&self, _: &str, _: &str) -> Landed {
        Landed::No
    }
}

fn outbox() -> OutboxOps {
    let roots = Roots {
        main_dir: Path::new("nonexistent-719").join(".claude"),
        lanes_file: Path::new("nonexistent-719").join("lanes.json"),
    };
    let ops = OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(sessions())),
        roots,
        Arc::new(Acting::in_memory(true)),
        Arc::new(FakeRoom::default()),
        None,
    );
    ops.set_notchling(Arc::new(Host));
    ops
}

fn call(ops: &OutboxOps, op: &str, args: Value) -> Result<Value, ApiError> {
    ops.call(&app(), op, &args)
}

fn reason(error: &ApiError) -> String {
    error.data.as_ref().map_or_else(String::new, |data| {
        data["reason"].as_str().unwrap_or_default().to_string()
    })
}

#[test]
fn a_listed_command_that_is_not_a_message_is_never_queued_as_text() {
    let ops = outbox();
    for (id, text, why) in [
        ("codex:t1", "/review", "needs_terminal"),
        ("codex:t1", "/new", "app_action"),
        ("codex:t1", "/Delete", "app_action"),
        ("codex:t1", "  /exit", "app_action"),
        ("codex:t1", "/ diff", "needs_terminal"),
        ("notchling:n1", "/compact keep the tests", "use_command"),
        ("notchling:n1", "/mode plan", "use_command"),
        ("notchling:n1", "/todos", "needs_terminal"),
    ] {
        let refused = call(&ops, ops::SESSION_SEND, json!({"id": id, "text": text}))
            .expect_err(&format!("{id} {text}"));
        assert_eq!(reason(&refused), why, "{id} {text}: {}", refused.message);
    }
}

#[test]
fn other_words_behind_a_slash_are_still_sent() {
    let ops = outbox();
    let pathish = ["", "etc", "hosts is wrong"].join("/");
    for (id, text) in [
        ("codex:t1", "/approve c1"),
        ("codex:t1", pathish.as_str()),
        ("codex:t1", "Not a command: /review"),
        ("notchling:n1", "/approve c1"),
        ("antigravity:c1", "/goal ship it"),
    ] {
        call(&ops, ops::SESSION_SEND, json!({"id": id, "text": text}))
            .unwrap_or_else(|e| panic!("{id} {text}: {}", e.message));
    }
}

#[test]
fn a_waiting_message_cannot_be_edited_into_a_command() {
    let ops = outbox();
    let sent = call(
        &ops,
        ops::SESSION_SEND,
        json!({"id": "codex:t1", "text": "hello"}),
    )
    .unwrap();
    let refused = call(
        &ops,
        ops::OUTBOX_EDIT,
        json!({"id": sent["outboxId"], "text": "/compact"}),
    )
    .unwrap_err();
    assert_eq!(reason(&refused), "needs_terminal");
}
