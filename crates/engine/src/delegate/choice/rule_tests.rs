use super::learn::{learn, Rows, Special};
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

fn offer(model: &str, maker: &str, roles: &[&str]) -> Offer {
    Offer {
        model: model.into(),
        maker: maker.into(),
        roles: roles.iter().map(|role| role.to_string()).collect(),
        ..Offer::default()
    }
}

fn seat(id: &str, maker: &str, week: f64, resets_in: f64) -> Seat {
    Seat {
        id: id.into(),
        tool: maker.into(),
        offers: vec![offer(&format!("{maker}-1"), maker, &["code", "review"])],
        session: window(0.0, 4.0 * HOUR),
        week: window(week, resets_in),
        ..Seat::default()
    }
}

fn unknown(id: &str, maker: &str) -> Seat {
    Seat {
        session: None,
        week: None,
        ..seat(id, maker, 0.0, DAY)
    }
}

fn job(role: &str) -> Job {
    Job {
        role: role.into(),
        special: role != "code",
        ..Job::default()
    }
}

fn urgent(role: &str) -> Job {
    Job {
        urgent: true,
        ..job(role)
    }
}

fn run(job: &Job, seats: &[Seat]) -> Choice {
    choose(job, seats, Host::default(), NOW)
}

fn who<'a>(job: &Job, seats: &'a [Seat]) -> Option<&'a str> {
    match run(job, seats).decision {
        Decision::Take { seat, .. } => Some(seats[seat].id.as_str()),
        _ => None,
    }
}

fn why(job: &Job, seats: &[Seat]) -> Option<Why> {
    match run(job, seats).decision {
        Decision::Take { why, .. } => Some(why),
        _ => None,
    }
}

fn waits(job: &Job, seats: &[Seat]) -> Option<Wait> {
    match run(job, seats).decision {
        Decision::Wait(wait) => Some(wait),
        _ => None,
    }
}

fn seen(job: &Job, seats: &[Seat], at: usize) -> Seen {
    run(job, seats).looked[at].seen
}

fn reviews() -> Vec<Special> {
    vec![Special {
        role: "review".into(),
        needs: Vec::new(),
        by_another: true,
    }]
}

fn filled(mut seats: Vec<Seat>) -> Vec<Seat> {
    learn(&Rows::default(), NOW).fill(&mut seats, &reviews(), None, NOW);
    seats
}

#[test]
fn code_never_takes_the_last_points_before_the_start_limit_that_reviews_need() {
    let seats = filled(vec![
        seat("codex", "codex", 83.0, 3.0 * DAY),
        seat("other", "agy", 83.0, 3.0 * DAY),
    ]);
    assert_eq!(who(&job("code"), &seats), None);
    assert!(who(&job("review"), &seats).is_some());
    let shown = run(&job("review"), &seats).looked[0].room.unwrap();
    assert_eq!(shown.week_left, Some(2.0));
    assert_eq!(shown.session_left, Some(85.0));
}

#[test]
fn a_job_that_would_pass_the_start_limit_does_not_fit() {
    let one = seat("one", "red", 83.5, 3.0 * DAY);
    let at = Some(NOW + 3.0 * DAY);
    assert_eq!(seen(&job("review"), &[one], 0), Seen::WeekShort(at));
    let mut late = seat("late", "red", 10.0, 3.0 * DAY);
    late.session = window(76.0, HOUR);
    let at = Some(NOW + HOUR);
    assert_eq!(seen(&job("code"), &[late], 0), Seen::SessionShort(at));
}

fn stand_in(mut one: Seat) -> Seat {
    one.offers[0].stands_in = one.offers[0].roles.clone();
    one
}

#[test]
fn a_stand_in_is_taken_only_when_no_marked_pick_has_room() {
    let marked = seat("marked", "red", 10.0, 6.0 * DAY);
    let sooner = stand_in(seat("stand-in", "blue", 10.0, DAY));
    let seats = [sooner.clone(), marked.clone()];
    assert_eq!(who(&job("code"), &seats), Some("marked"));
    assert_eq!(why(&job("code"), &seats), Some(Why::Marked));
    let full = seat("marked", "red", 90.0, 6.0 * DAY);
    let later = stand_in(seat("later", "green", 10.0, 3.0 * DAY));
    let seats = [later, full, sooner];
    assert_eq!(who(&job("code"), &seats), Some("stand-in"));
}

