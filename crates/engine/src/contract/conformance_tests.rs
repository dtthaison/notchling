use super::*;
use std::path::PathBuf;

#[test]
fn the_notchling_visualize_cell_is_checked_from_the_top() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/conformance/notchling");
    let registry = Registry::standard();
    assert_eq!(
        check(
            &registry,
            Tool::Notchling,
            Capability::ConversationVisualize,
            &root
        ),
        Checked::Passed
    );
}

#[test]
fn the_notchling_turn_cells_are_checked_from_the_top() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/conformance/notchling");
    let registry = Registry::standard();
    for c in [
        Capability::TurnSend,
        Capability::TurnHold,
        Capability::TurnTakeBack,
    ] {
        assert_eq!(
            check(&registry, Tool::Notchling, c, &root),
            Checked::Passed,
            "{}",
            c.id()
        );
    }
}
