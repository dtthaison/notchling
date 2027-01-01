use super::*;

const NOW: f64 = 1_798_700_000.0;
const HOUR: f64 = 3_600.0;

fn week(used: f64) -> Option<Window> {
    Some(Window {
        used,
        resets_at: Some(NOW + 3.0 * DAY),
        worth: None,
    })
}

fn seat(id: &str, maker: &str, used: f64) -> Seat {
    Seat {
        id: id.into(),
        tool: maker.into(),
        offers: vec![Offer {
            model: format!("{maker}-1"),
            maker: maker.into(),
            roles: vec!["code".into(), "review".into()],
            ..Offer::default()
        }],
        week: week(used),
        ..Seat::default()
    }
}

fn busy_and_own() -> [Seat; 2] {
    let mut other = seat("other", "blue", 72.0);
    other.running = 1;
    [other, seat("own", "red", 10.0)]
}

fn review(waiting_since: Option<f64>) -> Job {
    Job {
        role: "review".into(),
        special: true,
        waiting_since,
        written_by: vec![Writer {
            maker: "red".into(),
            model: None,
        }],
        ..Job::default()
    }
}

fn run(job: &Job, seats: &[Seat], now: f64) -> Choice {
    choose(job, seats, Host::default(), now)
}

fn again(job: &Job, seats: &[Seat], now: f64) -> Again {
    ask_again(job, seats, Host::default(), now, &run(job, seats, now))
}

fn taken<'a>(job: &Job, seats: &'a [Seat], now: f64) -> Option<(&'a str, Why)> {
    match run(job, seats, now).decision {
        Decision::Take { seat, why, .. } => Some((seats[seat].id.as_str(), why)),
        _ => None,
    }
}

#[test]
fn the_urgent_time_stays_when_every_ask_passes_the_first_time_back() {
    let seats = busy_and_own();
    let mut since = None;
    for hour in 0..5 {
        let now = NOW + f64::from(hour) * HOUR;
        let job = review(since);
        let choice = run(&job, &seats, now);
        assert_eq!(choice.looked[0].seen, Seen::Busy, "hour {hour}");
        assert_eq!(choice.decision, Decision::Wait(Wait::JobEnds));
        let told = again(&job, &seats, now);
        assert_eq!(told.urgent_from, Some(NOW + MOST_WAIT), "hour {hour}");
        assert_eq!(told.waiting_since, Some(NOW), "hour {hour}");
        since = told.waiting_since;
    }
    let own = Some(("own", Why::NoOtherMaker));
    assert_eq!(taken(&review(since), &seats, NOW + MOST_WAIT - 1.0), None);
    assert_eq!(taken(&review(since), &seats, NOW + MOST_WAIT), own);
}

#[test]
fn kept_room_is_taken_five_hours_after_the_first_ask_without_urgent() {
    let mut kept = seat("kept", "red", 60.0);
    kept.needed = Kept::Share(30.0);
    let seats = [kept];
    let code = |since: Option<f64>| Job {
        role: "code".into(),
        waiting_since: since,
        ..Job::default()
    };
    let first = again(&code(None), &seats, NOW);
    assert_eq!(first.waiting_since, Some(NOW));
    let job = code(first.waiting_since);
    let late = NOW + MOST_WAIT - HOUR;
    let told = again(&job, &seats, late);
    let last = Some(NOW + MOST_WAIT);
    assert_eq!((told.at, told.urgent_from), (last, last));
    let borrowed = taken(&job, &seats, NOW + MOST_WAIT).map(|taken| taken.1);
    assert!(matches!(borrowed, Some(Why::Borrowed(_))), "{borrowed:?}");
}

#[test]
fn a_session_reset_is_a_time_to_ask_again_not_the_urgent_one() {
    let mut kept = seat("kept", "red", 60.0);
    kept.needed = Kept::Share(30.0);
    kept.session = Some(Window {
        used: 10.0,
        resets_at: Some(NOW + 2.0 * HOUR),
        worth: None,
    });
    let job = Job {
        role: "code".into(),
        ..Job::default()
    };
    let told = again(&job, &[kept], NOW);
    assert_eq!(told.at, Some(NOW + 2.0 * HOUR));
    assert_eq!(told.urgent_from, Some(NOW + MOST_WAIT));
}

#[test]
fn the_first_time_is_named_also_when_only_a_reset_helps() {
    let full = [seat("full", "blue", 90.0)];
    let job = Job {
        role: "code".into(),
        ..Job::default()
    };
    let told = again(&job, &full, NOW + 0.75);
    assert_eq!(told.urgent_from, None);
    assert_eq!(told.waiting_since, Some(NOW), "whole seconds, to copy");
    let old = Job {
        waiting_since: Some(NOW - 9.0 * HOUR),
        ..job.clone()
    };
    let told = again(&old, &full, NOW);
    assert_eq!(told.waiting_since, old.waiting_since, "still the first one");
    let urgent = Job {
        urgent: true,
        ..job.clone()
    };
    assert_eq!(again(&urgent, &full, NOW).waiting_since, None);
    let free = [seat("free", "blue", 10.0)];
    assert_eq!(again(&job, &free, NOW).waiting_since, None, "it starts");
}

#[test]
fn a_time_that_has_not_come_yet_counts_from_now() {
    let seats = busy_and_own();
    let job = review(Some(NOW + 9.0 * DAY));
    let told = again(&job, &seats, NOW);
    assert_eq!(told.waiting_since, Some(NOW));
    assert_eq!(told.urgent_from, Some(NOW + MOST_WAIT));
}
