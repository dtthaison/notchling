use super::*;
use serde_json::json;

#[test]
fn each_tool_reports_whether_chrome_is_on_and_how_it_works() {
    let read = |key: &str| (key == "codexUseChrome").then_some(true);
    let report = status(&read);
    let tools = report["tools"].as_array().expect("tools");
    assert_eq!(tools.len(), 4);
    let find = |name: &str| tools.iter().find(|t| t["tool"] == name).expect(name);
    assert_eq!(find("codex")["on"], json!(true));
    assert_eq!(find("codex")["supported"], json!(true));
    assert_eq!(find("claude")["on"], json!(false));
    assert_eq!(find("claude")["supported"], json!(true));
    assert!(find("codex")["how"]
        .as_str()
        .is_some_and(|h| h.contains("chrome-devtools-mcp@1.15.0")));
}

#[test]
fn a_tool_with_no_adapter_is_reported_as_not_supported() {
    let report = status(&|_| None);
    let tools = report["tools"].as_array().expect("tools");
    let agy = tools
        .iter()
        .find(|t| t["tool"] == "antigravity")
        .expect("antigravity");
    assert_eq!(agy["supported"], json!(false));
    assert_eq!(agy["on"], json!(null));
    assert!(agy["how"]
        .as_str()
        .is_some_and(|h| h.contains("not supported")));
}

#[test]
fn the_adapter_for_a_tool_is_found_by_tool() {
    assert!(adapter(Tool::Codex).is_some_and(Adapter::supported));
    assert!(adapter(Tool::Antigravity).is_some_and(|a| !a.supported()));
}

#[test]
fn the_status_says_when_a_change_applies() {
    let report = status(&|_| None);
    let tools = report["tools"].as_array().expect("tools");
    let find = |name: &str| tools.iter().find(|t| t["tool"] == name).expect(name);
    assert_eq!(find("claude")["applies"], json!("restart"));
    assert_eq!(find("codex")["applies"], json!("next_turn"));
}

#[test]
fn a_next_turn_tool_names_its_own_op_and_a_restart_tool_has_none() {
    for a in adapters() {
        assert_eq!(
            a.next_turn_op.is_some(),
            a.apply == Apply::NextTurn,
            "{}",
            a.tool.name()
        );
    }
    assert_eq!(
        adapter(Tool::Codex).and_then(|a| a.next_turn_op),
        Some("codex.chrome")
    );
}
