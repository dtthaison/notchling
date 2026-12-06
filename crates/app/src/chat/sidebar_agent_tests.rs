use notchling_engine::sessions::AgentGroup;

use super::data::Tool;
use super::sidebar::sidebar_model;
use super::sidebar::tests::session;
use crate::accounts::store::Snapshot;

const NOW: i64 = 1_000_000_000_000;
const TRANSCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);

fn account_of(sessions: &[super::data::Session]) -> Vec<Option<String>> {
    sidebar_model(sessions, NOW, None, &Snapshot::default(), None)
        .accounts
        .into_iter()
        .map(|a| a.map(|a| a.text))
        .collect()
}

#[test]
fn an_agent_row_shows_its_endpoint_and_model_where_claude_shows_the_account() {
    let mut agent = session(
        "notchling:5a1b0001-0000-4000-8000-000000000001",
        AgentGroup::Completed,
        None,
        Tool::Notchling,
    );
    agent.agent.transcript_path = Some(TRANSCRIPT.into());
    assert_eq!(
        account_of(&[agent]),
        [Some("local-qwen \u{b7} qwen3.5-9b".to_string())]
    );
}

#[test]
fn an_agent_row_without_a_readable_transcript_shows_no_account() {
    let mut agent = session(
        "notchling:5a1b0009",
        AgentGroup::Completed,
        None,
        Tool::Notchling,
    );
    assert_eq!(account_of(std::slice::from_ref(&agent)), [None]);
    agent.agent.transcript_path = Some("/no/such/file.jsonl".into());
    assert_eq!(account_of(&[agent]), [None]);
}
