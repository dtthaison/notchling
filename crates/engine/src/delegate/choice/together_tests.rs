use super::replay::{Due, Plan, Replayed, Worths};
use super::replay_tests::{plan, replays, HOUR, START};

const TOGETHER: usize = 8;
const SESSION_WORK: f64 = 72.0;
const WORK: f64 = 10.0;

fn together() -> Vec<Due> {
    let one = Due {
        at: START,
        role: "code".into(),
        needs: Vec::new(),
        special: false,
        urgent: false,
        maker: None,
        author: None,
        takes: HOUR,
        work: WORK,
    };
    vec![one; TOGETHER]
}

fn plans(count: usize) -> Vec<Plan> {
    (0..count)
        .map(|at| Plan {
            session_work: SESSION_WORK,
            ..plan("claude", &format!("seat-{at}"), 600.0, 1.5 + at as f64)
        })
        .collect()
}

fn on_each(replayed: &Replayed, seats: usize) -> Vec<usize> {
    let mut on = vec![0; seats];
    for one in &replayed.finished {
        on[one.seat] += 1;
    }
    on
}

#[test]
fn eight_jobs_asked_at_once_never_take_the_same_room() {
    let (_, new) = replays(&plans(2), &together(), 0.2, Worths::Exact);
    let shown = format!("{new:?}");
    assert_eq!((new.score.done, new.score.refused), (8, 0), "{shown}");
    assert_eq!(new.score.limits_met, 0, "{shown}");
    assert_eq!(new.score.side_by_side, 8, "{shown}");
    assert_eq!(on_each(&new, 2), [6, 2], "{shown}");
}

#[test]
fn of_eight_jobs_asked_at_once_those_without_room_are_refused() {
    let (_, new) = replays(&plans(1), &together(), 0.2, Worths::Exact);
    let shown = format!("{new:?}");
    assert_eq!((new.score.done, new.score.refused), (6, 2), "{shown}");
    assert_eq!(new.score.side_by_side, 6, "{shown}");
    assert_eq!(new.score.limits_met, 0, "{shown}");
}
