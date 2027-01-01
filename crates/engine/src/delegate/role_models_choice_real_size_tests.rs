use super::jobs::{work_of, Left};
use super::plans::Covers;
use super::*;
use crate::delegate::choice::replay::{replay_all, Plan, Worths};
use crate::words::delegate::{seat_full, seat_unavailable};

const DAYS_BEFORE: Covers = (START - 10.0 * DAY, SPAN.1);

fn day(at: f64) -> f64 {
    START + at * DAY
}

fn week(used: f64, at: f64, resets_at: f64) -> Read {
    let seen = PlanUse {
        session: None,
        session_resets_at: None,
        week_resets_at: Some(resets_at),
        ..super::used(0.0, used, at)
    };
    read(Tool::Claude, seen, "one")
}

fn claude(at: f64, work: f64) -> Spent {
    spent(Tool::Claude, "one", at, work, false)
}

fn one_plan(read: &[Read], spent: &[Spent], covers: Covers) -> (Plan, Sizes) {
    let seats = vec![seat(Tool::Claude, "one")];
    let (mut plans, sizes) = plans_of(seats, read, spent, 0.01, (SPAN, covers));
    (plans.remove(0), sizes)
}

#[test]
fn a_week_is_worked_out_from_its_newest_reading_alone() {
    let read = [
        week(20.0, day(2.5), day(8.0)),
        week(40.0, day(7.0), day(8.0)),
        week(2.0, day(8.5), day(15.0)),
    ];
    let work = [
        claude(day(0.5), 15.0),
        claude(day(2.0), 8.0),
        claude(day(6.0), 12.0),
        claude(day(7.5), 9.0),
    ];
    let (plan, sizes) = one_plan(&read, &work, DAYS_BEFORE);
    assert!(close(plan.week_work, 50.0), "20 is 40 %: {plan:?}");
    let found = (sizes.week.reading, sizes.week.rise, sizes.week.raised);
    assert_eq!(found, (1, 0, 0), "a rise of 20 would say 60");
}

#[test]
fn a_session_is_worked_out_from_one_reading_when_its_start_is_known() {
    let seen = |resets_at: Option<f64>| PlanUse {
        session_resets_at: resets_at,
        ..super::used(50.0, 1.0, START + 9.0 * HOUR)
    };
    let work = [
        claude(START + 6.0 * HOUR, 5.0),
        claude(START + 8.0 * HOUR, 7.0),
    ];
    let of = |resets_at: Option<f64>| {
        let read = [read(Tool::Claude, seen(resets_at), "one")];
        let (plan, sizes) = one_plan(&read, &work, DAYS_BEFORE);
        (plan.session_work, sizes.session.reading)
    };
    let (known, count) = of(Some(START + 12.0 * HOUR));
    assert!(close(known, 14.0) && count == 1, "{known}");
    assert_eq!(of(None).1, 0, "no start is known");
    let over = of(Some(START + 8.5 * HOUR));
    assert_eq!(over.1, 0, "a window that had ended says nothing");
}

#[test]
fn a_reading_under_ten_percent_or_a_log_that_starts_later_says_no_size() {
    let work = [claude(day(2.0), 8.0), claude(day(3.0), 12.0)];
    let reading = |used: f64| [week(used, day(7.0), day(8.0))];
    let of = |used: f64, covers: Covers| one_plan(&reading(used), &work, covers).1.week;
    assert_eq!(of(10.0, DAYS_BEFORE).reading, 1);
    assert_eq!(of(9.0, DAYS_BEFORE).reading, 0);
    let begins = day(1.0);
    assert_eq!(of(40.0, (begins, SPAN.1)).reading, 1);
    let middle = of(40.0, (begins + HOUR, SPAN.1));
    assert_eq!((middle.reading, middle.plain), (0, 1), "{middle:?}");
    let ends_early = of(40.0, (begins, day(6.0)));
    assert_eq!(ends_early.reading, 0, "the log was read before the reading");
}

#[test]
fn a_log_that_starts_in_the_middle_of_the_window_leaves_the_rise() {
    let read = [
        week(20.0, day(2.5), day(8.0)),
        week(40.0, day(7.0), day(8.0)),
    ];
    let work = [claude(day(2.0), 8.0), claude(day(6.0), 12.0)];
    let (plan, sizes) = one_plan(&read, &work, (day(1.5), SPAN.1));
    assert!(close(plan.week_work, 60.0), "12 is 20 %: {plan:?}");
    assert_eq!((sizes.week.reading, sizes.week.rise), (0, 1));
}

