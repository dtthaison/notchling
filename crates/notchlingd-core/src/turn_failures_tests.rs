use notchling_engine::sessions::{Agent, AgentGroup};

use super::TurnFailures;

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
