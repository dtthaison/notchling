use super::checks::Checks;
use super::machine::{Command, Observation, Phase, Probe, State};
use super::support::{built, cfg, eject, failed, green, member, pending, ready, NOW};
use super::types::Eject;
use crate::delivery::config::Train;
use std::collections::{BTreeMap, BTreeSet};

struct Sim {
    state: State,
    commands: Vec<Command>,
    lands: Vec<(String, Vec<u64>)>,
    ejects: Vec<Eject>,
    shas: BTreeMap<String, Vec<u64>>,
    green: BTreeSet<String>,
}

fn verdict(sim: &mut Sim, sha: &str, culprit: Option<u64>) -> Checks {
    let hit = culprit.is_some_and(|c| sim.shas.get(sha).is_some_and(|m| m.contains(&c)));
    if hit {
        return Checks::Failed(vec!["unit".to_string()]);
    }
    sim.green.insert(sha.to_string());
    Checks::Green
}

fn drive(k: u64, culprit: Option<u64>) -> Sim {
    let size = u32::try_from(k).expect("small");
    let c = cfg(size, size);
    let all: Vec<u64> = (1..=k).collect();
    let mut sim = Sim {
        state: State::new(&c),
        commands: Vec::new(),
        lands: Vec::new(),
        ejects: Vec::new(),
        shas: BTreeMap::new(),
        green: BTreeSet::new(),
    };
    let mut obs = Some(ready(&all));
    let mut current = String::new();
    let mut steps = 0;
    while let Some(o) = obs.take() {
        steps += 1;
        assert!(steps < 200, "the train did not settle");
        let cmds = sim.state.advance(&c, o);
        sim.commands.extend(cmds.iter().cloned());
        for cmd in cmds {
            match cmd {
                Command::Build { n, members, .. } => {
                    let sha = format!("c{n}");
                    let numbers: Vec<u64> = members.iter().map(|m| m.number).collect();
                    sim.shas.insert(sha.clone(), numbers.clone());
                    current = sha.clone();
                    obs = Some(built(&sha, &numbers));
                }
                Command::Wait => {
                    let result = verdict(&mut sim, &current, culprit);
                    obs = Some(Observation::Checks { result, now: NOW });
                }
                Command::Rerun { sha, .. } => {
                    let result = verdict(&mut sim, &sha, culprit);
                    current = sha;
                    obs = Some(Observation::Checks { result, now: NOW });
                }
                Command::Land { sha, members, .. } => {
                    let numbers = members.iter().map(|m| m.number).collect();
                    sim.lands.push((sha, numbers));
                    obs = Some(Observation::Landed);
                }
                Command::Eject(e) => sim.ejects.push(e),
                Command::Idle { .. } | Command::Diagnose { .. } | Command::Quarantine { .. } => {}
            }
        }
    }
    sim
}

fn check(k: u64, culprit: Option<u64>) {
    let sim = drive(k, culprit);
    let tag = format!("k={k} culprit={culprit:?}");
    assert_eq!(sim.state.position(), "idle", "{tag}");
    assert!(sim.shas.len() <= 4, "{tag}: {} builds", sim.shas.len());
    for (sha, members) in &sim.lands {
        assert!(sim.green.contains(sha), "{tag}: landed an untested commit");
        assert_eq!(sim.shas.get(sha), Some(members), "{tag}");
        let culprit_in = culprit.is_some_and(|c| members.contains(&c));
        assert!(!culprit_in, "{tag}: landed the culprit");
    }
    match culprit {
        None => {
            let all: Vec<u64> = (1..=k).collect();
            assert_eq!(sim.lands.len(), 1, "{tag}");
            assert_eq!(sim.lands[0].1, all, "{tag}");
            assert!(sim.ejects.is_empty(), "{tag}");
            assert_eq!(sim.state.landed, k, "{tag}");
        }
        Some(c) => {
            let prefix: Vec<u64> = (1..c).collect();
            if prefix.is_empty() {
                assert!(sim.lands.is_empty(), "{tag}");
            } else {
                assert_eq!(sim.lands.len(), 1, "{tag}");
                assert_eq!(sim.lands[0].1, prefix, "{tag}");
            }
            assert_eq!(sim.ejects.len(), 1, "{tag}");
            assert_eq!(sim.ejects[0].number, c, "{tag}");
            assert_eq!(sim.ejects[0].head, format!("h{c}"), "{tag}");
            assert_eq!(sim.state.ejected.len(), 1, "{tag}");
            assert_eq!(sim.state.ejected.get(&c), Some(&format!("h{c}")), "{tag}");
            assert_eq!(sim.state.landed, c - 1, "{tag}");
        }
    }
    for cmd in &sim.commands {
        if let Command::Land { sha, .. } = cmd {
            assert!(sim.green.contains(sha), "{tag}");
        }
    }
}