#[test]
fn no_plan_is_smaller_than_the_most_its_account_did_in_such_a_window() {
    let work = [
        claude(day(1.0), 30.0),
        claude(day(1.0) + 4.0 * HOUR, 5.0),
        claude(day(1.0) + 6.0 * HOUR, 10.0),
        claude(day(8.0) + HOUR, 20.0),
        claude(day(-3.0), 900.0),
    ];
    let (plan, sizes) = one_plan(&[], &work, DAYS_BEFORE);
    assert!(close(plan.session_work, 35.0), "{plan:?}");
    assert!(close(plan.week_work, 45.0), "{plan:?}");
    assert_eq!((sizes.session.raised, sizes.week.raised), (1, 1));

    let read = [week(50.0, day(9.0), day(14.5))];
    let (plan, sizes) = one_plan(&read, &work, DAYS_BEFORE);
    let found = (sizes.week.reading, sizes.week.raised);
    assert!(close(plan.week_work, 45.0), "not the 40 of the reading");
    assert_eq!(found, (1, 1));

    let read = [week(10.0, day(9.0), day(14.5))];
    let (plan, sizes) = one_plan(&read, &work, DAYS_BEFORE);
    assert!(close(plan.week_work, 200.0), "{plan:?}");
    assert_eq!(sizes.week.raised, 0);
    assert!(plan.session_work.is_infinite(), "no reading has a session");
}

fn failed(tool: &str, at: f64) -> Delegation {
    let mut one = done(tool, "opus", at, 30.0);
    one.outcome = Some(record::End::Failed);
    one
}

fn refused(at: f64) -> Delegation {
    let mut one = failed("codex", at);
    one.session = None;
    one.ended = Some(at + 1.0);
    one.tried_accounts = vec!["one".into(), "two".into()];
    one.skipped_accounts = vec![seat_full("one"), seat_full("two")];
    one
}

fn asked_with(case: &Case, payer: &dyn Fn(&Delegation, f64) -> String) -> (Vec<Asked>, Left) {
    let world = World {
        offers: &offers(),
        main_maker: Some("claude"),
        spent: &case.costs,
        payer,
    };
    case.with(|records| asked(records, &world, SPAN))
}

fn nobody(_: &Delegation, _: f64) -> String {
    String::new()
}

#[test]
fn only_a_limit_met_while_working_counts_as_one() {
    let hour = |at: f64| START + at * HOUR;
    let well = |at: f64| {
        let mut one = done("codex", "gpt-6-sol", hour(at), 30.0);
        one.tried_accounts = vec!["one".into(), "two".into()];
        one.attempt_accounts = vec!["one".into()];
        one.skipped_accounts = vec![seat_full("two")];
        one
    };
    let mut moved = well(2.0);
    moved.attempt_accounts = vec!["one".into(), "two".into()];
    moved.skipped_accounts = vec![seat_full("one")];
    moved.retried_on = Some("two".into());
    let mut stalled = moved.clone();
    stalled.started = hour(3.0);
    stalled.skipped_accounts = Vec::new();
    stalled.quiet_secs = Some(900);
    let mut both = failed("codex", hour(4.0));
    both.attempt_accounts = moved.attempt_accounts.clone();
    both.skipped_accounts = vec![seat_full("one"), seat_full("two")];
    let mut broke = failed("codex", hour(5.0));
    broke.tried_accounts = vec!["one".into()];
    broke.attempt_accounts = vec!["one".into()];
    broke.skipped_accounts = vec![seat_unavailable("two")];
    let mut read_full = failed("claude", hour(6.0));
    read_full.use_at_end = Some(used(97.0, 20.0, hour(6.6)));
    let unsaid = failed("claude", hour(7.0));
    let mut case = Case::of(vec![
        well(1.0),
        moved,
        stalled,
        both,
        broke,
        read_full,
        unsaid,
        refused(hour(8.0)),
    ]);
    for (turn, one) in case.jobs.iter_mut().enumerate() {
        one.description = format!("job {turn}");
    }
    let (asked, left) = asked_with(&case, &nobody);
    let limits: Vec<u32> = asked.iter().map(|one| one.limits).collect();
    assert_eq!(limits, [0, 1, 0, 2, 0, 1, 0]);
    assert_eq!((left.refused, left.unsaid), (1, 1));
    assert!(
        asked.iter().all(|one| !one.refused),
        "each of them ran first"
    );
}

#[test]
fn a_refusal_before_a_job_that_ran_is_counted_apart_and_not_replayed() {
    let mut first = refused(START + HOUR);
    let mut ran = done("codex", "gpt-6-sol", START + 2.0 * HOUR, 30.0);
    (first.description, ran.description) = (PROMPT.into(), PROMPT.into());
    let (asked, left) = asked_with(&Case::of(vec![first, ran]), &nobody);
    assert_eq!(asked.len(), 1);
    let one = &asked[0];
    assert_eq!((one.due.at, one.limits, one.well), (START + HOUR, 0, true));
    assert!(one.refused, "its first ask was");
    assert_eq!((left.refused, left.again), (0, 0));
}

