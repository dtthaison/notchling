use super::checks::{CheckRun, CheckState};
use super::landed::{Ground, Look, Outcome, QUIET};

const LANDED: u64 = 1_796_472_000;

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|name| name.to_string()).collect()
}

fn look(rows: &[(&str, CheckState)]) -> Look {
    Look {
        runs: rows
            .iter()
            .map(|(name, state)| CheckRun {
                name: name.to_string(),
                state: *state,
                attempt: 1,
            })
            .collect(),
        again: rows.iter().map(|(name, _)| name.to_string()).collect(),
        ..Look::default()
    }
}

#[test]
fn each_name_goes_to_one_list() {
    let seen = look(&[
        ("a", CheckState::Success),
        ("b", CheckState::Failure),
        ("c", CheckState::Cancelled),
        ("d", CheckState::Queued),
        ("e", CheckState::Running),
        ("other", CheckState::Failure),
    ]);
    assert_eq!(
        seen.of(&names(&["a", "b", "c", "d", "e", "f"])),
        Outcome {
            passed: names(&["a"]),
            failed: names(&["b"]),
            cancelled: names(&["c"]),
            moving: names(&["d", "e"]),
            absent: names(&["f"]),
        }
    );
}

#[test]
fn a_commit_is_settled_once_none_of_the_checks_moves() {
    let seen = look(&[("a", CheckState::Success), ("b", CheckState::Running)]);
    assert_eq!(seen.settled(&names(&["a", "b"]), LANDED, LANDED + 5), None);
    let done = seen.settled(&names(&["a"]), LANDED, LANDED + 5);
    assert_eq!(done.map(|found| found.passed), Some(names(&["a"])));
}

#[test]
fn a_check_that_has_not_shown_up_yet_is_waited_for() {
    let wanted = names(&["a", "late"]);
    let mut seen = look(&[("a", CheckState::Success)]);
    assert_eq!(seen.settled(&wanted, LANDED, LANDED + QUIET - 1), None);
    assert!(seen.settled(&wanted, LANDED, LANDED + QUIET).is_some());

    seen.last_done = LANDED + 3_000;
    assert_eq!(
        seen.settled(&wanted, LANDED, LANDED + 3_000 + QUIET - 1),
        None,
        "a job that waits for others shows up only after they end"
    );
    let found = seen.settled(&wanted, LANDED, LANDED + 3_000 + QUIET);
    assert_eq!(found.map(|found| found.absent), Some(names(&["late"])));

    seen.busy = true;
    assert_eq!(seen.settled(&wanted, LANDED, LANDED + 90_000), None);
}

#[test]
fn a_status_from_before_the_landing_says_nothing_until_it_stays_quiet() {
    let wanted = names(&["ci/external"]);
    let mut seen = look(&[("ci/external", CheckState::Success)]);
    seen.again.clear();
    seen.posted.insert("ci/external".into(), LANDED - 60);
    assert_eq!(seen.settled(&wanted, LANDED, LANDED + 5), None);
    assert!(seen.settled(&wanted, LANDED, LANDED + QUIET).is_some());
    assert!(
        seen.settled(&wanted, 0, LANDED + 5).is_some(),
        "asked about a commit that landed long ago"
    );

    seen.posted.insert("ci/external".into(), LANDED + 30);
    assert!(seen.settled(&wanted, LANDED, LANDED + 60).is_some());
}

#[test]
fn what_gave_no_result_under_the_landing_is_unsure() {
    let base = Outcome {
        passed: names(&["a"]),
        failed: names(&["b"]),
        cancelled: names(&["c"]),
        moving: names(&["d"]),
        absent: names(&["e"]),
    };
    assert_eq!(
        Ground::new(7, base),
        Ground {
            mark: 7,
            failed: names(&["b"]),
            unsure: names(&["c", "d", "e"]),
        }
    );
}
