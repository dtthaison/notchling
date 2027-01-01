use super::replay::{
    new_choice, old_choice, one_login, replay_all, Due, Plan, Refusal, Replayed, Worths, STEP,
};
use super::replay_tests::{plan, steps, HOUR, START};
use super::*;
use std::cell::RefCell;

fn code(at: f64, takes: f64, work: f64) -> Due {
    Due {
        at,
        role: "code".into(),
        needs: Vec::new(),
        special: false,
        urgent: false,
        maker: None,
        author: None,
        takes,
        work,
    }
}

fn old_run(plans: &[Plan], due: &[Due], hours: f64) -> Replayed {
    let span = (START, START + hours * HOUR);
    replay_all(plans, due, span, Worths::Shipped, &old_choice(steps))
}

fn new_run(plans: &[Plan], due: &[Due], hours: f64) -> Replayed {
    let learned = super::learn::learn(&super::learn::Rows::default(), START);
    let span = (START, START + hours * HOUR);
    let pick = new_choice(&learned, &[], None);
    replay_all(plans, due, span, Worths::Shipped, &pick)
}

#[test]
fn neither_choice_has_a_limit_of_parallel_jobs_of_its_own() {
    let plans: Vec<Plan> = (0..8)
        .map(|at| plan("claude", &format!("seat-{at}"), 600.0, 3.0))
        .collect();
    let due = vec![code(START, 2.0 * HOUR, 1.0); 8];
    for (name, run) in [
        ("old", old_run as fn(&[Plan], &[Due], f64) -> Replayed),
        ("new", new_run),
    ] {
        let told = run(&plans, &due, 4.0);
        assert_eq!((told.score.done, told.score.refused), (8, 0), "{name}");
        assert_eq!(told.score.side_by_side, 8, "{name}");
        assert!(told.waited.iter().all(|one| one.secs == 0.0), "{name}");
    }
}

#[test]
fn a_met_limit_closes_the_account_until_its_window_resets() {
    let only = plan("claude", "only", 60.0, 3.0);
    let job = code(START, STEP, 11.0);
    for (name, run) in [
        ("old", old_run as fn(&[Plan], &[Due], f64) -> Replayed),
        ("new", new_run),
    ] {
        let told = run(std::slice::from_ref(&only), std::slice::from_ref(&job), 4.9);
        assert_eq!(told.score.limits_met_by_jobs, 1, "{name}: {told:?}");
        assert_eq!(told.score.open, 1, "{name}");
    }
    let other = plan("claude", "other", 600.0, 3.0);
    let both = old_run(&[only, other], &[job], 4.9);
    assert_eq!((both.score.done, both.finished[0].seat), (1, 1));
}

#[test]
fn a_met_limit_of_the_week_lasts_as_long_as_the_week() {
    let mut only = plan("claude", "only", 60.0, 2.0);
    only.week_used = 50.0;
    only.session_work = 100.0;
    let seen = RefCell::new(Vec::new());
    let pick = |_: &Job, seats: &mut [Seat], now: f64| {
        seen.borrow_mut().push((now, seats[0].closed));
        match seats[0].closed {
            Some(_) => Err(Refusal::default()),
            None => Ok((0, 0)),
        }
    };
    let span = (START, START + 3.0 * DAY);
    let job = code(START, STEP, 20.0);
    let told = replay_all(&[only], &[job], span, Worths::Shipped, &pick);
    assert_eq!((told.score.done, told.score.limits_met_by_jobs), (1, 1));
    let until = Some(Closed::Until(Some(START + 2.0 * DAY)));
    let seen = seen.into_inner();
    let shut = seen.iter().filter(|(_, closed)| *closed == until);
    assert_eq!(shut.count(), seen.len() - 2);
}

#[test]
fn a_job_refused_after_it_ran_was_not_refused_before_it_started() {
    let only = plan("claude", "only", 60.0, 3.0);
    let told = old_run(&[only], &[code(START, STEP, 11.0)], 4.0);
    assert!(told.open[0].refused.is_some(), "it is refused now");
    assert_eq!(told.score.refused, 0);
    assert_eq!(told.waited[0].refused, None);
}

#[test]
fn a_job_asked_after_the_last_step_is_open() {
    let only = plan("claude", "only", 600.0, 3.0);
    let late = START + 2.0 * HOUR - 60.0;
    let due = [code(START, STEP, 1.0), code(late, STEP, 1.0)];
    let told = old_run(&[only], &due, 2.0);
    assert_eq!((told.score.done, told.score.open), (1, 1));
    assert_eq!(told.score.refused, 0);
    let open = &told.open[0];
    assert_eq!((open.due, open.age, open.runs), (1, 60.0, false));
    assert_eq!(told.waited.len(), due.len());
}

#[test]
fn a_tool_that_takes_no_account_offers_the_login_in_use_while_it_has_room() {
    let roles = |seats: &[Seat]| -> Vec<bool> {
        let offers = |seat: &Seat| seat.offers.iter().any(|offer| !offer.roles.is_empty());
        seats.iter().map(offers).collect()
    };
    let week = |used: f64, days: f64| {
        Some(Window {
            used,
            resets_at: Some(START + days * DAY),
            worth: None,
        })
    };
    let seat = |tool: &str, id: &str, used: f64, days: f64| Seat {
        week: week(used, days),
        ..plan(tool, id, 600.0, days).seat
    };
    let all = |used: f64| {
        vec![
            seat("codex", "soonest", 10.0, 1.0),
            seat("codex", "in use", used, 5.0),
            seat("codex", "last", 10.0, 6.0),
            seat("claude", "a", 10.0, 2.0),
            seat("claude", "b", 10.0, 3.0),
        ]
    };
    let in_use = |seat: &Seat| seat.id == "in use";
    let mut seats = all(60.0);
    one_login(&mut seats, &in_use, START);
    assert_eq!(roles(&seats), [false, true, false, true, true]);
    let mut seats = all(90.0);
    one_login(&mut seats, &in_use, START);
    assert_eq!(roles(&seats), [true, false, false, true, true]);
    let mut seats = all(90.0);
    for seat in &mut seats[..3] {
        seat.closed = Some(Closed::Until(Some(START + HOUR)));
    }
    one_login(&mut seats, &in_use, START);
    assert_eq!(roles(&seats), [false, true, false, true, true]);
}

#[test]
fn an_asker_keeps_the_first_time_when_a_later_refusal_names_none() {
    let seen = RefCell::new(Vec::new());
    let pick = |job: &Job, _: &mut [Seat], _: f64| {
        seen.borrow_mut().push(job.waiting_since);
        let first = seen.borrow().len() == 1;
        Err(Refusal {
            again: Again {
                waiting_since: first.then_some(START),
                ..Again::default()
            },
            ..Refusal::default()
        })
    };
    let only = plan("claude", "only", 60.0, 3.0);
    let span = (START, START + 2.5 * STEP);
    let job = code(START, STEP, 1.0);
    replay_all(&[only], &[job], span, Worths::Shipped, &pick);
    let told = Some(START);
    assert_eq!(seen.into_inner(), [None, told, told]);
}
