use super::*;

#[test]
fn a_permission_keeps_its_id_type_and_lists_the_agents_own_options() {
    let params = json!({
    "toolCall": {"toolCallId": "c", "name": "edit_file", "kind": "edit", "title": "File a.txt",
        "content": [{"type": "diff", "path": "a.txt", "newText": "new", "oldText": "old"}]},
    "options": [
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
        {"name": "no id"},
    ]});
    let p = Permission::parse(&json!("1"), &params).unwrap();
    assert_eq!(p.rpc_id, json!("1"));
    assert!(p.rpc_text().starts_with("1~"));
    assert_eq!(p.options.len(), 2);
    assert!(p.option("allow").unwrap().allows());
    assert!(!p.option("deny").unwrap().allows());
    assert!(p.option("other").is_none());
    let view = p.to_json();
    assert_eq!(view["rpcId"], p.rpc_text());
    assert_eq!(view["diff"][0]["kind"], "remove");
    assert_eq!(view["diff"][1]["text"], "new");
    let other = Permission::parse(&json!(4), &params).unwrap();
    assert!(other.rpc_text().starts_with("4~"));
    let again = Permission::parse(&json!("1"), &params).unwrap();
    assert_ne!(again.rpc_text(), p.rpc_text());
    assert!(Permission::parse(&json!(1), &json!({"options": []})).is_none());
}

fn big_permission(diff_lines: usize, line: &str, input: &str) -> Permission {
    let new: String = (0..diff_lines).map(|i| format!("{i} {line}\n")).collect();
    let params = json!({
        "toolCall": {"toolCallId": "c", "name": "edit_file", "kind": "edit",
            "rawInput": {"CommandLine": input},
            "content": [{"type": "diff", "path": "a.txt", "newText": new, "oldText": ""}]},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]});
    Permission::parse(&json!("1"), &params).unwrap()
}

#[test]
fn a_huge_diff_is_cut_to_its_first_lines_and_a_marker() {
    let p = big_permission(200_000, &"y".repeat(100), "ls");
    let card = p.to_json();
    let size = card.to_string().len();
    assert!(size < 300 * 1024, "{size} bytes");
    let diff = card["diff"].as_array().unwrap();
    assert_eq!(diff[0]["kind"], "add");
    assert!(diff[0]["text"].as_str().unwrap().starts_with("0 y"));
    let last = diff.last().unwrap();
    assert_eq!(last["kind"], "hunk");
    let marker = last["text"].as_str().unwrap();
    assert!(marker.contains("more lines"), "{marker}");
    let shown = diff.len() - 1;
    assert!(marker.contains(&(200_000 - shown).to_string()), "{marker}");
    let small = big_permission(3, "z", "ls").to_json();
    assert_eq!(small["diff"].as_array().unwrap().len(), 3);
    assert!(small["diff"][2]["text"]
        .as_str()
        .unwrap()
        .starts_with("2 z"));
}

#[test]
fn a_huge_line_input_and_title_are_cut_too() {
    let p = big_permission(1, &"w".repeat(2_000_000), &"c".repeat(3_000_000));
    let card = p.to_json();
    assert!(card.to_string().len() < 300 * 1024);
    assert!(card["diff"][0]["text"].as_str().unwrap().chars().count() <= 1100);
    assert!(card["input"].as_str().unwrap().chars().count() <= 4100);
    assert!(card["title"].as_str().unwrap().chars().count() <= 4100);
    assert!(card["input"].as_str().unwrap().ends_with('…'));
}
