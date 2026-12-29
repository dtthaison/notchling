use super::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/conformance/notchling")
}

#[test]
fn each_wired_cell_passes_over_the_fixture() {
    for c in [
        Capability::SessionList,
        Capability::SessionStatus,
        Capability::FolderTrust,
        Capability::ConversationRead,
        Capability::ConversationFollow,
        Capability::ConversationContext,
        Capability::UsageCost,
        Capability::CatalogModels,
        Capability::SearchText,
        Capability::CommandSlash,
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
        check(Tool::Notchling, Capability::SessionNew, &root()),
        Checked::NotWritten
    );
    assert_eq!(
        check(Tool::Codex, Capability::SessionList, &root()),
        Checked::NotWritten
    );
}

#[test]
fn the_surface_cells_are_checked_by_the_app_and_daemon_tests_not_here() {
    for c in [
        Capability::AccountManage,
        Capability::SessionRowAccount,
        Capability::SessionNewApp,
        Capability::SessionNewAgent,
    ] {
        assert_eq!(
            check(Tool::Notchling, c, &root()),
            Checked::NotWritten,
            "{}",
            c.id()
        );
    }
}

#[test]
fn a_missing_fixture_fails_the_check() {
    let result = std::panic::catch_unwind(|| {
        check(
            Tool::Notchling,
            Capability::SessionList,
            Path::new("/definitely/not/here"),
        )
    });
    assert!(result.is_err());
}
