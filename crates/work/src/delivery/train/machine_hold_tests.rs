use super::machine::{Command, Observation, State};
use super::support::{built, cfg, eject, failed, green, lands, ready, tested};
use super::types::Flaky;

fn unit_flake() -> Flaky {
    Flaky {
        test: "tests::slow".into(),
        check: "unit".into(),
        os: None,
        evidence: vec!["https://x.test/1".into(), "https://x.test/2".into()],
    }
}

fn roundtrip(st: &State) {
    let text = serde_json::to_string(st).expect("serialize");
    let back: State = serde_json::from_str(&text).expect("parse");
    assert_eq!(&back, st);
}

#[test]
fn a_known_flake_is_sent_to_quarantine() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.advance(&c, failed(&["unit"]));
    st.advance(&c, green());
    let cmds = st.advance(
        &c,
        Observation::Diagnosed {
            flaky: vec![unit_flake()],
        },
    );
    assert_eq!(
        cmds,
        vec![Command::Quarantine {
            flaky: vec![unit_flake()]
        }]
    );
    assert_eq!(st.position(), "idle");
    assert_eq!(st.last.as_deref(), Some("flaky: tests::slow"));
    assert!(st.holds.project.is_none());
}

#[test]
fn an_unknown_flake_is_only_idle() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.advance(&c, failed(&["unit"]));
    st.advance(&c, green());
    let cmds = st.advance(&c, Observation::Diagnosed { flaky: vec![] });
    assert_eq!(
        cmds,
        vec![Command::Idle {
            why: "flake, test unknown".into()
        }]
    );
    assert_eq!(st.position(), "idle");
}

#[test]
fn three_flaky_cycles_in_a_row_hold_the_project() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.flakes_in_row = 2;
    st.advance(&c, failed(&["unit"]));
    st.advance(&c, green());
    assert_eq!(st.flakes_in_row, 3);
    st.advance(
        &c,
        Observation::Diagnosed {
            flaky: vec![unit_flake()],
        },
    );
    assert_eq!(
        st.holds.project.as_deref(),
        Some("flaky tests three cycles in a row")
    );
}

#[test]
fn nothing_lands_while_the_project_is_held() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.hold_project("freeze");
    assert_eq!(st.position(), "testing");
    let cmds = st.advance(&c, green());
    assert_eq!(cmds, vec![Command::Idle { why: "held".into() }]);
    assert_eq!(st.position(), "idle");
}

#[test]
fn nothing_lands_while_a_member_is_held() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.hold_pr(2, "wait");
    let cmds = st.advance(&c, green());
    assert!(!lands(&cmds));
    assert_eq!(st.position(), "idle");
}

#[test]
fn a_hold_on_another_pull_does_not_stop_the_landing() {
    let c = cfg(2, 4);
    let mut st = tested(&c, &[1, 2]);
    st.hold_pr(9, "wait");
    assert!(lands(&st.advance(&c, green())));
}

#[test]
fn an_observation_for_another_phase_waits_and_changes_nothing() {
    let c = cfg(2, 4);
    let idle = State::new(&c);
    let mut building = State::new(&c);
    building.advance(&c, ready(&[1, 2]));
    let testing = tested(&c, &[1, 2]);
    let mut diagnosing = tested(&c, &[1, 2]);
    diagnosing.advance(&c, failed(&["unit"]));
    diagnosing.advance(&c, green());
    let mut landing = tested(&c, &[1, 2]);
    landing.advance(&c, green());
    let wrong = [
        (idle.clone(), green()),
        (idle.clone(), Observation::Landed),
        (idle, Observation::MainMoved),
        (building.clone(), green()),
        (building, Observation::Landed),
        (testing.clone(), Observation::Landed),
        (testing.clone(), built("x", &[1])),
        (testing, Observation::Diagnosed { flaky: vec![] }),
        (diagnosing.clone(), green()),
        (diagnosing, Observation::MainMoved),
        (landing.clone(), green()),
        (landing, ready(&[1])),
    ];
    for (mut st, obs) in wrong {
        let before = st.clone();
        assert_eq!(st.advance(&c, obs), vec![Command::Wait]);
        assert_eq!(st, before);
    }
}

#[test]
fn no_command_can_revert_force_or_merge_again() {
    let kinds: Vec<&str> = [
        Command::Idle { why: String::new() },
        Command::Wait,
        Command::Build {
            n: 1,
            base: String::new(),
            members: vec![],
        },
        Command::Rerun {
            sha: String::new(),
            names: vec![],
        },
        Command::Diagnose {
            sha: String::new(),
            names: vec![],
        },
        Command::Land {
            base: String::new(),
            sha: String::new(),
            members: vec![],
        },
        Command::Eject(eject(1, "x")),
        Command::Quarantine { flaky: vec![] },
    ]
    .iter()
    .map(|command| match command {
        Command::Idle { .. } => "idle",
        Command::Wait => "wait",
        Command::Build { .. } => "build",
        Command::Rerun { .. } => "rerun",
        Command::Diagnose { .. } => "diagnose",
        Command::Land { .. } => "land",
        Command::Eject(_) => "eject",
        Command::Quarantine { .. } => "quarantine",
    })
    .collect();
    assert_eq!(kinds.len(), 8);
}

#[test]
fn the_state_round_trips_through_json_in_every_phase() {
    let c = cfg(3, 6);
    roundtrip(&State::new(&c));

    let mut building = State::new(&c);
    building.hold_pr(9, "wait");
    building.priority.insert(2);
    building.ejected.insert(8, "h8".into());
    building.advance(&c, ready(&[1, 2, 3]));
    assert_eq!(building.position(), "building");
    roundtrip(&building);

    let mut testing = tested(&c, &[1, 2, 3]);
    assert_eq!(testing.position(), "testing");
    roundtrip(&testing);

    testing.advance(&c, failed(&["unit"]));
    roundtrip(&testing);

    let mut bisecting = testing.clone();
    bisecting.advance(&c, failed(&["unit"]));
    assert_eq!(bisecting.position(), "bisecting");
    roundtrip(&bisecting);

    bisecting.advance(&c, built("cand2", &[1]));
    assert_eq!(bisecting.position(), "bisecting");
    roundtrip(&bisecting);

    let mut diagnosing = testing.clone();
    diagnosing.advance(&c, green());
    assert_eq!(diagnosing.position(), "diagnosing");
    roundtrip(&diagnosing);

    let mut landing = tested(&c, &[1, 2, 3]);
    landing.hold_project("freeze");
    landing.resume_project();
    landing.advance(&c, green());
    assert_eq!(landing.position(), "landing");
    roundtrip(&landing);
}
