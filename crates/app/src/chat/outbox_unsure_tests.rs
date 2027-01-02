use super::outbox::{
    bubble, hidden_by_bubbles, waiting_in, Bubble, Button, OutboxFeed, OutboxRow, Status,
};
use notchling_engine::outbox::{standing, Standing, State, Tool, Why};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use serde_json::{json, Value};

const JOB: &str = "a2a33818";
const QUEUED_MS: i64 = 1_794_887_371_000;
const UNSURE_MS: i64 = 1_794_887_406_000;
const WRITTEN: f64 = 1_794_887_373.116;

fn wire(id: &str, state: &str, text: &str) -> Value {
    json!({
        "id": id, "session": JOB, "tool": "claude", "kind": "prompt", "text": text,
        "state": state, "why": "not_found", "position": 1, "queuedMs": QUEUED_MS,
        "updatedMs": UNSURE_MS, "via": "chat",
    })
}

fn job() -> Agent {
    Agent {
        worktree_path: None,
        blocker: None,
        id: "a2a33818-3136-4475-a7b4-d4ce6afec721".into(),
        name: "main".into(),
        project: "p".into(),
        cwd: "/w/p".into(),
        group: AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Job(JOB.into()),
        suggested_reply: None,
        transcript_path: None,
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
    }
}

fn transcript(copies: &[(&str, f64)]) -> Conversation {
    Conversation {
        items: copies
            .iter()
            .enumerate()
            .map(|(i, (text, at))| ChatItem {
                id: format!("u{i}"),
                kind: ItemKind::User {
                    text: (*text).to_owned(),
                    images: 0,
                    merged: false,
                    pastes: Vec::new(),
                },
                date: Some(*at),
            })
            .collect(),
        ..Conversation::default()
    }
}

fn feed(rows: &[Value]) -> OutboxFeed {
    let mut feed = OutboxFeed::default();
    feed.seed(rows);
    feed
}

fn texts(feed: &OutboxFeed, conversation: &Conversation) -> Vec<String> {
    feed.bubbles_for_in(&job(), conversation)
        .into_iter()
        .map(|b| b.text)
        .collect()
}

#[test]
fn a_maybe_sent_row_has_no_second_bubble_once_the_transcript_shows_it() {
    let feed = feed(&[wire("o1", "unsure", "a long message")]);
    let before = Conversation::default();
    let shown = feed.bubbles_for_in(&job(), &before);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].status, Status::MayBeIn);
    let after = transcript(&[("a long message", WRITTEN)]);
    assert!(
        feed.bubbles_for_in(&job(), &after).is_empty(),
        "the transcript's copy is this message, written before the daemon gave up looking"
    );
}

#[test]
fn a_maybe_sent_row_stays_when_the_copy_is_older_than_the_row() {
    let feed = feed(&[wire("o1", "unsure", "a long message")]);
    let earlier = transcript(&[("a long message", (QUEUED_MS - 1_000) as f64 / 1000.0)]);
    assert_eq!(texts(&feed, &earlier), ["a long message"]);
}

#[test]
fn a_maybe_sent_row_stays_when_the_transcript_has_other_words() {
    let feed = feed(&[wire("o1", "unsure", "a long message")]);
    let other = transcript(&[("another message", WRITTEN)]);
    assert_eq!(texts(&feed, &other), ["a long message"]);
}

#[test]
fn the_row_behind_a_maybe_sent_one_keeps_its_bubble() {
    let feed = feed(&[
        wire("o1", "unsure", "a long message"),
        wire("o2", "queued", "and then this"),
    ]);
    let after = transcript(&[("a long message", WRITTEN)]);
    assert_eq!(texts(&feed, &after), ["and then this"]);
}

#[test]
fn spacing_does_not_keep_the_second_bubble_of_a_maybe_sent_row() {
    let feed = feed(&[wire("o1", "unsure", "a long message\n")]);
    let after = transcript(&[("a long message", WRITTEN)]);
    assert!(texts(&feed, &after).is_empty());
}

fn attempted(id: &str, text: &str, attempt_ms: i64) -> Value {
    let mut row = wire(id, "unsure", text);
    row["attemptMs"] = json!(attempt_ms);
    row
}

#[test]
fn a_copy_written_while_the_row_waited_does_not_hide_a_maybe_sent_row() {
    let attempt = QUEUED_MS + 20_000;
    let feed = feed(&[attempted("o1", "a long message", attempt)]);
    let waiting = transcript(&[("a long message", (QUEUED_MS + 10_000) as f64 / 1000.0)]);
    assert_eq!(texts(&feed, &waiting), ["a long message"]);
    let after = transcript(&[("a long message", (attempt + 2_000) as f64 / 1000.0)]);
    assert!(texts(&feed, &after).is_empty());
}

