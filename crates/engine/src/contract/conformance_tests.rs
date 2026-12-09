use super::*;
use std::path::PathBuf;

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

#[test]
fn the_wired_notchling_surfaces_name_their_conformance_suites() {
    let registry = Registry::standard();
    for c in [
        Capability::AccountManage,
        Capability::SessionRowAccount,
        Capability::SessionNewApp,
        Capability::SessionNewAgent,
    ] {
        assert!(registry.is_wired(Tool::Notchling, c), "{}", c.id());
        assert!(
            matches!(
                check(&registry, Tool::Notchling, c, Path::new("/unused")),
                Checked::CoveredBy(_)
            ),
            "{}",
            c.id()
        );
    }
}
