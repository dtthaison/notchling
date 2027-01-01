use super::*;

const NOW: f64 = 1_798_700_000.0;
const HOUR: f64 = 3_600.0;

fn window(used: f64, resets_in: f64) -> Option<Window> {
    Some(Window {
        used,
        resets_at: Some(NOW + resets_in),
        worth: None,
    })
}

fn seat(id: &str, maker: &str, session: f64, week: f64) -> Seat {
    Seat {
        id: id.into(),
        tool: maker.into(),
        offers: vec![Offer {
            model: format!("{maker}-1"),
            maker: maker.into(),
            roles: vec!["code".into(), "review".into()],
            ..Offer::default()
        }],
        session: window(session, 2.0 * HOUR),
        week: window(week, 3.0 * DAY),
        ..Seat::default()
    }
}

fn review(maker: &str, model: Option<&str>) -> Job {
    Job {
        role: "review".into(),
        special: true,
        written_by: vec![Writer {
            maker: maker.into(),
            model: model.map(str::to_string),
        }],
        ..Job::default()
    }
}

fn code() -> Job {
    Job {
        role: "code".into(),
        ..Job::default()
    }
}

fn urgent(job: &Job) -> Job {
    Job {
        urgent: true,
        ..job.clone()
    }
}

fn run(job: &Job, seats: &[Seat]) -> Choice {
    choose(job, seats, Host::default(), NOW)
}

fn taken<'a>(job: &Job, seats: &'a [Seat]) -> Option<(&'a str, Why)> {
    match run(job, seats).decision {
        Decision::Take { seat, why, .. } => Some((seats[seat].id.as_str(), why)),
        _ => None,
    }
}

fn again(job: &Job, seats: &[Seat]) -> Again {
    ask_again(job, seats, Host::default(), NOW, &run(job, seats))
}

#[test]
fn a_review_goes_to_the_tool_that_wrote_the_code_when_no_other_has_room_soon() {
    let own = Some(("own", Why::NoOtherMaker));
    let writer = seat("own", "red", 0.0, 10.0);
    let job = review("red", None);
    for (name, other) in [
        (
            "its week is full for days",
            seat("other", "blue", 0.0, 90.0),
        ),
        ("it is off", {
            let mut off = seat("other", "blue", 0.0, 0.0);
            off.closed = Some(Closed::Off);
            off
        }),
        ("its limit ends nobody knows when", {
            let mut held = seat("other", "blue", 0.0, 0.0);
            held.closed = Some(Closed::Until(None));
            held
        }),
    ] {
        assert_eq!(taken(&job, &[other, writer.clone()]), own, "{name}");
    }
    assert_eq!(taken(&job, &[writer]), own, "there is no other");
}

#[test]
fn a_review_waits_for_another_maker_that_has_room_soon_but_only_once() {
    let seats = [
        seat("other", "blue", 84.0, 10.0),
        seat("own", "red", 0.0, 10.0),
    ];
    let job = review("red", None);
    let soon = NOW + 2.0 * HOUR;
    assert_eq!(
        run(&job, &seats).decision,
        Decision::Wait(Wait::Reset(soon))
    );
    assert_eq!(run(&job, &seats).looked[1].seen, Seen::MayHaveWrittenIt);
    let told = again(&job, &seats);
    assert_eq!((told.at, told.urgent_from), (Some(soon), Some(soon)));
    let own = Some(("own", Why::NoOtherMaker));
    assert_eq!(taken(&urgent(&job), &seats), own);
    let free = [seat("other", "blue", 10.0, 60.0), seats[1].clone()];
    for job in [job.clone(), urgent(&job)] {
        assert_eq!(taken(&job, &free).map(|taken| taken.0), Some("other"));
    }
}

#[test]
fn a_review_waits_for_a_running_job_of_another_maker_at_most_five_hours() {
    let mut other = seat("other", "blue", 0.0, 10.0);
    (other.most, other.running) = (Some(1), 1);
    let job = review("red", None);
    for (session, hours) in [(window(0.0, 2.0 * HOUR), 2.0), (None, 5.0)] {
        other.session = session;
        let seats = [other.clone(), seat("own", "red", 0.0, 10.0)];
        assert_eq!(run(&job, &seats).decision, Decision::Wait(Wait::JobEnds));
        let told = again(&job, &seats);
        let last = NOW + hours * HOUR;
        assert_eq!((told.at, told.urgent_from), (None, Some(last)));
    }
}

#[test]
fn an_account_of_the_writer_without_room_stays_closed() {
    let full = seat("other", "blue", 0.0, 90.0);
    let job = urgent(&review("red", None));
    let closed = |closed: Closed| {
        let mut one = seat("own", "red", 0.0, 10.0);
        one.closed = Some(closed);
        one
    };
    let at = NOW + HOUR;
    let days = Some(NOW + 3.0 * DAY);
    for (own, seen) in [
        (closed(Closed::Off), Seen::Off),
        (closed(Closed::SignedOut), Seen::SignedOut),
        (closed(Closed::Until(Some(at))), Seen::LimitHit(Some(at))),
        (seat("own", "red", 0.0, 90.0), Seen::Full(days)),
    ] {
        let seats = [full.clone(), own];
        assert_eq!(taken(&job, &seats), None);
        assert_eq!(run(&job, &seats).looked[1].seen, seen);
        assert_eq!(again(&job, &seats).urgent_from, None);
    }
    let short = seat("own", "red", 84.0, 10.0);
    let seats = [full.clone(), short];
    let choice = run(&review("red", None), &seats);
    let first = Wait::Reset(NOW + 2.0 * HOUR);
    assert_eq!(choice.decision, Decision::Wait(first));
    let wrote = [full, seat("own", "red", 0.0, 10.0)];
    let named = urgent(&review("red", Some("red-1")));
    assert_eq!(taken(&named, &wrote), None, "the model that wrote it");
}

#[test]
fn a_job_waits_for_kept_room_no_longer_than_the_next_session_reset() {
    let mut kept = seat("kept", "red", 10.0, 60.0);
    kept.needed = Kept::Share(30.0);
    let days = Wait::Reset(NOW + 3.0 * DAY);
    let job = code();
    for (session, last) in [
        (window(10.0, 2.0 * HOUR), NOW + 2.0 * HOUR),
        (window(10.0, 9.0 * HOUR), NOW + 5.0 * HOUR),
        (None, NOW + 5.0 * HOUR),
    ] {
        kept.session = session;
        let seats = [kept.clone()];
        assert_eq!(run(&job, &seats).decision, Decision::Wait(days));
        let told = again(&job, &seats);
        assert_eq!((told.at, told.urgent_from), (Some(last), Some(last)));
        let borrowed = taken(&urgent(&job), &seats).map(|taken| taken.1);
        assert!(matches!(borrowed, Some(Why::Borrowed(_))), "{borrowed:?}");
    }
    let full = [seat("full", "red", 0.0, 90.0)];
    let told = again(&job, &full);
    assert_eq!(told.at, Some(NOW + 3.0 * DAY), "no account has real room");
    assert_eq!(told.urgent_from, None);
}
