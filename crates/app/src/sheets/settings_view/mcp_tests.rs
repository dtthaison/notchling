use super::*;

#[test]
fn the_editor_is_cleared_only_when_an_add_succeeds() {
    let mut ui = McpUi {
        busy: true,
        clear_editor: true,
        ..McpUi::default()
    };
    assert!(ui.finish(Ok(String::new())));
    assert!(!ui.busy && !ui.clear_editor);
    ui.busy = true;
    ui.clear_editor = true;
    assert!(!ui.finish(Err("refused".into())));
    assert!(!ui.clear_editor);
    ui.busy = true;
    assert!(!ui.finish(Ok("done".into())));
}

#[test]
fn a_success_without_words_shows_no_row_and_a_failure_shows_its_words() {
    let mut ui = McpUi::default();
    ui.finish(Ok(String::new()));
    assert_eq!(ui.result, None);
    ui.finish(Ok("2 added".into()));
    assert_eq!(ui.result, Some(("2 added".into(), false)));
    ui.finish(Err("no".into()));
    assert_eq!(ui.result, Some(("no".into(), true)));
}

#[test]
fn the_buttons_are_disabled_while_a_call_runs() {
    let mut ui = McpUi::default();
    assert_eq!(ui.button_state(), PartState::Rest);
    ui.busy = true;
    assert_eq!(ui.button_state(), PartState::Disabled);
}
