use super::*;

#[test]
fn the_options_cell_passes_for_notchling() {
    assert_eq!(
        check(
            Tool::Notchling,
            Capability::TurnOptions,
            Path::new("/unused")
        ),
        Checked::Passed
    );
}

#[test]
fn other_tools_and_cells_are_not_written() {
    for (tool, c) in [
        (Tool::Claude, Capability::TurnOptions),
        (Tool::Notchling, Capability::TurnSend),
    ] {
        assert_eq!(check(tool, c, Path::new("/unused")), Checked::NotWritten);
    }
}
