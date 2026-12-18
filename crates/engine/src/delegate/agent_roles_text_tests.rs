use super::*;

const ROLES: &str = r#"{"code":{"endpoint":"local","model":"m"}}"#;

#[test]
fn an_empty_file_gets_just_the_agent_section() {
    let made = with_roles("", "agent", ROLES).expect("made");
    let v: serde_json::Value = serde_json::from_str(&made).expect("json");
    assert_eq!(v["agent"]["roles"]["code"]["model"], "m");
}

#[test]
fn other_sections_keep_their_text_and_order() {
    let text = "{\n  \"zeta\": {\"b\": 1, \"a\": 2},\n  \"codex\": {\"picks\": [\"x\"]}\n}\n";
    let made = with_roles(text, "agent", ROLES).expect("made");
    assert!(made
        .starts_with("{\n  \"zeta\": {\"b\": 1, \"a\": 2},\n  \"codex\": {\"picks\": [\"x\"]},"));
    assert!(made.find("\"zeta\"") < made.find("\"codex\""));
    assert!(made.find("\"codex\"") < made.find("\"agent\""));
    assert!(made.trim_end().ends_with('}'));
}

#[test]
fn only_the_roles_value_is_replaced() {
    let text = "{\"agent\": {\"note\": \"keep \\\"me\\\"\", \"roles\": {\"read\": {}}, \"z\": [1, {\"a\": \"}\"}]}, \"b\": true}";
    let made = with_roles(text, "agent", ROLES).expect("made");
    assert_eq!(
        made,
        format!("{{\"agent\": {{\"note\": \"keep \\\"me\\\"\", \"roles\": {ROLES}, \"z\": [1, {{\"a\": \"}}\"}}]}}, \"b\": true}}")
    );
}

#[test]
fn an_agent_section_without_roles_gets_one() {
    let made = with_roles("{\"agent\": {\"x\": 1}}", "agent", ROLES).expect("made");
    assert_eq!(
        made,
        format!("{{\"agent\": {{\"x\": 1,\"roles\": {ROLES}}}}}")
    );
    let made = with_roles("{\"agent\": {}}", "agent", ROLES).expect("made");
    assert_eq!(made, format!("{{\"agent\": {{\"roles\": {ROLES}}}}}"));
}

#[test]
fn a_file_that_is_not_an_object_is_left_alone() {
    assert_eq!(with_roles("[1]", "agent", ROLES), None);
    assert_eq!(with_roles("{\"agent\": 3}", "agent", ROLES), None);
    assert_eq!(with_roles("{ not json", "agent", ROLES), None);
}
