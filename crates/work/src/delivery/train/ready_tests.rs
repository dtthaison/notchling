use super::ready::{eligible, NotReady};
use super::support::pull;

#[test]
fn a_ready_pull_is_eligible() {
    assert_eq!(eligible(&pull(1)), Ok(()));
}

#[test]
fn the_reasons_come_in_order() {
    let mut p = pull(1);
    p.draft = true;
    p.approved_at_head = false;
    p.gate_ok = false;
    p.checks_green = false;
    p.base_resolvable = false;
    assert_eq!(eligible(&p), Err(NotReady::Draft));
    p.draft = false;
    assert_eq!(eligible(&p), Err(NotReady::NotApproved));
    p.approved_at_head = true;
    assert_eq!(eligible(&p), Err(NotReady::GateNotPassed));
    p.gate_ok = true;
    assert_eq!(eligible(&p), Err(NotReady::ChecksNotGreen));
    p.checks_green = true;
    assert_eq!(eligible(&p), Err(NotReady::NoMergeBase));
    p.base_resolvable = true;
    assert_eq!(eligible(&p), Ok(()));
}

#[test]
fn a_pull_nobody_approved_is_never_eligible() {
    let mut p = pull(2);
    p.approved_at_head = false;
    assert_eq!(eligible(&p), Err(NotReady::NotApproved));
}

#[test]
fn the_reasons_have_names() {
    assert_eq!(NotReady::Draft.as_str(), "draft");
    assert_eq!(NotReady::NotApproved.as_str(), "not_approved");
    assert_eq!(NotReady::GateNotPassed.as_str(), "gate_not_passed");
    assert_eq!(NotReady::ChecksNotGreen.as_str(), "checks_not_green");
    assert_eq!(NotReady::NoMergeBase.as_str(), "no_merge_base");
}
