use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use serde_json::json;

use super::*;

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

fn session(id: &str, sid: &str, name: &str) -> Session {
    Session {
        tool: Tool::of(id).expect("a known tool"),
        transcript: None,
        agent: Agent {
            id: id.to_owned(),
            name: name.to_owned(),
            project: "shop".to_owned(),
            cwd: "/work/shop".to_owned(),
            group: AgentGroup::Working,
            label: String::new(),
            detail: None,
            since_ms: NOW,
            target: AgentTarget::Resume {
                session_id: sid.to_owned(),
                cwd: "/work/shop".to_owned(),
            },
            suggested_reply: None,
            transcript_path: None,
            host: String::new(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        },
    }
}

fn grant(id: &str, tool: &str, from: &str, to: &str, name: &str, hours: i64) -> Value {
    json!({
        "id": id, "tool": tool, "from": from, "to": to, "toName": name,
        "organization": "Personal", "madeMs": NOW, "untilMs": NOW + hours * HOUR,
    })
}

fn listed(grants: &[Value]) -> Result<Value, String> {
    Ok(json!({ "grants": grants }))
}

fn loaded(grants: &[Value]) -> Access {
    let mut access = Access::default();
    assert!(access.due(Some("open"), true, NOW));
    access.loaded("open", Some("open"), listed(grants));
    access
}

#[test]
fn the_open_session_sees_what_it_sends_and_gets_soonest_end_first() {
    let open = session("open", "sid-open", "Open");
    let other = session("codex:019a7f3c-aaaa", "019a7f3c-aaaa", "");
    let named = session("build", "sid-build", "build-fix");
    let sessions = [open.clone(), other, named];
    let access = loaded(&[
        grant("g2", "claude", "sid-open", "build", "old name", 168),
        grant("g1", "codex", "019a7f3c-aaaa", "open", "Open", 8),
        grant("g3", "claude", "someone", "build", "build-fix", 1),
        grant("g4", "codex", "sid-open", "build", "build-fix", 1),
    ]);
    let rows = access.rows(Some(&open), &sessions, NOW);
    let seen: Vec<_> = rows
        .iter()
        .map(|r| (r.id.as_str(), r.name.as_str(), r.direction))
        .collect();
    assert_eq!(
        seen,
        [
            ("g1", "Codex 019a7f3c", Direction::Receives),
            ("g2", "build-fix", Direction::Sends),
        ]
    );
    assert_eq!(rows[0].ends, "Ends in 8 hours");
    assert_eq!(rows[1].ends, "Ends in 7 days");
}

#[test]
fn a_session_that_is_not_listed_is_named_by_its_grant_or_its_tool_and_short_id() {
    let open = session("open", "sid-open", "Open");
    let access = loaded(&[
        grant(
            "g1",
            "claude",
            "sid-open",
            "codex:019b1111-bbbb",
            "tests",
            1,
        ),
        grant("g2", "claude", "sid-open", "7a6b5c4d3e2f", "", 2),
        grant("g3", "claude", "0b1c2d3e4f5a", "sid-open", "Open", 3),
    ]);
    let names: Vec<_> = access
        .rows(Some(&open), std::slice::from_ref(&open), NOW)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(
        names,
        ["tests", "Claude Code 7a6b5c4d", "Claude Code 0b1c2d3e"]
    );
}

#[test]
fn there_are_no_rows_without_a_live_grant_of_the_open_session() {
    let open = session("open", "sid-open", "Open");
    let access = loaded(&[grant("g1", "claude", "sid-open", "build", "build", 1)]);
    let sessions = [open.clone()];
    assert_eq!(access.rows(None, &sessions, NOW), []);
    let third = session("third", "sid-third", "Third");
    assert_eq!(access.rows(Some(&third), &sessions, NOW), []);
    assert_eq!(access.rows(Some(&open), &sessions, NOW + HOUR), []);
    assert_eq!(loaded(&[]).rows(Some(&open), &sessions, NOW), []);
}

#[test]
fn a_late_reply_of_another_session_is_dropped_and_asked_again() {
    let open = session("open", "sid-open", "Open");
    let mut access = Access::default();
    assert!(access.due(Some("first"), true, NOW));
    assert!(!access.due(Some("open"), true, NOW));
    let reply = listed(&[grant("g1", "claude", "sid-open", "build", "build", 1)]);
    assert!(!access.loaded("first", Some("open"), reply));
    assert_eq!(access.rows(Some(&open), &[], NOW), []);
    assert!(access.due(Some("open"), true, NOW));
}

#[test]
fn it_is_asked_on_a_switch_an_event_and_a_slow_tick_only_while_shown() {
    let mut access = Access::default();
    assert!(!access.due(None, true, NOW));
    assert!(!access.due(Some("open"), false, NOW));
    assert!(access.due(Some("open"), true, NOW));
    access.loaded("open", Some("open"), listed(&[]));
    assert!(!access.due(Some("open"), true, NOW + EVENT_FLOOR_MS));
    access.changed();
    assert!(!access.due(Some("open"), true, NOW + EVENT_FLOOR_MS - 1));
    assert!(access.due(Some("open"), true, NOW + EVENT_FLOOR_MS));
    access.loaded("open", Some("open"), Err("down".to_owned()));
    assert!(access.due(Some("open"), true, NOW + EVENT_FLOOR_MS + SLOW_EVERY_MS));
}

#[test]
fn an_ended_row_goes_at_once_and_comes_back_with_the_refusal() {
    let open = session("open", "sid-open", "Open");
    let live = [grant("g1", "claude", "sid-open", "build", "build", 1)];
    let mut access = loaded(&live);
    assert!(access.end("g1"));
    assert!(!access.end("g1"));
    assert_eq!(access.rows(Some(&open), &[], NOW), []);
    assert!(access.due(Some("open"), true, NOW + SLOW_EVERY_MS));
    access.loaded("open", Some("open"), listed(&live));
    assert_eq!(access.rows(Some(&open), &[], NOW), []);
    access.ended("g1", Err("No such message access.".to_owned()));
    let rows = access.rows(Some(&open), &[], NOW);
    assert_eq!(rows[0].refused.as_deref(), Some("No such message access."));
    assert!(access.end("g1"));
    access.ended("g1", Ok(json!({"ended": true, "id": "g1"})));
    assert_eq!(access.rows(Some(&open), &[], NOW), []);
}

#[test]
fn the_requests_are_the_daemons_ops() {
    assert_eq!(list_request().op, "session.grants");
    let end = end_request("g1");
    assert_eq!(end.op, "session.grants.end");
    assert_eq!(end.args, json!({"id": "g1"}));
}

#[test]
fn the_end_is_said_in_minutes_hours_then_days() {
    assert_eq!(ends(NOW, NOW + 1), "Ends in 1 minute");
    assert_eq!(ends(NOW, NOW + HOUR - 60_000), "Ends in 59 minutes");
    assert_eq!(ends(NOW, NOW + HOUR), "Ends in 1 hour");
    assert_eq!(ends(NOW, NOW + 47 * HOUR), "Ends in 47 hours");
    assert_eq!(ends(NOW, NOW + 168 * HOUR), "Ends in 7 days");
}

#[test]
fn a_notchling_agent_sees_whom_it_may_message() {
    let open = session("notchling:abc", "abc", "agent");
    let access = loaded(&[grant(
        "g1",
        "notchling",
        "notchling:abc",
        "other",
        "build-fix",
        8,
    )]);
    let rows = access.rows(Some(&open), std::slice::from_ref(&open), NOW);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].direction, Direction::Sends);
}

#[test]
fn an_unchanged_list_is_drawn_again_when_the_time_left_changes() {
    let mut access = loaded(&[grant("g1", "claude", "a", "b", "build-fix", 8)]);
    assert!(access.relabelled(NOW));
    assert!(!access.relabelled(NOW + 1));
    assert!(access.relabelled(NOW + 2 * HOUR));
}
