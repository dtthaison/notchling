use super::checks::Checks;
use super::landed::Ground;
use super::machine::{Command, Landing, Observation, Phase, State};
use super::support::{
    built, cfg, eject, failed, green, lands, member, pending, pull, ready, tested, NOW,
};
use crate::delivery::config::Train;

fn land_cycle(st: &mut State, c: &Train) {
    let cmds = st.advance(c, ready(&[1, 2, 3, 4, 5, 6]));
    let Some(Command::Build { members, .. }) = cmds.into_iter().next() else {
        panic!("no build");
    };
    let included: Vec<u64> = members.iter().map(|m| m.number).collect();
    st.advance(c, built("cand1", &included));
    st.advance(c, green());
    st.advance(c, Observation::Landed);
}

#[test]
fn a_new_train_is_idle() {
    let st = State::new(&cfg(2, 4));
    assert_eq!(st.next, 1);
    assert_eq!(st.sizing.size, 2);
    assert_eq!(st.phase, Phase::Idle);
    assert_eq!(st.position(), "idle");
    assert_eq!(st.landed, 0);
}

#[test]
fn ready_starts_a_build_of_the_first_pulls() {
    let c = cfg(2, 4);
    let mut st = State::new(&c);
    let cmds = st.advance(&c, ready(&[3, 1, 2]));
    assert_eq!(
        cmds,
        vec![Command::Build {
            n: 1,
            base: "m0".into(),
            members: vec![member(1), member(2)],
        }]
    );
    assert_eq!(st.next, 2);
    assert_eq!(st.position(), "building");
}

#[test]
fn a_held_project_builds_nothing() {
    let c = cfg(2, 4);
    let mut st = State::new(&c);
    st.hold_project("freeze");
    let cmds = st.advance(&c, ready(&[1]));
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "held: freeze".into()
        }]
    );
    assert_eq!(st.position(), "idle");
    assert_eq!(st.next, 1);
}

#[test]
fn an_empty_queue_is_idle() {
    let c = cfg(2, 4);
    let mut st = State::new(&c);
    let cmds = st.advance(&c, ready(&[]));
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "nothing ready".into()
        }]
    );
    assert_eq!(st.next, 1);
}

#[test]
fn a_held_pull_is_left_out_of_the_batch() {
    let c = cfg(3, 3);
    let mut st = State::new(&c);
    st.hold_pr(2, "wait");
    let cmds = st.advance(&c, ready(&[1, 2, 3]));
    assert_eq!(
        cmds,
        vec![Command::Build {
            n: 1,
            base: "m0".into(),
            members: vec![member(1), member(3)],
        }]
    );
    st.resume_pr(2);
    assert!(st.holds.prs.is_empty());
}

#[test]
fn a_new_ready_while_busy_waits_and_changes_nothing() {
    let c = cfg(2, 4);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2]));
    let before = st.clone();
    assert_eq!(st.advance(&c, ready(&[1, 2, 3])), vec![Command::Wait]);
    assert_eq!(st, before);
}

#[test]
fn a_build_moves_to_testing() {
    let c = cfg(2, 4);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2]));
    let cmds = st.advance(&c, built("cand1", &[1, 2]));
    assert_eq!(cmds, vec![Command::Wait]);
    match &st.phase {
        Phase::Testing(run) => {
            assert_eq!(run.n, 1);
            assert_eq!(run.base, "m0");
            assert_eq!(run.candidate, "cand1");
            assert_eq!(run.pushed_at, NOW);
            assert!(!run.rerun);
            assert!(run.retried.is_empty());
            assert_eq!(run.members, vec![member(1), member(2)]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_conflict_is_ejected_and_the_rest_is_tested() {
    let c = cfg(3, 3);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2, 3]));
    let cmds = st.advance(
        &c,
        Observation::Built {
            sha: "cand1".into(),
            included: vec![1, 3],
            ejected: vec![eject(2, "conflict")],
            now: NOW,
        },
    );
    assert_eq!(
        cmds,
        vec![Command::Eject(eject(2, "conflict")), Command::Wait]
    );
    assert_eq!(st.ejected.get(&2), Some(&"h2".to_string()));
    assert_eq!(st.sizing.size, 1);
    match &st.phase {
        Phase::Testing(run) => assert_eq!(run.members, vec![member(1), member(3)]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_build_with_no_member_left_goes_idle_with_the_ejects() {
    let c = cfg(2, 2);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2]));
    let cmds = st.advance(
        &c,
        Observation::Built {
            sha: "cand1".into(),
            included: vec![],
            ejected: vec![eject(1, "conflict"), eject(2, "conflict")],
            now: NOW,
        },
    );
    assert_eq!(
        cmds,
        vec![
            Command::Eject(eject(1, "conflict")),
            Command::Eject(eject(2, "conflict"))
        ]
    );
    assert_eq!(st.position(), "idle");
    assert_eq!(st.sizing.size, 1);
}