fn bisecting(k: u64) -> (Train, State) {
    let size = u32::try_from(k).expect("small");
    let c = cfg(size, size);
    let all: Vec<u64> = (1..=k).collect();
    let mut st = State::new(&c);
    st.advance(&c, ready(&all));
    st.advance(&c, built("c1", &all));
    st.advance(&c, failed(&["unit"]));
    st.advance(&c, failed(&["unit"]));
    (c, st)
}

#[test]
fn a_batch_of_six_lands_the_good_prefix_and_ejects_the_first_failing_pull() {
    for culprit in 1..=6 {
        check(6, Some(culprit));
    }
}

#[test]
fn a_batch_of_six_with_no_culprit_lands_whole() {
    check(6, None);
}

#[test]
fn every_batch_size_finds_every_culprit() {
    for k in 1..=8 {
        check(k, None);
        for culprit in 1..=k {
            check(k, Some(culprit));
        }
    }
}

#[test]
fn the_first_probe_is_the_lower_half() {
    let (_, st) = bisecting(4);
    assert_eq!(st.next, 3);
    match &st.phase {
        Phase::Bisecting(b) => {
            assert_eq!((b.lo, b.hi), (0, 4));
            assert_eq!(b.probe, Probe::Building { n: 2, len: 2 });
            assert_eq!(b.failed, vec!["unit".to_string()]);
            assert!(b.best.is_none());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_first_probe_asks_for_the_first_members() {
    let c = cfg(4, 4);
    let all = [1, 2, 3, 4];
    let mut st = State::new(&c);
    st.advance(&c, ready(&all));
    st.advance(&c, built("c1", &all));
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(
        cmds,
        vec![Command::Build {
            n: 2,
            base: "m0".into(),
            members: vec![member(1), member(2)],
        }]
    );
}

#[test]
fn a_probe_that_lost_a_member_abandons_the_bisect() {
    let (c, mut st) = bisecting(4);
    let cmds = st.advance(&c, built("c2", &[1]));
    assert!(matches!(cmds.as_slice(), [Command::Idle { .. }]));
    assert_eq!(st.position(), "idle");
    assert!(st.ejected.is_empty());
    assert_eq!(st.landed, 0);
}

#[test]
fn a_probe_with_other_members_abandons_the_bisect() {
    let (c, mut st) = bisecting(4);
    let cmds = st.advance(&c, built("c2", &[1, 3]));
    assert!(matches!(cmds.as_slice(), [Command::Idle { .. }]));
    assert_eq!(st.position(), "idle");
}

#[test]
fn a_probe_build_that_fails_abandons_the_bisect() {
    let (c, mut st) = bisecting(4);
    let cmds = st.advance(
        &c,
        Observation::BuildFailed {
            reason: "cannot fetch".into(),
        },
    );
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "cannot fetch".into()
        }]
    );
    assert_eq!(st.position(), "idle");
}

#[test]
fn a_probe_waits_while_its_checks_are_pending() {
    let (c, mut st) = bisecting(4);
    st.advance(&c, built("c2", &[1, 2]));
    let before = st.clone();
    assert_eq!(st.advance(&c, pending()), vec![Command::Wait]);
    assert_eq!(st, before);
}

