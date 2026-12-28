use super::*;

#[test]
fn every_tool_passes_command_slash_conformance() {
    let unused = Path::new("/unused");
    for tool in Tool::PROVIDERS {
        assert_eq!(check(tool, unused), Checked::Passed, "{}", tool.name());
    }
}

#[test]
fn a_bad_list_fails_the_check() {
    let mut failures = Vec::new();
    check_list_shape(Tool::Claude, &[], &mut failures);
    assert!(!failures.is_empty());

    let bad = vec![Command {
        name: "/bad".into(),
        description: "two\nlines".into(),
        argument_hint: None,
        source: Source::BuiltIn,
        available: true,
    }];
    let mut failures = Vec::new();
    check_list_shape(Tool::Codex, &bad, &mut failures);
    assert!(failures.len() >= 2, "{failures:?}");
}

#[test]
fn a_wrong_route_fails_the_check() {
    let mut failures = Vec::new();
    check_routes(
        Tool::Codex,
        &[("/review", SlashRoute::Message)],
        &mut failures,
    );
    assert_eq!(failures.len(), 1, "{failures:?}");

    let mut failures = Vec::new();
    check_routes(
        Tool::Notchling,
        &[("/compact", SlashRoute::Terminal)],
        &mut failures,
    );
    assert_eq!(failures.len(), 1, "{failures:?}");
}