#[test]
fn a_job_without_an_account_is_placed_by_the_login_in_use_or_left_out() {
    let job = |at: f64, tool: &str| {
        let mut one = done(tool, "opus", START + at * HOUR, 30.0);
        one.account = None;
        one
    };
    let mut elsewhere = job(3.0, "codex");
    elsewhere.machine = Some("somewhere".into());
    let mut never = refused(START + 4.0 * HOUR);
    never.account = None;
    let case = Case::of(vec![
        job(1.0, "codex"),
        job(2.0, "claude"),
        elsewhere,
        never,
        done("claude", "opus", START + 5.0 * HOUR, 30.0),
    ])
    .cost(1, 6.0);
    let in_use = |_: &Delegation, at: f64| match at < START + 1.5 * HOUR {
        true => "login".to_string(),
        false => String::new(),
    };
    let (asked, left) = asked_with(&case, &in_use);
    let accounts: Vec<&str> = asked.iter().map(|one| one.account.as_str()).collect();
    assert_eq!(accounts, ["login", "one"]);
    let unnamed = &left.unnamed;
    let by_tool: Vec<(&str, usize)> = unnamed.tools.iter().map(|(a, b)| (*a, *b)).collect();
    assert_eq!(by_tool, [("claude", 1), ("codex", 3)]);
    let of = (unnamed.in_use, unnamed.refused, unnamed.elsewhere);
    assert_eq!((of, unnamed.unplaced), ((1, 1, 1), 1));
    assert_eq!(unnamed.work, 6.0);
}

#[test]
fn a_size_counts_the_very_work_the_replay_spends() {
    let hour = |at: f64| START + at * HOUR;
    let mut first = failed("claude", hour(1.0));
    first.description = PROMPT.into();
    let mut again = done("claude", "opus", hour(2.0), 90.0);
    again.description = PROMPT.into();
    let mut moved = done("claude", "opus", hour(5.0), 60.0);
    moved.earlier_plans = vec![record::PlanTime {
        account: "two".into(),
        began: hour(5.0),
        ended: hour(5.25),
        ..record::PlanTime::default()
    }];
    let unknown = done("claude", "opus", hour(8.0), 30.0);
    let mut lost = done("claude", "opus", hour(9.0), 30.0);
    lost.account = None;
    let case = Case::of(vec![first, again, moved, unknown, lost])
        .cost(0, 50.0)
        .cost(1, 6.0)
        .cost(2, 8.0)
        .cost(4, 70.0);
    let (asked, left) = asked_with(&case, &nobody);
    assert_eq!((left.again, left.again_work), (1, 50.0));
    let due: Vec<f64> = asked.iter().map(|one| one.due.work).collect();
    assert_eq!(due.len(), 3);
    assert!(!asked[2].known && due[2] > 0.0, "the usual amount");
    let counted = work_of(&asked);
    let of = |account: &str| -> f64 {
        let own = counted.iter().filter(|one| one.account == account);
        own.map(|one| one.work).sum()
    };
    assert!(close(of("two"), 2.0), "a quarter of its time");
    assert!(close(of("one") + of("two"), due.iter().sum()));
    assert!(counted.iter().all(|one| !one.chat));

    let whole = due.iter().sum::<f64>() + 4.0;
    let placed = of("one") + 4.0;
    let mut all = counted;
    all.push(spent(Tool::Claude, "one", hour(3.0), 4.0, true));
    let reading = [week(40.0, hour(20.0), hour(20.0) + DAY)];
    let (plan, _) = one_plan(&reading, &all, DAYS_BEFORE);
    assert!(close(plan.week_work * 0.4, placed), "{plan:?}");
    let here = Plan {
        week_resets_at: hour(20.0) - 600.0,
        ..plan.clone()
    };
    let own: Vec<_> = asked.iter().map(|one| one.due.clone()).collect();
    let until = (START, hour(20.0));
    let first = |_: &Job, _: &mut [Place], _: Host, _: f64| Ok((0, 0));
    let replayed = replay_all(&[here], &own, until, Worths::Shipped, &first);
    assert_eq!(replayed.score.done, 3);
    let used = plan.week_work - replayed.score.lost;
    assert!(close(used, whole), "{used} is not {whole}");
}

#[test]
fn a_folder_with_one_good_reading_has_a_week_worked_out_from_it() {
    let data = TempDir::new("replay-real-reading");
    data.write("data/settings.json", &settings(&[MAIL]));
    let mut logged = Vec::new();
    for turn in 0..28 {
        let at = START + f64::from(turn) * 12.0 * HOUR;
        let mut one = done("claude", "opus", at, 30.0);
        one.account = Some(MAIL.into());
        one.use_at_end = (turn == 27).then(|| PlanUse {
            account: MAIL.into(),
            week_resets_at: Some(at + DAY),
            session_resets_at: Some(at + 4.0 * HOUR),
            ..used(5.0, 50.0, at + 1_801.0)
        });
        saved(&data, &one);
        logged.push(cost_line(&one));
    }
    let log = format!("data/{}", claude_log::FILE_NAME);
    data.write(&log, &logged.join("\n"));
    let text = run::replayed(&data.path("data"), 14.0, SPAN.1).unwrap();
    says_nothing_private(&text);
    let size = "size of a week: one reading 1,";
    let log = "goes back 14.0 days and was read up to 0.0 hours ago";
    for line in [size, log, "jobs refused before they started, left out: 0"] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let last = text.lines().last().unwrap();
    assert!(last.starts_with("can be trusted: "), "{text}");
}
