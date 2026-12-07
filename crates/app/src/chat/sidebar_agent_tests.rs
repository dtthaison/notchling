use notchling_engine::sessions::AgentGroup;

use super::data::Tool;
use super::sidebar::sidebar_model;
use super::sidebar::tests::session;
use crate::accounts::store::Snapshot;
use crate::testutil::Scratch;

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

fn long_transcript(tag: &str, config_first: bool) -> Scratch {
    let dir = Scratch::new(tag);
    let meta = std::fs::read_to_string(TRANSCRIPT)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    let config = r#"{"v":1,"t":"config","ts":1796420002000,"model":"m-2"}"#;
    let turn = r#"{"v":1,"t":"turn_start","ts":1796420003000,"turn":1,"model":"m-1"}"#;
    let padding = r#"{"v":1,"t":"tool_result","ts":1796420004000,"call":"c1","text":"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"}"#;
    let mut text = format!("{meta}\n");
    if config_first {
        text.push_str(&format!("{config}\n"));
    }
    text.push_str(&format!("{turn}\n"));
    for _ in 0..4_000 {
        text.push_str(padding);
        text.push('\n');
    }
    if !config_first {
        text.push_str(&format!("{config}\n"));
    }
    std::fs::write(dir.path().join("a.jsonl"), text).unwrap();
    dir
}

#[test]
fn the_sidebar_and_the_details_panel_read_the_model_from_one_place() {
    for config_first in [true, false] {
        let dir = long_transcript(&format!("one-place-{config_first}"), config_first);
        let path = dir.path().join("a.jsonl").to_string_lossy().into_owned();
        let meta = notchling_engine::transcript::agent::meta(&path).unwrap();
        let kept = crate::tools::agent_state::in_force(&path, &meta, None);
        let mut agent = session("notchling:a1", AgentGroup::Completed, None, Tool::Notchling);
        agent.agent.transcript_path = Some(path);
        let shown = account_of(&[agent]).remove(0).unwrap();
        let used = kept.model.unwrap();
        assert!(shown.ends_with(&used), "{shown} vs {used}");
        if !config_first {
            assert_eq!(used, "m-2");
        }
    }
}
