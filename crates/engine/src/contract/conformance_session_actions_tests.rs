use super::*;
use crate::contract::{conformance, Registry};

fn root(tool: Tool) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance")
        .join(tool.name())
}

#[test]
fn each_session_action_cell_passes_across_claude_codex_and_antigravity() {
    let registry = Registry::standard();
    for tool in [Tool::Claude, Tool::Codex, Tool::Antigravity] {
        let fixture = root(tool);
        for c in [
            Capability::SessionStop,
            Capability::SessionRemove,
            Capability::TurnInterrupt,
        ] {
            assert_eq!(
                check(tool, c, &fixture),
                Checked::Passed,
                "{} {}",
                tool.name(),
                c.id()
            );
            assert_eq!(
                conformance::check(&registry, tool, c, &fixture),
                Checked::Passed,
                "top-level {} {}",
                tool.name(),
                c.id()
            );
        }
    }
}

#[test]
fn notchling_and_other_capabilities_remain_separate() {
    let fixture = root(Tool::Notchling);
    let registry = Registry::standard();
    for c in [
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::TurnInterrupt,
    ] {
        assert_eq!(check(Tool::Notchling, c, &fixture), Checked::NotWritten);
        assert_eq!(
            conformance::check(&registry, Tool::Notchling, c, &fixture),
            Checked::Passed,
            "notchling {}",
            c.id()
        );
    }
    assert_eq!(
        check(Tool::Claude, Capability::SessionNew, &root(Tool::Claude)),
        Checked::NotWritten
    );
}

#[test]
fn missing_fixtures_fail_each_session_action_check() {
    for tool in [Tool::Claude, Tool::Codex, Tool::Antigravity] {
        for c in [
            Capability::SessionStop,
            Capability::SessionRemove,
            Capability::TurnInterrupt,
        ] {
            let result =
                std::panic::catch_unwind(|| check(tool, c, Path::new("/definitely/not/here")));
            assert!(
                result.is_err(),
                "{} {} unexpectedly passed without its fixture",
                tool.name(),
                c.id()
            );
        }
    }
}
