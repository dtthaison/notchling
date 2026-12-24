use super::tests::Rows;
use super::{agent_row, Peer, RemoteSessions};
use crate::cluster_testkit::Dir;
use notchling_cluster::NodeId;
use serde_json::{json, Value};

fn node(n: u8) -> NodeId {
    NodeId::parse(&format!("{n:016x}")).unwrap()
}

fn synced(dir: &Dir, rows: Value) -> RemoteSessions {
    let sessions = RemoteSessions::new(dir.path().join("mirror"));
    let source = Rows::default();
    source.set(&node(1), rows);
    let peer = Peer {
        id: node(1),
        name: "w1".to_string(),
        online: true,
    };
    sessions.sync(&[peer], &source, 0);
    sessions
}

fn row(id: &str, tool: Option<&str>) -> Value {
    let mut row = agent_row(id);
    if let Some(tool) = tool {
        row["tool"] = json!(tool);
    }
    row
}

fn tools_of(list: &[Value]) -> Vec<(String, String)> {
    list.iter()
        .map(|r| {
            let id = r["id"].as_str().unwrap_or_default();
            let bare = id.rsplit('/').next().unwrap_or_default().to_string();
            (bare, r["tool"].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

#[test]
fn every_tool_the_contract_lists_comes_through_with_its_tool() {
    let dir = Dir::new("rows-every-tool");
    let sessions = synced(
        &dir,
        json!([
            row("1234abcd", Some("claude")),
            row("codex:t1", Some("codex")),
            row("antigravity:a1", Some("antigravity")),
            row("notchling:n1", Some("notchling")),
            row("shell:j1", Some("shell")),
        ]),
    );
    let got = tools_of(&sessions.rows());
    let want: Vec<(String, String)> = [
        ("1234abcd", "claude"),
        ("codex:t1", "codex"),
        ("antigravity:a1", "antigravity"),
        ("notchling:n1", "notchling"),
        ("shell:j1", "shell"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn a_row_without_a_tool_gets_the_tool_of_its_id_and_never_falls_back_to_claude() {
    let dir = Dir::new("rows-no-tool");
    let sessions = synced(
        &dir,
        json!([
            row("agy:a2", None),
            row("notchling:n2", None),
            row("codex:t2", None),
        ]),
    );
    let got = tools_of(&sessions.rows());
    assert_eq!(got[0].1, "antigravity");
    assert_eq!(got[1].1, "notchling");
    assert_eq!(got[2].1, "codex");
    assert!(sessions.claude_rows().is_empty(), "none of them is Claude");
}

#[test]
fn an_unknown_named_tool_is_dropped() {
    let dir = Dir::new("rows-unknown");
    let sessions = synced(
        &dir,
        json!([
            row("gemini:g1", Some("gemini")),
            row("codex:t3", Some("codex")),
        ]),
    );
    let got = tools_of(&sessions.rows());
    assert_eq!(got, vec![("codex:t3".to_string(), "codex".to_string())]);
}

#[test]
fn a_row_without_a_tool_and_without_a_known_prefix_is_claude_code() {
    let dir = Dir::new("rows-claude-shapes");
    let ids = ["0b5c1d2e-1111-4222-8333-944455556666", "1234abcd"];
    let sessions = synced(
        &dir,
        Value::Array(
            ids.iter()
                .chain(&["gemini:abc", "job:abcd1234"])
                .map(|id| row(id, None))
                .collect(),
        ),
    );
    let got = tools_of(&sessions.rows());
    let want: Vec<(String, String)> = ids
        .iter()
        .map(|id| (id.to_string(), "claude".to_string()))
        .collect();
    assert_eq!(got, want);
    assert_eq!(sessions.claude_rows().len(), ids.len());
}
