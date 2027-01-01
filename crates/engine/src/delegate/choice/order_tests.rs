use super::*;

const NOW: f64 = 1_798_700_000.0;
const HOUR: f64 = 3_600.0;

fn window(used: f64, resets_in: f64, worth: f64) -> Option<Window> {
    Some(Window {
        used,
        resets_at: Some(NOW + resets_in),
        worth: Some(worth),
    })
}

fn cost(work: f64) -> Cost {
    Cost {
        work: Some(work),
        session: 10.0,
        week: 2.0,
    }
}

fn usual(model: &str, work: f64) -> Usual {
    Usual {
        model: model.into(),
        middle: cost(work),
        mark: cost(work * 1.5),
        ends_well: 1.0,
    }
}

fn offer(model: &str, maker: &str, roles: &[&str]) -> Offer {
    Offer {
        model: model.into(),
        effort: "high".into(),
        maker: maker.into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        ..Offer::default()
    }
}

fn seat(id: &str, maker: &str, week_used: f64, week_in: f64) -> Seat {
    Seat {
        id: id.into(),
        tool: maker.into(),
        abilities: vec!["write".into()],
        offers: vec![offer(&format!("{maker}-1"), maker, &["code", "review"])],
        session: window(0.0, 4.0 * HOUR, 0.5),
        week: window(week_used, week_in, 4.0),
        ..Seat::default()
    }
}

fn daily(usual: f64, busy: f64) -> Kept {
    Kept::Daily {
        usual: Amount::work(usual, 0.0),
        busy: Amount::work(busy, 0.0),
    }
}

fn code() -> Job {
    Job {
        role: "code".into(),
        needs: vec!["write".into()],
        usual: ["red", "blue", "green"]
            .iter()
            .map(|maker| usual(&format!("{maker}-1"), 4.0))
            .collect(),
        ..Job::default()
    }
}

fn review(of: &str, model: Option<&str>) -> Job {
    Job {
        role: "review".into(),
        needs: Vec::new(),
        special: true,
        written_by: vec![Writer {
            maker: of.into(),
            model: model.map(str::to_string),
        }],
        ..code()
    }
}

fn run(job: &Job, seats: &[Seat]) -> Choice {
    choose(job, seats, Host::default(), NOW)
}

fn taken<'a>(choice: &Choice, seats: &'a [Seat]) -> Option<(&'a str, &'a str, Why)> {
    match choice.decision {
        Decision::Take { seat, offer, why } => Some((
            seats[seat].id.as_str(),
            seats[seat].offers[offer].model.as_str(),
            why,
        )),
        _ => None,
    }
}

fn who<'a>(job: &Job, seats: &'a [Seat]) -> Option<&'a str> {
    taken(&run(job, seats), seats).map(|(id, _, _)| id)
}

fn seen(choice: &Choice, seat: usize) -> Seen {
    choice.looked.iter().find(|l| l.seat == seat).unwrap().seen
}

#[test]
fn work_goes_to_the_spare_room_that_is_lost_first() {
    let seats = [
        seat("late", "red", 5.0, 6.0 * DAY),
        seat("soon", "blue", 60.0, 1.0 * DAY),
        seat("later", "green", 0.0, 3.0 * DAY),
    ];
    let choice = run(&code(), &seats);
    assert_eq!(
        taken(&choice, &seats),
        Some(("soon", "blue-1", Why::ResetsFirst(NOW + DAY)))
    );
    assert_eq!(seen(&choice, 0), Seen::Fits);
}

#[test]
fn a_small_plan_is_kept_for_the_reviews_only_it_can_do() {
    let mut small = seat("small", "blue", 10.0, 5.0 * DAY);
    small.week = window(10.0, 5.0 * DAY, 1.0);
    small.needed = daily(16.0, 24.0);
    let mut big = seat("big", "red", 10.0, 6.0 * DAY);
    big.week = window(10.0, 6.0 * DAY, 10.0);
    big.needed = daily(16.0, 24.0);
    let seats = [small, big];
    let choice = run(&code(), &seats);
    assert_eq!(taken(&choice, &seats).map(|t| t.0), Some("big"));
    assert_eq!(
        seen(&choice, 0),
        Seen::KeptBack {
            needed: 88.0,
            chat: 0.0,
            until: Some(NOW + 5.0 * DAY)
        }
    );
    assert_eq!(who(&review("red", Some("red-1")), &seats), Some("small"));
}

