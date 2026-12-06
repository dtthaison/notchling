use notchling_engine::contract::{Capability, Kind, Registry, Tool};

use super::model::{tabs, AGENT, ANTIGRAVITY, CLAUDE_CODE, CODEX};
use super::renders::{snapshot, Shown};
use super::store::Snapshot;

fn tab_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => CLAUDE_CODE,
        Tool::Codex => CODEX,
        Tool::Antigravity => ANTIGRAVITY,
        Tool::Notchling => AGENT,
    }
}

#[test]
fn accounts_has_a_tab_for_each_tool_the_contract_says_it_manages() {
    let registry = Registry::standard();
    let shown = tabs(&snapshot(Shown::Claude));
    for tool in Tool::PROVIDERS {
        let native = registry.support(tool, Capability::AccountManage).kind() == Kind::Native;
        let has = shown.iter().any(|t| t.id == tab_of(tool));
        assert_eq!(native, has, "{}", tool.name());
    }
}

#[test]
fn the_agent_tab_is_there_before_any_provider_is_found() {
    let alone = tabs(&Snapshot::default());
    assert!(alone.iter().any(|t| t.id == tab_of(Tool::Notchling)));
}