#[test]
fn a_build_with_nothing_in_it_and_no_ejects_is_idle() {
    let c = cfg(2, 2);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2]));
    let cmds = st.advance(&c, built("cand1", &[]));
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "nothing built".into()
        }]
    );
    assert_eq!(st.position(), "idle");
}

#[test]
fn a_build_without_a_commit_is_never_tested() {
    let c = cfg(2, 2);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1, 2]));
    let cmds = st.advance(&c, built("", &[1, 2]));
    assert!(!lands(&cmds));
    assert_eq!(st.position(), "idle");
}

#[test]
fn three_failed_builds_hold_the_project() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    for round in 1..=3u32 {
        st.advance(&c, ready(&[1]));
        let cmds = st.advance(
            &c,
            Observation::BuildFailed {
                reason: "no network".into(),
            },
        );
        assert_eq!(
            cmds,
            vec![Command::Idle {
                why: "no network".into()
            }]
        );
        assert_eq!(st.failures_in_row, round);
        assert_eq!(st.holds.project.is_some(), round == 3);
    }
    assert_eq!(
        st.holds.project.as_deref(),
        Some("three builds failed in a row")
    );
    let cmds = st.advance(&c, ready(&[1]));
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "held: three builds failed in a row".into()
        }]
    );
}

#[test]
fn resuming_the_project_clears_the_counters() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.failures_in_row = 3;
    st.flakes_in_row = 3;
    st.hold_project("three builds failed in a row");
    st.resume_project();
    assert!(st.holds.project.is_none());
    assert_eq!(st.failures_in_row, 0);
    assert_eq!(st.flakes_in_row, 0);
}

#[test]
fn pending_checks_wait() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    let before = st.clone();
    assert_eq!(st.advance(&c, pending()), vec![Command::Wait]);
    assert_eq!(st, before);
}

#[test]
fn green_checks_land_the_tested_commit() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    let cmds = st.advance(&c, green());
    assert_eq!(
        cmds,
        vec![Command::Land {
            base: "m0".into(),
            sha: "cand1".into(),
            members: vec![member(1), member(2)],
        }]
    );
    assert_eq!(st.position(), "landing");
}

#[test]
fn the_first_failure_reruns_the_failed_checks() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(
        cmds,
        vec![Command::Rerun {
            sha: "cand1".into(),
            names: vec!["unit".into()],
        }]
    );
    match &st.phase {
        Phase::Testing(run) => {
            assert!(run.rerun);
            assert_eq!(run.retried, vec!["unit".to_string()]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_green_after_a_rerun_is_a_flake_and_never_lands() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, green());
    assert_eq!(
        cmds,
        vec![Command::Diagnose {
            sha: "cand1".into(),
            names: vec!["unit".into()],
        }]
    );
    assert!(!lands(&cmds));
    assert_eq!(st.position(), "diagnosing");
    assert_eq!(st.flakes_in_row, 1);
    assert_eq!(st.advance(&c, green()), vec![Command::Wait]);
    assert_eq!(st.position(), "diagnosing");
}

#[test]
fn a_single_pull_that_fails_twice_is_ejected() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[4]));
    st.advance(&c, built("cand1", &[4]));
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(cmds, vec![Command::Eject(eject(4, "failed unit twice"))]);
    assert_eq!(st.ejected.get(&4), Some(&"h4".to_string()));
    assert_eq!(st.position(), "idle");
    assert_eq!(st.failures_in_row, 0);
    assert_eq!(
        st.advance(&c, ready(&[4])),
        vec![Command::Idle {
            why: "nothing ready".into()
        }]
    );
}

