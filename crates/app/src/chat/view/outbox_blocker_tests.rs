use super::*;
use crate::chat::outbox::OutboxFeed;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget, Blocker, BlockerKind};
use notchling_engine::transcript::model::Conversation;
use serde_json::{json, Value};

const SESSION: &str = "be50d36a";

fn wire(id: &str, state: &str, why: Option<&str>, text: &str) -> Value {
    let mut row = json!({
        "id": id, "session": SESSION, "tool": "claude", "kind": "prompt", "text": text,
        "state": state, "position": 1, "queuedMs": 10_000, "updatedMs": 10_000,
        "via": "chat",
    });
    if let Some(why) = why {
        row["why"] = json!(why);
    }
    row
}

fn blocked_agent() -> Agent {
    Agent {
        id: "be50d36a-4348-4ba6-ab58-96959399a893".into(),
        name: "content".into(),
        project: "app".into(),
        cwd: "/w/app".into(),
        group: AgentGroup::NeedsInput,
        label: "Needs input".into(),
        detail: Some(
            "approve 1 new project MCP server (lingeva-content) — attach to respond".into(),
        ),
        since_ms: 1,
        target: AgentTarget::Job(SESSION.into()),
        suggested_reply: None,
        transcript_path: None,
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: Some(Blocker {
            kind: BlockerKind::McpApproval,
            text: "new MCP server lingeva-content".into(),
            attach: "claude attach be50d36a".into(),
        }),
    }
}

fn shown(agent: &Agent, state: &str, why: Option<&str>) -> Bubble {
    let mut feed = OutboxFeed::default();
    feed.seed(&[wire("o1", state, why, "go on")]);
    feed.bubbles_for_in(agent, &Conversation::default())
        .remove(0)
}

#[test]
fn a_held_reply_says_why_when_the_session_is_on_a_startup_question() {
    let bubble = shown(&blocked_agent(), "waiting", Some("retry"));
    assert_eq!(
        bubble_line(&bubble, 0),
        "Waiting for you to answer a startup question: new MCP server lingeva-content"
    );
    assert_eq!(
        bubble.buttons,
        vec![
            Button::CopyAttach,
            Button::ShowTerminal,
            Button::Edit,
            Button::Remove
        ]
    );
}

#[test]
fn every_wait_that_ends_in_a_retry_reads_as_the_startup_question() {
    for why in ["retry", "checking", "dialog", "turn"] {
        let bubble = shown(&blocked_agent(), "waiting", Some(why));
        assert!(matches!(bubble.status, Status::StartupQuestion(_)), "{why}");
    }
    let queued = shown(&blocked_agent(), "queued", None);
    assert!(matches!(queued.status, Status::StartupQuestion(_)));
}

#[test]
fn without_a_blocker_the_old_words_stay() {
    let mut agent = blocked_agent();
    agent.blocker = None;
    let bubble = shown(&agent, "waiting", Some("retry"));
    assert_eq!(
        bubble_line(&bubble, 0),
        "Couldn't reach the session, trying again"
    );
    assert_eq!(bubble.buttons, vec![Button::Edit, Button::Remove]);
}

#[test]
fn rows_that_need_the_person_for_another_reason_keep_their_status() {
    for (state, why) in [("unsure", None), ("box", None), ("stopped", None)] {
        let bubble = shown(&blocked_agent(), state, why);
        assert!(
            !matches!(bubble.status, Status::StartupQuestion(_)),
            "{state}"
        );
    }
    let editing = {
        let mut feed = OutboxFeed::default();
        let mut row = wire("o1", "waiting", Some("turn"), "x");
        row["heldUntilMs"] = json!(900_000);
        feed.seed(&[row]);
        feed.bubbles_for_in(&blocked_agent(), &Conversation::default())
            .remove(0)
    };
    assert_eq!(editing.status, Status::Editing);
}

#[test]
fn a_session_on_another_machine_gets_no_attach_buttons() {
    let mut agent = blocked_agent();
    agent.node = Some(notchling_engine::sessions::NodeRef {
        id: "n1".into(),
        name: "m1".into(),
        online: true,
    });
    let mut feed = OutboxFeed::default();
    let mut row = wire("o1", "waiting", Some("retry"), "go on");
    row["session"] = json!("n1/be50d36a");
    feed.seed(&[row]);
    let bubble = feed
        .bubbles_for_in(&agent, &Conversation::default())
        .remove(0);
    assert_eq!(bubble.status, Status::QueuedRetry);
}

#[test]
fn the_copy_button_has_a_label_and_an_id_and_asks_the_daemon_for_nothing() {
    assert_eq!(button_label(Button::CopyAttach), "Copy Attach Command");
    assert_eq!(button_id(Button::CopyAttach), "outbox-copy-attach");
    assert!(Button::CopyAttach.request("o1", SESSION, "hi").is_none());
}