#[test]
fn what_a_small_plan_kept_is_used_in_its_last_day() {
    let mut small = seat("small", "blue", 40.0, 0.25 * DAY);
    small.week = window(40.0, 0.25 * DAY, 1.0);
    small.needed = daily(16.0, 24.0);
    let seats = [small, seat("big", "red", 10.0, 6.0 * DAY)];
    assert_eq!(who(&code(), &seats), Some("small"));
}

#[test]
fn a_review_goes_to_another_maker_first_even_when_its_week_resets_later() {
    let mut same = seat("same", "red", 10.0, DAY);
    same.offers = vec![
        offer("red-1", "red", &["code", "review"]),
        offer("red-2", "red", &["review"]),
    ];
    let mut job = review("red", Some("red-1"));
    job.usual.push(usual("red-2", 4.0));
    let mut seats = vec![same, seat("other", "blue", 10.0, 6.0 * DAY)];
    let choice = run(&job, &seats);
    assert_eq!(
        taken(&choice, &seats),
        Some(("other", "blue-1", Why::OtherMaker))
    );
    assert_eq!(seen(&choice, 0), Seen::WroteIt);
    seats[1].closed = Some(Closed::Off);
    assert_eq!(
        taken(&run(&job, &seats), &seats).map(|t| (t.0, t.1)),
        Some(("same", "red-2"))
    );
}

#[test]
fn the_model_that_wrote_the_code_never_reviews_it_even_when_only_it_is_left() {
    let mut full = seat("full", "blue", 90.0, 2.0 * DAY);
    full.needed = daily(1.0, 1.0);
    let seats = [seat("writer", "red", 0.0, DAY), full];
    for urgent in [false, true] {
        let mut job = review("red", Some("red-1"));
        job.urgent = urgent;
        let choice = run(&job, &seats);
        assert_eq!(
            choice.decision,
            Decision::Wait(Wait::Reset(NOW + 2.0 * DAY))
        );
        assert_eq!(seen(&choice, 0), Seen::WroteIt);
        assert_eq!(seen(&choice, 1), Seen::Full(Some(NOW + 2.0 * DAY)));
    }
    let unnamed = run(&review("red", None), &seats);
    let none = Seen::Taken(Why::NoOtherMaker);
    assert_eq!(seen(&unnamed, 0), none, "only its tool is known");
}

#[test]
fn an_image_goes_only_to_a_seat_that_makes_images() {
    let mut painter = seat("painter", "blue", 50.0, 6.0 * DAY);
    painter.abilities.push("image".into());
    painter.offers[0].roles.push("image".into());
    painter.needed = Kept::Share(50.0);
    let mut writer = seat("writer", "red", 0.0, DAY);
    writer.offers[0].roles.push("image".into());
    let seats = [writer, painter];
    let job = Job {
        role: "image".into(),
        needs: vec!["image".into()],
        special: true,
        ..code()
    };
    let choice = run(&job, &seats);
    assert_eq!(taken(&choice, &seats).map(|t| t.0), Some("painter"));
    assert_eq!(seen(&choice, 0), Seen::CannotDo);
}

#[test]
fn the_main_account_comes_last_because_of_the_chat_it_still_has_to_carry() {
    let mut main = seat("main", "red", 60.0, 2.0 * DAY);
    main.main = true;
    main.chat = daily(80.0, 80.0);
    let mut seats = [main, seat("second", "red", 30.0, 5.0 * DAY)];
    let choice = run(&code(), &seats);
    assert_eq!(taken(&choice, &seats).map(|t| t.0), Some("second"));
    assert_eq!(
        seen(&choice, 0),
        Seen::KeptBack {
            needed: 0.0,
            chat: 40.0,
            until: Some(NOW + 2.0 * DAY)
        }
    );
    seats[0].chat = daily(4.0, 4.0);
    assert_eq!(who(&code(), &seats), Some("main"));
}

#[test]
fn a_job_that_can_wait_waits_for_the_next_reset_and_says_when() {
    let mut kept = seat("kept", "blue", 80.0, 2.0 * DAY);
    kept.needed = daily(40.0, 40.0);
    let mut short = seat("short", "red", 10.0, 4.0 * DAY);
    short.session = window(84.0, 2.0 * HOUR, 0.2);
    let seats = [kept, short];
    let choice = run(&code(), &seats);
    assert_eq!(
        choice.decision,
        Decision::Wait(Wait::Reset(NOW + 2.0 * HOUR))
    );
    assert_eq!(seen(&choice, 1), Seen::SessionShort(Some(NOW + 2.0 * HOUR)));
}

