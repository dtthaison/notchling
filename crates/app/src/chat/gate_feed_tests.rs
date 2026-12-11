use super::*;
use serde_json::json;

fn block(session: &str, attempt: u64) -> Value {
    json!({
        "at": "2026-12-10T19:00:00Z",
        "session": session,
        "project": "/p",
        "verdict": "block",
        "reason": "Checks failed: test",
        "attempt": attempt,
        "fingerprint": "f",
    })
}

#[test]
fn the_last_answer_of_each_session_is_kept() {
    let mut feed = GateFeed::default();
    assert!(feed.apply(&block("s1", 1)));
    assert!(feed.apply(&block("s1", 2)));
    let row = feed.get("s1").unwrap();
    assert_eq!(row.verdict, Verdict::Block);
    assert_eq!(row.attempt, 2);
    assert_eq!(row.reason.as_deref(), Some("Checks failed: test"));
    assert_eq!(row.project, "/p");
    assert!(feed.get("s2").is_none());
    assert!(feed.any_failed());
}

#[test]
fn the_same_answer_twice_changes_nothing() {
    let mut feed = GateFeed::default();
    assert!(feed.apply(&block("s1", 1)));
    assert!(!feed.apply(&block("s1", 1)));
}

#[test]
fn a_pass_clears_the_failure() {
    let mut feed = GateFeed::default();
    feed.apply(&block("s1", 1));
    assert!(feed.apply(&json!({"session": "s1", "verdict": "pass", "why": "green"})));
    let row = feed.get("s1").unwrap();
    assert_eq!(row.verdict, Verdict::Pass);
    assert_eq!(row.why.as_deref(), Some("green"));
    assert!(!feed.any_failed());
}

#[test]
fn rows_without_a_session_or_with_an_unknown_verdict_are_dropped() {
    let mut feed = GateFeed::default();
    assert!(!feed.apply(&json!({"verdict": "block"})));
    assert!(!feed.apply(&json!({"session": "s1", "verdict": "maybe"})));
    assert_eq!(feed, GateFeed::default());
}

#[test]
fn each_answer_reads_as_one_short_line() {
    let line = |data: Value| GateRow::parse(&data).unwrap().line();
    assert_eq!(line(block("s1", 2)), t::chat::gate_failed(2u32));
    assert_eq!(
        line(json!({"verdict": "gave_up", "attempt": 3})),
        t::chat::gate_gave_up(3u32)
    );
    let pass = |why: &str| line(json!({"verdict": "pass", "why": why}));
    assert_eq!(pass("green"), t::chat::gate_passed());
    assert_eq!(pass("unchanged"), t::chat::gate_unchanged());
    assert_eq!(pass("timeout"), t::chat::gate_running());
    assert_eq!(pass("busy"), t::chat::gate_skipped());
}

fn job(id: &str, transcript: &str) -> Agent {
    Agent {
        id: id.into(),
        name: "job".into(),
        project: "api".into(),
        cwd: "/srv/api".into(),
        group: notchling_engine::sessions::AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: 1,
        target: notchling_engine::sessions::AgentTarget::Job("j1".into()),
        suggested_reply: None,
        transcript_path: Some(transcript.into()),
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

#[test]
fn a_session_is_found_by_its_row_id_or_its_claude_session_id() {
    let mut feed = GateFeed::default();
    feed.apply(&block("abc-123", 1));
    let transcript = std::path::Path::new("p").join("abc-123.jsonl");
    let by_transcript = job("job:7", &transcript.to_string_lossy());
    assert_eq!(feed.of(&by_transcript).map(|r| r.attempt), Some(1));
    let by_id = job("abc-123", "other.jsonl");
    assert!(feed.of(&by_id).is_some());
    assert!(feed.of(&job("job:8", "other.jsonl")).is_none());
}

#[test]
fn a_given_up_row_counts_as_failed() {
    let mut feed = GateFeed::default();
    feed.apply(&json!({"session": "s1", "verdict": "gave_up", "reason": "x", "attempt": 3}));
    assert_eq!(feed.get("s1").unwrap().verdict, Verdict::GaveUp);
    assert!(feed.any_failed());
}
