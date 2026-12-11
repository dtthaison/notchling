use super::*;

#[test]
fn a_failure_shows_once_the_turn_ended() {
    let row = preview("block").unwrap();
    assert!(shown(&row, AgentGroup::NeedsInput));
    assert!(shown(&row, AgentGroup::Completed));
    assert!(!shown(&row, AgentGroup::Working));
}

#[test]
fn a_green_pass_shows_and_a_quiet_pass_does_not() {
    let green = preview("pass").unwrap();
    assert!(shown(&green, AgentGroup::NeedsInput));
    let quiet = GateRow {
        why: Some("busy".to_owned()),
        ..green
    };
    assert!(!shown(&quiet, AgentGroup::NeedsInput));
}

#[test]
fn every_preview_kind_has_a_row() {
    for kind in ["block", "gave_up", "pass"] {
        assert!(preview(kind).is_some(), "{kind}");
    }
    assert!(preview("other").is_none());
}