#[test]
fn an_urgent_job_takes_from_the_seat_where_the_least_is_taken_away() {
    let mut much = seat("much", "blue", 65.0, DAY);
    much.needed = daily(80.0, 80.0);
    let mut little = seat("little", "green", 65.0, 5.0 * DAY);
    little.needed = daily(15.0, 15.0);
    let mut chat = seat("chat", "red", 65.0, 5.0 * DAY);
    chat.chat = Kept::Share(18.6);
    let seats = [much, little, chat];
    let mut job = code();
    assert!(matches!(run(&job, &seats).decision, Decision::Wait(_)));
    job.urgent = true;
    let choice = run(&job, &seats);
    let (id, _, why) = taken(&choice, &seats).unwrap();
    assert_eq!(id, "little");
    assert_eq!(
        why,
        Why::Borrowed(Borrowed {
            needed: 0.25,
            chat: 0.0
        })
    );
}

#[test]
fn a_new_user_without_data_is_measured_in_percent() {
    let plain = |used: f64, resets_in: f64| {
        Some(Window {
            used,
            resets_at: Some(NOW + resets_in),
            worth: None,
        })
    };
    let bare = |id: &str, maker: &str, used: f64| Seat {
        session: plain(0.0, HOUR),
        week: plain(used, 3.0 * DAY),
        ..seat(id, maker, 0.0, DAY)
    };
    let mut main = bare("main", "red", 50.0);
    main.chat = Kept::Share(30.0);
    let mut only_reviewer = bare("reviewer", "blue", 50.0);
    only_reviewer.needed = Kept::Share(30.0);
    let mut job = code();
    for usual in &mut job.usual {
        usual.middle.work = None;
        usual.mark.work = None;
    }
    let mut seats = [main, only_reviewer];
    assert!(who(&job, &seats).is_some());
    for seat in &mut seats {
        seat.week = plain(54.0, 3.0 * DAY);
    }
    let choice = run(&job, &seats);
    assert!(matches!(choice.decision, Decision::Wait(_)), "{choice:?}");
    job.special = true;
    assert!(who(&job, &seats).is_some());
}

#[test]
fn two_jobs_started_together_see_each_other() {
    let mut seats = [
        seat("first", "red", 60.0, DAY),
        seat("second", "blue", 10.0, 3.0 * DAY),
    ];
    seats[0].session = window(68.0, 4.0 * HOUR, 1.0);
    let mut job = code();
    job.usual[0] = usual("red-1", 3.0);
    let one = run(&job, &seats);
    assert_eq!(taken(&one, &seats).map(|t| t.0), Some("first"));
    seats[0].take(&job.usual[0]);
    let two = run(&job, &seats);
    assert_eq!(taken(&two, &seats).map(|t| t.0), Some("second"));
    assert_eq!(seen(&two, 0), Seen::Busy);
}

#[test]
fn a_session_that_resets_within_twenty_minutes_counts_as_fresh() {
    let mut one = seat("one", "red", 10.0, DAY);
    one.session = window(84.0, 19.0 * 60.0, 0.1);
    assert_eq!(who(&code(), &[one.clone()]), Some("one"));
    one.session = window(84.0, 21.0 * 60.0, 0.1);
    assert_eq!(who(&code(), &[one.clone()]), None);
    one.session = window(100.0, 19.0 * 60.0, 0.1);
    assert_eq!(who(&code(), &[one]), None);
}

#[test]
fn equal_resets_go_to_the_lower_price_per_finished_job_then_to_the_least_used() {
    let mut seats = [
        seat("dear", "red", 10.0, DAY),
        seat("cheap", "blue", 40.0, DAY + 0.5 * HOUR),
    ];
    let mut job = code();
    job.usual[0].ends_well = 0.5;
    let choice = run(&job, &seats);
    assert_eq!(
        taken(&choice, &seats),
        Some(("cheap", "blue-1", Why::Cheaper))
    );
    job.usual[0].ends_well = 1.0;
    let choice = run(&job, &seats);
    assert_eq!(
        taken(&choice, &seats),
        Some(("dear", "red-1", Why::LeastUsed))
    );
    seats[1].week = window(40.0, DAY - 1.5 * HOUR, 4.0);
    assert_eq!(who(&job, &seats), Some("cheap"));
}