#[test]
fn an_ejected_pull_with_a_new_head_is_tried_again() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.ejected.insert(4, "h4".into());
    let mut fresh = pull(4);
    fresh.head = "h4b".into();
    let cmds = st.advance(
        &c,
        Observation::Ready {
            main: "m0".into(),
            pulls: vec![fresh],
            now: NOW,
        },
    );
    assert!(matches!(cmds.as_slice(), [Command::Build { n: 1, .. }]));
}

#[test]
fn a_batch_that_fails_twice_starts_a_bisect() {
    let c = cfg(3, 3);
    let mut st = tested(&c, &[1, 2, 3]);
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(
        cmds,
        vec![Command::Build {
            n: 2,
            base: "m0".into(),
            members: vec![member(1)],
        }]
    );
    assert_eq!(st.position(), "bisecting");
    assert_eq!(st.next, 3);
}

#[test]
fn a_timeout_idles_halves_the_batch_and_counts_a_failure() {
    let c = cfg(4, 4);
    let mut st = tested(&c, &[1, 2]);
    let cmds = st.advance(
        &c,
        Observation::Checks {
            result: Checks::TimedOut(vec!["unit".into()]),
            now: NOW,
        },
    );
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "timed out: unit".into()
        }]
    );
    assert!(!lands(&cmds));
    assert_eq!(st.position(), "idle");
    assert_eq!(st.sizing.size, 2);
    assert_eq!(st.failures_in_row, 1);
    assert_eq!(st.last.as_deref(), Some("timed out: unit"));
}

#[test]
fn landing_counts_the_batch_and_clears_the_counters() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.ejected.insert(1, "old".into());
    st.priority.insert(2);
    st.failures_in_row = 2;
    st.flakes_in_row = 1;
    st.advance(&c, green());
    let cmds = st.advance(&c, Observation::Landed);
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "landed".into()
        }]
    );
    assert_eq!(st.landed, 2);
    assert_eq!(st.failures_in_row, 0);
    assert_eq!(st.flakes_in_row, 0);
    assert!(st.ejected.is_empty());
    assert!(st.priority.is_empty());
    assert_eq!(st.last.as_deref(), Some("landed #1 #2 at cand1"));
    assert_eq!(st.sizing.clean, 1);
    assert_eq!(st.position(), "idle");
}

#[test]
fn five_clean_landings_grow_the_batch() {
    let c = cfg(2, 6);
    let mut st = State::new(&c);
    for _ in 0..5 {
        land_cycle(&mut st, &c);
    }
    assert_eq!(st.sizing.size, 4);
    assert_eq!(st.sizing.clean, 0);
    assert_eq!(st.landed, 10);
}

#[test]
fn the_last_line_cuts_the_commit_to_seven_characters() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1]));
    st.advance(&c, built("0123456789abcdef", &[1]));
    st.advance(&c, green());
    st.advance(&c, Observation::Landed);
    assert_eq!(st.last.as_deref(), Some("landed #1 at 0123456"));
}

#[test]
fn main_moving_drops_the_ejects_and_lands_nothing() {
    let c = cfg(4, 4);
    let mut st = State::new(&c);
    st.phase = Phase::Landing(Landing {
        base: "m0".into(),
        sha: "cand1".into(),
        members: vec![member(1)],
        then: vec![eject(2, "broke unit in a batch of 2")],
        bisected: true,
        waited: 0,
        ground: None,
    });
    let cmds = st.advance(&c, Observation::MainMoved);
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "main moved".into()
        }]
    );
    assert!(st.ejected.is_empty());
    assert_eq!(st.landed, 0);
    assert_eq!(st.sizing.size, 4);
    assert_eq!(st.position(), "idle");
}

