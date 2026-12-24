use super::machine::{Command, Observation, Phase};
use super::recheck::judge;
use super::support::{cfg, green, member, tested};
use super::types::{Refusal, Standing};

fn good(number: u64) -> Standing {
    Standing {
        number,
        open: true,
        head: format!("h{number}"),
        approved_at_head: true,
        changes_requested: false,
        mergeable: Some(true),
    }
}

#[test]
fn members_that_are_unchanged_approved_and_open_are_all_good() {
    let members = [member(1), member(2)];
    assert!(judge(&members, &[good(1), good(2)]).is_empty());
}

#[test]
fn a_mergeability_the_host_has_not_computed_yet_is_not_a_refusal() {
    let mut seen = good(1);
    seen.mergeable = None;
    assert!(judge(&[member(1)], &[seen]).is_empty());
}

#[test]
fn a_head_that_moved_after_the_test_is_refused_and_may_return_with_its_new_head() {
    let mut seen = good(2);
    seen.head = "h2-new".into();
    let out = judge(&[member(1), member(2)], &[good(1), seen]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].eject.number, 2);
    assert_eq!(out[0].eject.head, "h2");
    assert!(out[0].eject.reason.contains("head moved"));
    assert!(!out[0].approval);
}

#[test]
fn a_dismissed_approval_is_refused() {
    let mut seen = good(1);
    seen.approved_at_head = false;
    let out = judge(&[member(1)], &[seen]);
    assert!(out[0].eject.reason.contains("approval is gone"));
    assert!(out[0].approval);
}

#[test]
fn changes_requested_mid_train_is_refused_even_when_an_approval_is_still_there() {
    let mut seen = good(1);
    seen.changes_requested = true;
    let out = judge(&[member(1)], &[seen]);
    assert!(out[0].eject.reason.contains("changes were requested"));
}

#[test]
fn a_closed_or_missing_pull_is_refused() {
    let mut closed = good(1);
    closed.open = false;
    let out = judge(&[member(1), member(2)], &[closed]);
    assert_eq!(out.len(), 2);
    assert!(out
        .iter()
        .all(|r| r.eject.reason.contains("closed or is gone")));
}

#[test]
fn a_pull_that_no_longer_merges_is_refused() {
    let mut seen = good(1);
    seen.mergeable = Some(false);
    let out = judge(&[member(1)], &[seen]);
    assert!(out[0].eject.reason.contains("merges cleanly"));
}

fn landing(numbers: &[u64]) -> (super::machine::State, crate::delivery::config::Train) {
    let c = cfg(4, 4);
    let mut st = tested(&c, numbers);
    let cmds = st.advance(&c, green());
    assert!(matches!(cmds[0], Command::Land { .. }));
    assert_eq!(st.position(), "landing");
    (st, c)
}

fn refused(refusals: Vec<Refusal>) -> Observation {
    Observation::Refused { refusals }
}

#[test]
fn a_refused_landing_ejects_the_member_goes_idle_and_lands_nothing() {
    let (mut st, c) = landing(&[1, 2]);
    let out = judge(
        &[member(1), member(2)],
        &[good(1), {
            let mut s = good(2);
            s.head = "other".into();
            s
        }],
    );
    let cmds = st.advance(&c, refused(out));
    assert!(cmds
        .iter()
        .any(|c| matches!(c, Command::Eject(e) if e.number == 2)));
    assert!(cmds.iter().any(|c| matches!(c, Command::Idle { .. })));
    assert!(!cmds.iter().any(|c| matches!(c, Command::Land { .. })));
    assert_eq!(st.phase, Phase::Idle);
    assert_eq!(st.landed, 0);
    assert_eq!(st.ejected.get(&2).map(String::as_str), Some("h2"));
    assert!(st.last.as_deref().is_some_and(|l| l.contains("#2")));
}

#[test]
fn a_member_that_lost_its_approval_may_return_when_it_is_approved_again_at_the_same_head() {
    let (mut st, c) = landing(&[1]);
    let mut seen = good(1);
    seen.approved_at_head = false;
    st.advance(&c, refused(judge(&[member(1)], &[seen])));
    assert!(st.ejected.is_empty());
    let cmds = st.advance(&c, super::support::ready(&[1]));
    assert!(matches!(cmds[0], Command::Build { .. }));
}

#[test]
fn a_refused_landing_after_a_bisect_still_sends_back_the_culprit() {
    let c = cfg(4, 4);
    let mut st = tested(&c, &[1, 2]);
    st.phase = Phase::Landing(super::machine::Landing {
        base: "m0".into(),
        sha: "cand1".into(),
        members: vec![member(1)],
        then: vec![super::support::eject(2, "failed rust-test")],
        bisected: true,
        waited: 0,
        ground: None,
    });
    let mut seen = good(1);
    seen.changes_requested = true;
    let cmds = st.advance(&c, refused(judge(&[member(1)], &[seen])));
    let sent: Vec<u64> = cmds
        .iter()
        .filter_map(|c| match c {
            Command::Eject(e) => Some(e.number),
            _ => None,
        })
        .collect();
    assert_eq!(sent, vec![1, 2]);
    assert_eq!(st.phase, Phase::Idle);
}

#[test]
fn a_refusal_outside_landing_changes_nothing() {
    let c = cfg(2, 2);
    let mut st = tested(&c, &[1]);
    let cmds = st.advance(&c, refused(Vec::new()));
    assert_eq!(cmds, vec![Command::Wait]);
    assert_eq!(st.position(), "testing");
}
