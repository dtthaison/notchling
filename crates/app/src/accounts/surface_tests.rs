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

#[test]
fn the_agent_tab_lists_each_saved_endpoint_with_its_address_and_check() {
    let list = super::agent::parse_endpoints(&serde_json::json!({"endpoints": [
        {"name": "gpu", "preset": "custom", "url": "http://gpu.example/v1", "keyless": true,
         "entry": null, "owned": false, "models": ["qwen3"],
         "probe": {"ok": true, "reachable": true, "model": "qwen3", "tools": "native", "context": 8192, "at": 1},
         "updated": 1},
        {"name": "lab", "preset": "ollama", "url": "http://localhost:11434/v1", "keyless": true,
         "entry": null, "owned": false, "models": [], "probe": null, "updated": 2}
    ]}));
    let rows = super::agent::rows(&list, None);
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["gpu", "lab"]
    );
    assert_eq!(rows[0].address, "http://gpu.example/v1");
    assert_ne!(rows[0].check, rows[1].check);
}
