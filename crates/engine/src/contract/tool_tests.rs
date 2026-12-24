use super::{Capability, Group, Tool};

#[test]
fn tool_reads_agy_and_writes_antigravity() {
    assert_eq!(Tool::parse("agy"), Some(Tool::Antigravity));
    assert_eq!(
        serde_json::from_str::<Tool>("\"agy\"").unwrap(),
        Tool::Antigravity
    );
    assert_eq!(
        serde_json::to_string(&Tool::Antigravity).unwrap(),
        "\"antigravity\""
    );
    assert_eq!(Tool::parse("gemini"), None);
    assert_eq!(Tool::parse("notchling"), Some(Tool::Notchling));
    assert_eq!(Tool::parse("notchling-agent"), Some(Tool::Notchling));
    assert_eq!(Tool::Notchling.title(), "Notchling Agent");
    assert_eq!(
        serde_json::to_string(&Tool::Notchling).unwrap(),
        "\"notchling\""
    );
    assert_eq!(Tool::Antigravity.name(), "antigravity");
}

#[test]
fn row_ids_name_their_tool() {
    assert_eq!(Tool::of_row("aa11bb22"), Some(Tool::Claude));
    assert_eq!(
        Tool::of_row("6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2c"),
        Some(Tool::Claude)
    );
    assert_eq!(Tool::of_row("codex:t1"), Some(Tool::Codex));
    assert_eq!(Tool::of_row("codex-new:1"), Some(Tool::Codex));
    for id in ["agy:c1", "agy-new:1", "antigravity:c1", "antigravity-new:1"] {
        assert_eq!(Tool::of_row(id), Some(Tool::Antigravity), "{id}");
    }
    assert_eq!(Tool::of_row("notchling:s1"), Some(Tool::Notchling));
    assert_eq!(Tool::of_row("notchling-new:1"), Some(Tool::Notchling));
    assert_eq!(Tool::Notchling.row_prefix(), "notchling:");
    assert_eq!(Tool::Claude.row_prefix(), "");
    assert_eq!(Tool::Codex.row_prefix(), "codex:");
    assert_eq!(Tool::Antigravity.row_prefix(), "antigravity:");
}

#[test]
fn a_session_id_without_a_prefix_is_claude_code_and_an_unknown_prefix_has_no_tool() {
    for (id, tool) in [
        ("codex:t1", Tool::Codex),
        ("codex-new:1", Tool::Codex),
        ("agy:a1", Tool::Antigravity),
        ("agy-new:a1", Tool::Antigravity),
        ("antigravity:a1", Tool::Antigravity),
        ("antigravity-new:a1", Tool::Antigravity),
        ("notchling:s1", Tool::Notchling),
        ("notchling-new:1", Tool::Notchling),
        ("claude-new:1", Tool::Claude),
        ("aa11bb22", Tool::Claude),
        ("term-1", Tool::Claude),
    ] {
        assert_eq!(Tool::of_session(id), Some(tool), "{id}");
    }
    for id in ["", "gemini:abc", "job:abcd1234"] {
        assert_eq!(Tool::of_session(id), None, "{id}");
    }
    assert_eq!(Tool::of_row("claude-new:1"), Some(Tool::Claude));
}

#[test]
fn a_row_of_no_known_tool_has_no_tool() {
    for id in [
        "zz:1",
        "",
        "not-a-uuid",
        "zz:6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2c",
        "6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2",
        "6f1c2a9e3b7d4e219a0c5d8e7f6a1b2c",
        "aa11bb2z",
        "aa11bb223",
    ] {
        assert_eq!(Tool::of_row(id), None, "{id}");
    }
}

#[test]
fn sixty_one_capabilities_with_unique_ids() {
    assert_eq!(Capability::ALL.len(), 61);
    let mut seen = std::collections::HashSet::new();
    for c in Capability::ALL {
        assert!(seen.insert(c.id()), "{} twice", c.id());
        let dots = c.id().bytes().filter(|b| *b == b'.').count();
        assert!((1..=2).contains(&dots), "{}", c.id());
        assert!(
            c.id()
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'.'),
            "{}",
            c.id()
        );
        assert_eq!(Capability::parse(c.id()), Some(c));
        assert!(!c.title().is_empty() && c.title().chars().count() <= 40);
    }
    let counts: Vec<usize> = Group::ALL
        .iter()
        .map(|g| Capability::ALL.iter().filter(|c| c.group() == *g).count())
        .collect();
    assert_eq!(counts, [20, 4, 5, 3, 10, 6, 2, 3, 2, 1, 5]);
    let order: Vec<Group> = Capability::ALL.iter().map(|c| c.group()).collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
}

#[test]
fn catalog_tool_is_the_contract_tool() {
    let t: crate::catalog::Tool = Tool::Codex;
    assert_eq!(t, Tool::Codex);
}
