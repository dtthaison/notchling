use crate::every_session::tool_of;
use crate::every_session_tests::{every, now_ms, Fixture};
use notchling_engine::sessions::AgentGroup;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";
const OPEN: &str = "5a1b0002-0000-4000-8000-000000000002";
const DONE: &str = include_str!(
    "../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);
const ASKING: &str = include_str!(
    "../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0002-0000-4000-8000-000000000002.jsonl"
);

fn agent_session(fixture: &Fixture, id: &str, text: &str) {
    let path = fixture
        .layout
        .agent_dir()
        .join("sessions/2026/12/05")
        .join(format!("{id}.jsonl"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn agent_sessions_under_a_fixture_root_are_listed_with_their_tool() {
    let fixture = Fixture::new("every-notchling");
    agent_session(&fixture, ID, DONE);
    agent_session(&fixture, OPEN, ASKING);
    let every = every(&fixture);
    let rows = every.agents(now_ms());
    assert_eq!(rows.len(), 2);
    let done = rows
        .iter()
        .find(|a| a.id == format!("notchling:{ID}"))
        .unwrap();
    assert_eq!(done.name, "Fix the parser test");
    assert_eq!(done.cwd, "/work/demo");
    assert_eq!(done.group, AgentGroup::Completed);
    let values = every.values(now_ms());
    assert!(values.iter().all(|v| v["tool"] == "notchling"));
    assert_eq!(tool_of(&done.id), Some("notchling"));
}

#[test]
fn a_fixture_root_never_reads_the_real_agent_home() {
    let fixture = Fixture::new("every-notchling-empty");
    assert!(every(&fixture).agents(now_ms()).is_empty());
}

#[test]
fn a_row_on_another_machine_keeps_its_own_tool() {
    let node = "0123456789abcdef";
    assert_eq!(tool_of(&format!("{node}/codex:t1")), Some("codex"));
    assert_eq!(tool_of(&format!("{node}/agy:t1")), Some("antigravity"));
    assert_eq!(tool_of(&format!("{node}/notchling:t1")), Some("notchling"));
    assert_eq!(tool_of(&format!("{node}/a1b2c3")), Some("claude"));
    assert_eq!(tool_of(&format!("{node}/zz:1")), None);
}

#[test]
fn a_session_on_another_machine_keeps_its_tool_and_an_unknown_one_has_none() {
    assert_eq!(tool_of("00000000000000a1/codex:t1"), Some("codex"));
    assert_eq!(tool_of("00000000000000a1/aa11bb22"), Some("claude"));
    assert_eq!(tool_of("gemini:abc"), None);
    assert_eq!(tool_of("00000000000000a1/gemini:abc"), None);
}
