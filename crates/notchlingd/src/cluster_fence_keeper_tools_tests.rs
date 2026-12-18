use super::fence_of;
use crate::cluster_fence::fence_keys;
use notchling_engine::cluster::adapters::Fence;
use notchling_engine::cluster::main_sessions::MainSession;
use notchling_engine::cluster::Tool;
use std::collections::BTreeMap;

#[test]
fn each_tool_is_fenced_its_own_way_and_an_unknown_one_is_left_alone() {
    assert_eq!(fence_of("1234abcd"), Fence::Hook);
    assert_eq!(fence_of("codex:t1"), Fence::Interrupt);
    assert_eq!(fence_of("agy:a1"), Fence::NotMain);
    assert_eq!(fence_of("notchling:n1"), Fence::NotMain);
    assert_eq!(fence_of("shell:j1"), Fence::NotMain);
    assert_eq!(fence_of("gemini:g1"), Fence::NotMain);
}

fn main(id: &str, tool: Tool) -> MainSession {
    MainSession {
        id: id.to_string(),
        tool,
        cwd: "/w".to_string(),
        config_dir: None,
        transcript: Some(format!("/h/.claude/projects/p/{id}.jsonl")),
        respawn: Vec::new(),
        since_ms: 0,
    }
}

#[test]
fn only_a_hook_fenced_session_adds_its_conversation_key() {
    let mut mains = BTreeMap::new();
    for (id, tool) in [("codex:t1", Tool::Codex), ("notchling:n1", Tool::Agent)] {
        mains.insert(id.to_string(), main(id, tool));
    }
    let ids: Vec<String> = mains.keys().cloned().collect();
    assert_eq!(fence_keys(&mains, &ids), ids);
}
