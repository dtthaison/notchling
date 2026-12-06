use notchling_engine::contract::{matrix, Registry};
use serde_json::Value;

use crate::providers_cli::run;

#[test]
fn the_text_is_the_matrix() {
    let mut out = Vec::new();
    assert_eq!(run(false, &mut out), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        matrix::markdown(&Registry::standard())
    );
}

#[test]
fn the_json_has_every_cell_and_says_which_are_wired() {
    let mut out = Vec::new();
    assert_eq!(run(true, &mut out), 0);
    let value: Value = serde_json::from_slice(&out).unwrap();
    let cells = value["cells"].as_array().unwrap();
    assert_eq!(
        cells.len(),
        4 * notchling_engine::contract::Capability::ALL.len()
    );
    for cell in cells {
        for key in ["tool", "capability", "support", "line", "flow", "wired"] {
            assert!(cell.get(key).is_some(), "{key} in {cell}");
        }
        assert!(cell["wired"].is_boolean());
    }
    assert_eq!(value["tools"].as_array().unwrap().len(), 4);
}

#[test]
fn the_json_says_which_tools_are_in_preview_and_why() {
    let mut out = Vec::new();
    assert_eq!(run(true, &mut out), 0);
    let value: Value = serde_json::from_slice(&out).unwrap();
    let preview = value["preview"].as_array().unwrap();
    assert_eq!(preview.len(), 4);
    let of = |tool: &str| preview.iter().find(|p| p["tool"] == tool).unwrap();
    assert_eq!(of("claude")["preview"], false);
    assert_eq!(of("codex")["preview"], false);
    assert_eq!(of("codex")["gaps"], serde_json::json!([]));
    assert_eq!(of("antigravity")["preview"], true);
    assert_eq!(
        of("antigravity")["gaps"],
        serde_json::json!(["session.remove"])
    );
    assert_eq!(of("notchling")["preview"], true);
    assert!(of("notchling")["gaps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g == "session.new"));
}
