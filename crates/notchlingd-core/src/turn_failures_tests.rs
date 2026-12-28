use notchling_engine::sessions::{Agent, AgentGroup};

use super::{told_reason, TurnFailures};

fn agent(group: AgentGroup, since_ms: i64) -> Agent {
    let mut agent = notchling_engine::tools::codex::list::finished("s1", "n", "/w", None, since_ms);
    agent.group = group;
    agent
}

#[test]
fn a_failure_is_told_until_the_next_turn_starts() {
    let failures = TurnFailures::default();
    let idle = agent(AgentGroup::Completed, 1_000);
    assert_eq!(failures.of(&idle), None);
    failures.failed(&idle.id, "rate limited", 2_000);
    assert_eq!(failures.of(&idle).as_deref(), Some("rate limited"));
    failures.started(&idle.id);
    assert_eq!(failures.of(&idle), None);
}

#[test]
fn a_working_session_or_one_written_to_since_says_nothing() {
    let failures = TurnFailures::default();
    failures.failed("codex:s1", "rate limited", 100_000);
    assert_eq!(failures.of(&agent(AgentGroup::Working, 1_000)), None);
    let written_at_the_end = agent(AgentGroup::Completed, 101_000);
    assert_eq!(
        failures.of(&written_at_the_end).as_deref(),
        Some("rate limited")
    );
    assert_eq!(failures.of(&agent(AgentGroup::Completed, 160_000)), None);
}

#[test]
fn each_failure_is_looked_up_once_when_its_own_steps_are_written() {
    let failures = TurnFailures::default();
    failures.failed("codex:s1", "rate limited", 100_000);
    assert!(failures.unread(105_000).is_empty());
    assert_eq!(failures.unread(105_001), ["codex:s1"]);
    assert!(failures.unread(200_000).is_empty());
    failures.failed("codex:s1", "rate limited", 200_000);
    assert_eq!(failures.unread(205_001), ["codex:s1"]);
}

#[test]
fn a_reason_is_cut_only_after_masking_and_keeps_no_half_mask() {
    assert_eq!(told_reason("rate limited"), "rate limited");
    let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz012345";
    let told = told_reason(&format!("{}{secret}", "no ".repeat(95)));
    assert!(!told.contains("api03"), "{told}");
    let lead = "no ".repeat(99);
    let why = format!("{lead}x *** end");
    assert_eq!(told_reason(&why), format!("{lead}x\u{2026}"));
    let tall = "line\n".repeat(40);
    let kept = "line\n".repeat(7);
    assert_eq!(told_reason(&tall), format!("{kept}line\u{2026}"));
}

#[test]
fn a_reason_that_starts_with_blank_lines_still_says_something() {
    let page = format!("{}<html>503</html>{}", "\r\n".repeat(9), "\n".repeat(9));
    assert_eq!(told_reason(&page), "<html>503</html>");
    let tall = format!("{}{}", "\n".repeat(9), "line\n".repeat(40));
    let kept = "line\n".repeat(7);
    assert_eq!(told_reason(&tall), format!("{kept}line\u{2026}"));
}