#[test]
fn the_guards_stay() {
    let full = seat("full", "red", 85.0, DAY);
    assert_eq!(seen(&run(&code(), &[full]), 0), Seen::Full(Some(NOW + DAY)));
    let mut busy = seat("busy", "red", 70.0, DAY);
    assert_eq!(who(&code(), &[busy.clone()]), Some("busy"));
    busy.running = 1;
    assert_eq!(seen(&run(&code(), &[busy]), 0), Seen::Busy);
    let mut crowded = seat("crowded", "red", 5.0, DAY);
    crowded.most = Some(2);
    crowded.running = 2;
    assert_eq!(seen(&run(&code(), &[crowded]), 0), Seen::Crowded);
    let host = Host {
        running: 5,
        most: 5,
    };
    let choice = choose(&code(), &[seat("free", "red", 5.0, DAY)], host, NOW);
    assert_eq!(choice.decision, Decision::Wait(Wait::Host));
}

#[test]
fn a_seat_that_is_off_signed_out_or_at_its_limit_is_never_taken() {
    for (closed, expected) in [
        (Closed::Off, Seen::Off),
        (Closed::SignedOut, Seen::SignedOut),
        (
            Closed::Until(Some(NOW + HOUR)),
            Seen::LimitHit(Some(NOW + HOUR)),
        ),
    ] {
        let mut one = seat("one", "red", 0.0, DAY);
        one.closed = Some(closed);
        let mut job = code();
        job.urgent = true;
        let choice = run(&job, &[one]);
        assert!(!matches!(choice.decision, Decision::Take { .. }));
        assert_eq!(seen(&choice, 0), expected);
    }
}

#[test]
fn a_seat_with_unknown_use_comes_last_and_never_for_a_bot() {
    let mut unknown = seat("unknown", "red", 0.0, DAY);
    unknown.session = None;
    unknown.week = None;
    let seats = [unknown.clone(), seat("known", "blue", 50.0, 6.0 * DAY)];
    assert_eq!(who(&code(), &seats), Some("known"));
    let alone = [unknown];
    assert_eq!(who(&code(), &alone), Some("unknown"));
    let mut bot = code();
    bot.known_only = true;
    assert_eq!(seen(&run(&bot, &alone), 0), Seen::NotKnown);
}

#[test]
fn a_job_no_reset_can_make_room_for_is_not_waited_for() {
    let mut tiny = seat("tiny", "red", 0.0, DAY);
    tiny.session = window(0.0, HOUR, 0.01);
    let choice = run(&code(), &[tiny]);
    assert_eq!(seen(&choice, 0), Seen::TooBig);
    assert_eq!(choice.decision, Decision::Nobody);
    assert_eq!(run(&code(), &[]).decision, Decision::Nobody);
}

#[test]
fn a_reading_from_before_its_reset_counts_as_unused() {
    let mut one = seat("one", "red", 100.0, -HOUR);
    one.session = window(100.0, -HOUR, 0.5);
    assert_eq!(who(&code(), &[one]), Some("one"));
}

fn with_cost(id: &str, used: f64, session: f64) -> Seat {
    let mark = Cost {
        work: None,
        session,
        week: 2.0,
    };
    let mut one = seat(id, "red", 0.0, DAY);
    one.session = window(used, 4.0 * HOUR, 0.5);
    one.usual = vec![Usual {
        middle: mark,
        mark,
        ..plain_usual("red-1")
    }];
    one
}

#[test]
fn the_default_cost_is_only_for_a_job_too_big_for_an_empty_plan() {
    let cost = |choice: &Choice, at: usize| choice.looked[at].room.unwrap().session_cost;
    let used = with_cost("used", 60.0, 40.0);
    let choice = run(&code(), std::slice::from_ref(&used));
    let reset = Wait::Reset(NOW + 4.0 * HOUR);
    assert_eq!(choice.decision, Decision::Wait(reset));
    let choice = run(&code(), &[used, with_cost("big", 0.0, 90.0)]);
    assert!(matches!(choice.decision, Decision::Take { seat: 1, .. }));
    assert_eq!((cost(&choice, 0), cost(&choice, 1)), (40.0, 10.0));
    let mut busy = with_cost("busy", 50.0, 90.0);
    busy.running = 1;
    busy.held_session = Amount::percent(30.0);
    let choice = run(&code(), &[busy]);
    assert!(
        !matches!(choice.decision, Decision::Take { .. }),
        "{choice:?}"
    );
}
