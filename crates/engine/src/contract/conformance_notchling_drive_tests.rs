use super::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/conformance/notchling")
}

#[test]
fn each_driven_cell_passes() {
    for c in [
        Capability::SessionNew,
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::TurnInterrupt,
        Capability::SignalTurnFinished,
        Capability::TurnSend,
        Capability::TurnHold,
        Capability::TurnTakeBack,
        Capability::PromptPermission,
        Capability::PromptQuestion,
        Capability::SignalNeedsYou,
    ] {
        assert_eq!(
            check(Tool::Notchling, c, &root()),
            Checked::Passed,
            "{}",
            c.id()
        );
    }
}

#[test]
fn other_cells_and_other_tools_are_not_written() {
    assert_eq!(
        check(Tool::Notchling, Capability::TurnOptions, &root()),
        Checked::NotWritten
    );
    assert_eq!(
        check(Tool::Claude, Capability::SessionNew, &root()),
        Checked::NotWritten
    );
}

#[test]
fn a_missing_fixture_fails_the_removal_check() {
    let result = std::panic::catch_unwind(|| {
        check(
            Tool::Notchling,
            Capability::SessionRemove,
            Path::new("/definitely/not/here"),
        )
    });
    assert!(result.is_err());
}