#[test]
fn a_message_taken_back_offers_no_mark_as_sent_and_holds_nothing() {
    let mut taken = wire("a", "unsure", "commit it");
    taken["why"] = json!("taken_back");
    taken["asideMs"] = json!(UNSURE_MS);
    let mut behind = wire("b", "queued", "and push");
    behind["why"] = Value::Null;
    behind["position"] = json!(2);
    behind["queuedMs"] = json!(QUEUED_MS + 1);
    let mut feed = OutboxFeed::default();
    feed.seed(&[taken, behind]);
    let earlier = transcript(&[("commit it", WRITTEN)]);
    let shown = feed.bubbles_for_in_at(&job(), &earlier, UNSURE_MS);
    let statuses: Vec<_> = shown.iter().map(|b| b.status.clone()).collect();
    assert_eq!(statuses, [Status::NotSent, Status::Queued]);
    assert_eq!(shown[0].buttons, [Button::Retry, Button::Remove]);
}

#[test]
fn a_message_the_dead_session_never_read_says_so_and_holds_the_next_one_for_a_while() {
    let mut lost = wire("a", "unsure", "commit it");
    lost["why"] = json!("lost");
    lost["asideAtMs"] = json!(UNSURE_MS + 120_000);
    let mut behind = wire("b", "queued", "and push");
    behind["why"] = Value::Null;
    behind["position"] = json!(2);
    behind["queuedMs"] = json!(QUEUED_MS + 1);
    let seeded = |lost: &Value| feed(&[lost.clone(), behind.clone()]);
    let shown_at = |feed: &OutboxFeed| feed.bubbles_for_in_at(&job(), &transcript(&[]), UNSURE_MS);
    let statuses = |shown: &[Bubble]| -> Vec<Status> {
        shown.iter().map(|bubble| bubble.status.clone()).collect()
    };
    let held = seeded(&lost);
    let shown = shown_at(&held);
    let holds = Status::NeverRead(Some(UNSURE_MS + 120_000));
    assert_eq!(statuses(&shown), [holds, Status::WaitsForPrevious]);
    assert_eq!(held.holding_until(&job()), Some(UNSURE_MS + 120_000));
    assert_eq!(shown[0].buttons, [Button::Retry, Button::Remove]);
    let stale = ["commit it".to_owned()];
    assert_eq!(hidden_by_bubbles(&stale, &shown), [0], "drawn once");
    lost["asideMs"] = json!(UNSURE_MS + 120_000);
    let stepped = shown_at(&seeded(&lost));
    assert_eq!(
        statuses(&stepped),
        [Status::NeverRead(None), Status::Queued]
    );
    assert_eq!(stepped[0].buttons, [Button::Retry, Button::Remove]);
}

#[test]
fn a_session_with_no_process_shows_no_queue_of_its_own() {
    let queued = ["commit it".to_owned()];
    let mut agent = job();
    assert_eq!(waiting_in(Some(&agent), &queued), queued);
    assert_eq!(waiting_in(None, &queued), queued);
    agent.group = AgentGroup::Completed;
    agent.label = "Failed".into();
    assert!(waiting_in(Some(&agent), &queued).is_empty());
}

#[test]
fn chat_says_may_be_in_for_the_same_messages_as_the_inbox_card() {
    for &tool in Tool::ALL {
        for (&state, &why) in State::ALL
            .iter()
            .flat_map(|state| Why::ALL.iter().map(move |why| (state, why)))
        {
            let mut row = wire("ob-1", state.as_str(), "first");
            row["tool"] = json!(tool.as_str());
            row["why"] = json!(why.as_str());
            let shown = bubble(&OutboxRow::from_wire(&row).unwrap());
            let marks = shown.buttons.contains(&Button::MarkAsSent);
            let may_be_in = standing(state, Some(why), false) == Standing::MayBeIn;
            assert_eq!(marks, may_be_in, "{tool:?} {state:?} {why:?}");
        }
    }
}

fn moves_on_by_itself(tool: Tool, state: State) -> bool {
    match (state, tool) {
        (State::Sending, _) => true,
        (State::InQueue, Tool::Claude | Tool::Codex | Tool::Antigravity) => true,
        (State::InQueue, Tool::Notchling) => false,
        (State::Queued | State::Waiting | State::Unsure, _) => false,
        (State::Box | State::Stopped | State::Gone, _) => false,
    }
}

#[test]
fn every_message_that_does_not_move_on_by_itself_has_a_button() {
    let whys = || std::iter::once(None).chain(Why::ALL.iter().copied().map(Some));
    for (&tool, &state) in Tool::ALL
        .iter()
        .flat_map(|tool| State::ALL.iter().map(move |state| (tool, state)))
    {
        for why in whys() {
            let mut row = wire("ob-1", state.as_str(), "first");
            row["tool"] = json!(tool.as_str());
            row["why"] = json!(why.map(Why::as_str));
            let shown = bubble(&OutboxRow::from_wire(&row).unwrap());
            let has_one = !shown.buttons.is_empty();
            let moves = moves_on_by_itself(tool, state);
            assert_ne!(has_one, moves, "{tool:?} {state:?} {why:?}");
        }
    }
}