#[test]
fn an_urgent_job_takes_a_free_stand_in_before_it_borrows_and_a_marked_pick_before_a_stand_in() {
    let mut marked = seat("marked", "red", 60.0, 6.0 * DAY);
    marked.needed = Kept::Share(30.0);
    let mut other = stand_in(seat("stand-in", "blue", 10.0, 6.0 * DAY));
    let seats = [marked.clone(), other.clone()];
    assert_eq!(who(&urgent("code"), &seats), Some("stand-in"));
    other.week = window(54.0, 6.0 * DAY);
    other.needed = Kept::Share(30.0);
    let seats = [other, marked];
    assert_eq!(who(&urgent("code"), &seats), Some("marked"));
}

#[test]
fn the_share_for_reviews_is_split_only_among_plans_that_are_open_now() {
    let two = |second: Seat| filled(vec![seat("one", "red", 10.0, 3.0 * DAY), second]);
    let open = two(seat("two", "blue", 10.0, 3.0 * DAY));
    assert_eq!(open[0].needed, Kept::Share(15.0));
    let mut at_limit = seat("two", "blue", 10.0, 3.0 * DAY);
    at_limit.closed = Some(Closed::Until(Some(NOW + HOUR)));
    let mut off = seat("two", "blue", 10.0, 3.0 * DAY);
    off.closed = Some(Closed::Off);
    let full = seat("two", "blue", 86.0, 3.0 * DAY);
    let mut unable = seat("two", "blue", 10.0, 3.0 * DAY);
    unable.offers[0].roles = vec!["code".into()];
    for (name, second) in [
        ("at its limit", at_limit.clone()),
        ("off", off),
        ("full", full),
        ("can't review", unable),
    ] {
        assert_eq!(two(second)[0].needed, Kept::Share(30.0), "{name}");
    }
    at_limit.closed = Some(Closed::Until(Some(NOW - HOUR)));
    assert_eq!(two(at_limit)[0].needed, Kept::Share(15.0));
}

#[test]
fn a_kept_share_shrinks_in_a_straight_line_over_the_last_day() {
    let room = |hours: f64, session: f64| {
        let mut one = seat("one", "red", 10.0, hours * HOUR);
        one.session = window(session, HOUR);
        one.needed = Kept::Share(30.0);
        one.chat = Kept::Share(20.0);
        run(&job("code"), &[one]).looked[0].room.unwrap()
    };
    for (hours, needed, chat) in [
        (72.0, 30.0, 20.0),
        (24.0, 30.0, 20.0),
        (12.0, 15.0, 10.0),
        (6.0, 7.5, 5.0),
        (0.0001, 0.0, 0.0),
    ] {
        let shown = room(hours, 0.0);
        assert!((shown.needed - needed).abs() < 0.01, "{hours} {shown:?}");
        assert!((shown.chat - chat).abs() < 0.01, "{hours} {shown:?}");
        assert!(
            (shown.session_chat - chat).abs() < 0.01,
            "{hours} {shown:?}"
        );
    }
    let mut forecast = seat("one", "red", 10.0, 12.0 * HOUR);
    forecast.needed = Kept::Daily {
        usual: Amount::percent(4.0),
        busy: Amount::percent(8.0),
    };
    let shown = run(&job("code"), &[forecast]).looked[0].room.unwrap();
    assert!((shown.needed - 4.0).abs() < 0.01, "{shown:?}");
}

#[test]
fn with_unknown_limits_the_main_account_comes_last_of_all() {
    let mut main = unknown("main", "red");
    main.main = true;
    let seats = [main.clone(), unknown("second", "red")];
    assert_eq!(who(&job("code"), &seats), Some("second"));
    let mut review = job("review");
    review.written_by = vec![Writer {
        maker: "blue".into(),
        model: Some("blue-9".into()),
    }];
    let seats = [main.clone(), seat("own", "blue", 80.0, DAY)];
    assert_eq!(who(&review, &seats), Some("own"));
    assert_eq!(who(&job("code"), &[main]), Some("main"));
}

#[test]
fn a_running_job_is_waited_for_only_on_a_plan_that_is_open_otherwise() {
    let mut crowded = seat("crowded", "red", 10.0, 3.0 * DAY);
    crowded.most = Some(1);
    crowded.running = 1;
    let full = seat("full", "blue", 90.0, DAY);
    let seats = [full.clone(), crowded.clone()];
    assert_eq!(waits(&job("code"), &seats), Some(Wait::JobEnds));
    crowded.week = window(90.0, 3.0 * DAY);
    let seats = [full, crowded];
    let reset = Some(Wait::Reset(NOW + DAY));
    assert_eq!(waits(&job("code"), &seats), reset);
}