#[test]
fn a_probe_that_fails_once_is_rerun() {
    let (c, mut st) = bisecting(4);
    st.advance(&c, built("c2", &[1, 2]));
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(
        cmds,
        vec![Command::Rerun {
            sha: "c2".into(),
            names: vec!["unit".into()],
        }]
    );
    assert_eq!(st.position(), "bisecting");
}

#[test]
fn a_probe_flake_abandons_the_bisect_and_never_lands() {
    let (c, mut st) = bisecting(4);
    st.advance(&c, built("c2", &[1, 2]));
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, green());
    assert_eq!(
        cmds,
        vec![Command::Diagnose {
            sha: "c2".into(),
            names: vec!["unit".into()],
        }]
    );
    assert_eq!(st.position(), "diagnosing");
    assert_eq!(st.flakes_in_row, 1);
    assert_eq!(st.landed, 0);
}

#[test]
fn a_probe_that_times_out_abandons_the_bisect() {
    let (c, mut st) = bisecting(4);
    st.advance(&c, built("c2", &[1, 2]));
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
    assert_eq!(st.position(), "idle");
    assert!(st.ejected.is_empty());
}

#[test]
fn a_culprit_in_the_first_place_is_ejected_with_nothing_to_land() {
    let (c, mut st) = bisecting(2);
    st.advance(&c, built("c2", &[1]));
    st.advance(&c, failed(&["unit"]));
    let cmds = st.advance(&c, failed(&["unit"]));
    assert_eq!(
        cmds,
        vec![Command::Eject(eject(1, "broke unit in a batch of 2"))]
    );
    assert_eq!(st.ejected.get(&1), Some(&"h1".to_string()));
    assert_eq!(st.position(), "idle");
    assert_eq!(st.landed, 0);
}

#[test]
fn the_good_prefix_lands_before_the_culprit_is_ejected() {
    let (c, mut st) = bisecting(2);
    st.advance(&c, built("c2", &[1]));
    let cmds = st.advance(&c, green());
    assert_eq!(
        cmds,
        vec![Command::Land {
            base: "m0".into(),
            sha: "c2".into(),
            members: vec![member(1)],
        }]
    );
    assert_eq!(st.position(), "landing");
    assert!(st.ejected.is_empty());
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
    assert_eq!(st.landed, 1);
    assert_eq!(st.ejected.get(&2), Some(&"h2".to_string()));
}

#[test]
fn main_moving_after_the_prefix_was_pushed_ejects_nothing() {
    let (c, mut st) = bisecting(2);
    st.advance(&c, built("c2", &[1]));
    st.advance(&c, green());
    let cmds = st.advance(&c, Observation::MainMoved);
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "main moved".into()
        }]
    );
    assert!(st.ejected.is_empty());
    assert_eq!(st.landed, 0);
}

#[test]
fn a_held_prefix_is_not_landed() {
    let (c, mut st) = bisecting(2);
    st.advance(&c, built("c2", &[1]));
    st.hold_pr(1, "wait");
    let cmds = st.advance(&c, green());
    assert_eq!(cmds, vec![Command::Idle { why: "held".into() }]);
    assert_eq!(st.position(), "idle");
    assert_eq!(st.landed, 0);
    assert!(st.ejected.is_empty());
}

#[test]
fn a_project_hold_stops_the_prefix_too() {
    let (c, mut st) = bisecting(2);
    st.advance(&c, built("c2", &[1]));
    st.hold_project("freeze");
    let cmds = st.advance(&c, green());
    assert!(!cmds.iter().any(|c| matches!(c, Command::Land { .. })));
    assert_eq!(st.position(), "idle");
}

#[test]
fn an_observation_that_does_not_fit_the_probe_waits() {
    let (c, mut st) = bisecting(4);
    let before = st.clone();
    assert_eq!(st.advance(&c, green()), vec![Command::Wait]);
    assert_eq!(st.advance(&c, Observation::Landed), vec![Command::Wait]);
    assert_eq!(st.advance(&c, ready(&[1])), vec![Command::Wait]);
    assert_eq!(st, before);
}
