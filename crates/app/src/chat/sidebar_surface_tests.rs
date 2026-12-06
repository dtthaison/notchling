use std::path::PathBuf;

use notchling_engine::contract::{Capability, Kind, Registry, Tool as Contract};
use notchling_engine::sessions::AgentGroup;

use super::data::Tool;
use super::sidebar::sidebar_model;
use super::sidebar::tests::session;
use crate::accounts::model::CODEX;
use crate::accounts::renders::{snapshot, Shown};
use crate::accounts::store::Snapshot;

const NOW: i64 = 1_000_000_000_000;

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl")
        .to_string_lossy()
        .into_owned()
}

fn row_account(tool: Contract) -> Option<String> {
    row_account_in(tool, &snapshot(Shown::Claude))
}

fn row_account_in(tool: Contract, snap: &Snapshot) -> Option<String> {
    let (id, own) = match tool {
        Contract::Claude => ("job-1", Tool::Claude),
        Contract::Codex => ("codex:1", Tool::Codex),
        Contract::Antigravity => ("agy:1", Tool::Antigravity),
        Contract::Notchling => ("notchling:1", Tool::Notchling),
    };
    let mut one = session(id, AgentGroup::Working, None, own);
    if tool == Contract::Notchling {
        one.agent.transcript_path = Some(fixture());
    }
    let model = sidebar_model(&[one], NOW, None, snap, None);
    model.accounts[0].as_ref().map(|a| a.text.clone())
}

#[test]
fn a_row_shows_its_account_for_each_tool_the_contract_says_it_does() {
    let registry = Registry::standard();
    for tool in Contract::PROVIDERS {
        let native = registry.support(tool, Capability::SessionRowAccount).kind() == Kind::Native;
        assert_eq!(row_account(tool).is_some(), native, "{}", tool.name());
    }
}

#[test]
fn the_notchling_agent_row_names_its_endpoint_and_model() {
    assert_eq!(
        row_account(Contract::Notchling).as_deref(),
        Some("local-qwen \u{b7} qwen3.5-9b")
    );
}

#[test]
fn a_login_row_shows_the_active_email_of_its_own_tool() {
    assert_eq!(
        row_account(Contract::Claude).as_deref(),
        Some("me@example.com")
    );
    let mut snap = snapshot(Shown::Claude);
    let codex = snap
        .providers
        .providers
        .iter_mut()
        .find(|p| p.id == CODEX)
        .expect("codex");
    codex.active_id = Some("u2:o2".into());
    assert_eq!(
        row_account_in(Contract::Claude, &snap).as_deref(),
        Some("me@example.com")
    );
    assert_eq!(
        row_account_in(Contract::Codex, &snap).as_deref(),
        Some("work@example.com")
    );
    assert_eq!(
        row_account(Contract::Antigravity).as_deref(),
        Some("me@gmail.example")
    );
}

#[test]
fn a_remote_row_hides_the_account_of_a_login_tool_but_not_the_node_row_of_claude() {
    let node = "0123456789abcdef";
    for (id, own, hidden) in [
        ("codex:1", Tool::Codex, true),
        ("agy:1", Tool::Antigravity, true),
        ("job-1", Tool::Claude, false),
    ] {
        let qualified = format!("{node}/{id}");
        let one = session(&qualified, AgentGroup::Working, None, own);
        let model = sidebar_model(&[one], NOW, None, &snapshot(Shown::Claude), None);
        assert_eq!(model.accounts[0].is_none(), hidden, "{qualified}");
    }
}