#[test]
fn the_time_to_try_again_is_when_nothing_else_stands_in_the_way() {
    let mut both = seat("both", "red", 80.0, 3.0 * DAY);
    both.session = window(84.0, HOUR);
    both.needed = Kept::Share(30.0);
    let week = Some(Wait::Reset(NOW + 3.0 * DAY));
    assert_eq!(waits(&job("code"), &[both.clone()]), week);
    let hour = Some(Wait::Reset(NOW + HOUR));
    assert_eq!(waits(&job("review"), &[both]), hour);
    let mut writer = seat("writer", "blue", 10.0, 3.0 * DAY);
    writer.closed = Some(Closed::Until(Some(NOW + HOUR)));
    let mut review = job("review");
    review.written_by = vec![Writer {
        maker: "blue".into(),
        model: None,
    }];
    let seats = [writer, seat("full", "red", 90.0, 2.0 * DAY)];
    assert_eq!(waits(&review, &seats), hour, "it may review then");
    review.written_by[0].model = Some("blue-1".into());
    let days = Some(Wait::Reset(NOW + 2.0 * DAY));
    assert_eq!(waits(&review, &seats), days);
}

#[test]
fn without_a_known_time_none_is_named() {
    let mut held = seat("held", "red", 10.0, 3.0 * DAY);
    held.closed = Some(Closed::Until(None));
    assert_eq!(waits(&job("code"), &[held]), Some(Wait::Unknown));
}

#[test]
fn urgent_is_offered_only_when_it_helps() {
    let helps = |job: &Job, seats: &[Seat]| urgent_helps(job, seats, Host::default(), NOW);
    let mut kept = seat("kept", "red", 60.0, 3.0 * DAY);
    kept.needed = Kept::Share(30.0);
    let kept = [kept];
    assert!(helps(&job("code"), &kept));
    assert!(!helps(&urgent("code"), &kept));
    assert!(!helps(&job("code"), &[seat("full", "red", 90.0, DAY)]));
}

#[test]
fn the_reason_of_an_urgent_job_names_the_share_that_stood_in_its_way() {
    let borrowed = |change: &dyn Fn(&mut Seat)| {
        let mut one = seat("one", "red", 60.0, 3.0 * DAY);
        change(&mut one);
        match why(&urgent("code"), &[one]) {
            Some(Why::Borrowed(taken)) => (taken.needed > 0.0, taken.chat > 0.0),
            other => panic!("{other:?}"),
        }
    };
    let needed = borrowed(&|one| one.needed = Kept::Share(30.0));
    assert_eq!(needed, (true, false));
    let chat = borrowed(&|one| one.chat = Kept::Share(30.0));
    assert_eq!(chat, (false, true));
    let session = borrowed(&|one| {
        one.week = window(5.0, 3.0 * DAY);
        one.session = window(60.0, HOUR);
        one.chat = Kept::Share(30.0);
    });
    assert_eq!(session, (false, true));
}

#[test]
fn a_tool_without_a_named_model_counts_whole_as_the_writer() {
    let mut mixed = seat("mixed", "agy", 10.0, 3.0 * DAY);
    mixed.offers.push(offer("claude-9", "claude", &["review"]));
    let by = |tool: &str| Job {
        written_by: vec![Writer {
            maker: tool.into(),
            model: None,
        }],
        ..job("review")
    };
    let alone = run(&by("agy"), &[mixed.clone()]);
    let other_model = Decision::Take {
        seat: 0,
        offer: 1,
        why: Why::NoOtherMaker,
    };
    assert_eq!(alone.decision, other_model, "its model of another maker");
    let elsewhere = seat("elsewhere", "claude", 10.0, 3.0 * DAY);
    let seats = [mixed, elsewhere];
    for looked in &run(&by("agy"), &seats).looked[..2] {
        assert_eq!(looked.seen, Seen::MayHaveWrittenIt);
    }
    assert_eq!(who(&by("agy"), &seats), Some("elsewhere"));
    assert_eq!(who(&by("claude"), &seats), Some("mixed"));
}

#[test]
fn an_image_may_be_made_by_the_tool_that_wrote_the_code() {
    let mut seats = vec![seat("own", "red", 10.0, 3.0 * DAY)];
    seats[0].offers[0].roles.push("image".into());
    let kinds = [Special {
        role: "image".into(),
        needs: Vec::new(),
        by_another: false,
    }];
    learn(&Rows::default(), NOW).fill(&mut seats, &kinds, Some("red"), NOW);
    assert_eq!(seats[0].needed, Kept::Share(30.0));
}