#[test]
fn a_bisected_landing_ejects_after_it_lands() {
    let c = cfg(4, 4);
    let mut st = State::new(&c);
    st.phase = Phase::Landing(Landing {
        base: "m0".into(),
        sha: "cand1".into(),
        members: vec![member(1)],
        then: vec![eject(2, "broke unit in a batch of 2")],
        bisected: true,
        waited: 0,
        ground: None,
    });
    let cmds = st.advance(&c, Observation::Landed);
    assert_eq!(
        cmds,
        vec![
            Command::Eject(eject(2, "broke unit in a batch of 2")),
            Command::Idle {
                why: "landed".into()
            }
        ]
    );
    assert_eq!(st.ejected.get(&2), Some(&"h2".to_string()));
    assert_eq!(st.sizing.size, 2);
    assert_eq!(st.sizing.clean, 0);
    assert_eq!(st.landed, 1);
}

#[test]
fn a_landing_that_waits_keeps_when_it_began_and_lands_on_what_it_found() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1]));
    st.advance(&c, built("cand1", &[1]));
    st.advance(&c, green());
    for now in [NOW, NOW + 60] {
        let cmds = st.advance(&c, Observation::Waits { now });
        assert_eq!(cmds, vec![Command::Wait]);
        let Phase::Landing(landing) = &st.phase else {
            panic!("{:?}", st.phase);
        };
        assert_eq!(landing.waited, NOW);
    }
    let ground = Ground {
        mark: 41,
        failed: vec!["guard".into()],
        unsure: Vec::new(),
    };
    let cmds = st.advance(&c, Observation::Cleared(ground.clone()));
    assert!(lands(&cmds));
    let Phase::Landing(landing) = &st.phase else {
        panic!("{:?}", st.phase);
    };
    assert_eq!(landing.ground, Some(ground));
    assert_eq!(st.mark_of("cand1"), 0);
    st.advance(&c, Observation::Landed);
    assert_eq!(st.mark_of("cand1"), 41);
    assert_eq!(st.mark_of("m0"), 0);
}

#[test]
fn a_landing_saved_by_an_older_version_goes_on() {
    let c = cfg(1, 1);
    let mut st = State::new(&c);
    st.advance(&c, ready(&[1]));
    st.advance(&c, built("cand1", &[1]));
    st.advance(&c, green());
    let mut text = serde_json::to_value(&st).unwrap();
    text.as_object_mut().unwrap().remove("tip");
    let saved = text.to_string();
    let saved = saved
        .replace("\"waited\":0,", "")
        .replace(",\"waited\":0", "")
        .replace("\"ground\":null,", "")
        .replace(",\"ground\":null", "");
    assert!(!saved.contains("ground") && !saved.contains("waited"));
    let mut old: State = serde_json::from_str(&saved).unwrap();
    assert_eq!(old, st);
    old.advance(&c, Observation::Landed);
    assert_eq!(old.landed, 1);
    assert_eq!(old.tip, None);
}

#[test]
fn a_rerun_seen_before_the_state_knew_of_it_is_the_retry_and_is_never_asked_for_again() {
    let c = cfg(1, 4);
    let names = vec!["rust-test".to_string()];
    let seen = |result: Checks| {
        let mut st = State::new(&c);
        st.advance(&c, ready(&[1]));
        st.advance(&c, built("cand1", &[1]));
        let retried = Observation::Retried {
            names: names.clone(),
            result,
        };
        let cmds = st.advance(&c, retried);
        (st, cmds)
    };
    let (_, cmds) = seen(Checks::Failed(names.clone()));
    assert!(
        matches!(cmds.as_slice(), [Command::Eject(e)] if e.number == 1),
        "{cmds:?}"
    );
    let (_, cmds) = seen(Checks::Green);
    assert!(
        matches!(cmds.first(), Some(Command::Diagnose { .. })),
        "{cmds:?}"
    );
    let (st, cmds) = seen(Checks::Pending);
    assert_eq!(cmds, vec![Command::Wait]);
    match st.phase {
        Phase::Testing(run) => assert!(run.rerun && run.retried == names),
        other => panic!("{other:?}"),
    }
}
