use super::learn::*;
use super::*;

const NOW: f64 = 1_798_700_000.0;
const HOUR: f64 = 3_600.0;

fn job(days_ago: f64, role: &str, model: &str, work: f64) -> JobRow {
    let began = NOW - days_ago * DAY;
    JobRow {
        began,
        ended: began + 600.0,
        role: role.into(),
        special: role == "review" || role == "image",
        model: model.into(),
        maker: model.split('-').next().unwrap().into(),
        account: "a".into(),
        pool: String::new(),
        written_by: None,
        work: Some(work),
        part: 1.0,
        beside_chat: false,
        end: End::Well,
    }
}

fn reading(at: f64, session: f64, week: f64) -> ReadingRow {
    ReadingRow {
        at,
        account: "a".into(),
        pool: String::new(),
        session: Some(session),
        week: Some(week),
        session_resets_at: Some(NOW + DAY),
        week_resets_at: Some(NOW + DAY),
    }
}

fn risen(rises: &[(f64, f64)]) -> Rows {
    let mut rows = Rows::default();
    for (at, (session, week)) in rises.iter().enumerate() {
        let mut one = job(12.0 - at as f64, "code", "red-1", 0.0);
        one.work = None;
        rows.readings.push(reading(one.began, 10.0, 20.0));
        rows.readings
            .push(reading(one.ended, 10.0 + session, 20.0 + week));
        rows.jobs.push(one);
    }
    rows
}

fn cost(rows: &Rows, account: &str) -> (f64, f64) {
    let learned = learn(rows, NOW);
    let usual = learned.usual_on("code", "red-1", (account, ""));
    (usual.mark.session, usual.mark.week)
}

#[test]
fn a_reading_that_did_not_move_counts_as_a_rise_of_nothing() {
    let mut rows = risen(&[(0.0, 0.0), (0.0, 0.0), (12.0, 3.0)].repeat(3));
    assert_eq!(cost(&rows, "a"), (4.0, 1.0));
    for job in &mut rows.jobs {
        job.work = Some(2.0);
    }
    assert_eq!(learn(&rows, NOW).worth("a", ""), (Some(0.5), Some(2.0)));
}

#[test]
fn readings_across_a_reset_are_left_out() {
    let mut rows = risen(&[(4.0, 1.0); 6]);
    for at in 0..6 {
        rows.readings[at * 2].session = Some(3.0);
        rows.readings[at * 2 + 1].session = Some(12.0);
    }
    assert_eq!(cost(&rows, "a"), (9.0, 1.0));
    let reset = |row: &ReadingRow| Some(row.at + 300.0);
    for at in 0..6 {
        rows.readings[at * 2].session_resets_at = reset(&rows.readings[at * 2]);
    }
    assert_eq!(cost(&rows, "a"), (10.0, 1.0), "the reset came in between");
    for at in 0..6 {
        rows.readings[at * 2].session_resets_at = Some(NOW - 7.0 * HOUR);
    }
    assert_eq!(cost(&rows, "a"), (10.0, 1.0), "another window was read");
    for at in 0..6 {
        rows.readings[at * 2].session_resets_at = None;
    }
    assert_eq!(cost(&rows, "a"), (10.0, 1.0), "no reset time is known");
}

#[test]
fn a_cost_is_learned_for_its_own_plan_and_held_near_the_default() {
    let large = risen(&[(60.0, 40.0); 5]);
    assert_eq!(cost(&large, "a"), (40.0, 8.0));
    assert_eq!(cost(&large, "b"), (10.0, 2.0));
    assert_eq!(cost(&risen(&[(0.0, 0.0); 5]), "a"), (2.5, 0.5));
    let mut worked = risen(&[(8.0, 1.0); 5]);
    for job in &mut worked.jobs {
        job.work = Some(1.0);
    }
    for at in 0..5 {
        let mut dear = job(1.0 + at as f64 / 10.0, "code", "red-1", 100.0);
        dear.account = "b".into();
        worked.jobs.push(dear);
    }
    assert_eq!(cost(&worked, "a"), (40.0, 8.0), "by its work it is 800");
}

#[test]
fn a_learned_cost_never_makes_a_job_impossible() {
    let mut own = seat("a", "red-1");
    own.session.as_mut().unwrap().used = 50.0;
    let mut seats = [own];
    let base = || Job {
        role: "code".into(),
        ..Job::default()
    };
    let learned = learn(&risen(&[(60.0, 40.0); 5]), NOW);
    let job = learned.job(base(), &mut seats);
    let choice = choose(&job, &seats, Host::default(), NOW);
    assert!(
        matches!(choice.decision, Decision::Take { .. }),
        "{choice:?}"
    );
    assert_eq!(choice.looked[0].room.unwrap().session_cost, 10.0);
    seats[0].session.as_mut().unwrap().used = 80.0;
    let choice = choose(&job, &seats, Host::default(), NOW);
    assert!(matches!(choice.decision, Decision::Wait(_)), "{choice:?}");
}

#[test]
fn jobs_at_the_same_time_share_the_rise() {
    let mut rows = risen(&[(8.0, 2.0); 6]);
    for at in 0..6 {
        let mut beside = rows.jobs[at].clone();
        beside.began += 60.0;
        beside.ended += 60.0;
        rows.readings[at * 2 + 1].at += 60.0;
        rows.jobs.push(beside);
    }
    assert_eq!(cost(&rows, "a"), (4.0, 1.0));
    for job in rows.jobs.iter_mut().skip(6) {
        job.model = "red-2".into();
    }
    assert_eq!(cost(&rows, "a"), (10.0, 2.0), "whose rise is it?");
}

#[test]
fn a_job_beside_the_persons_chat_does_not_use_its_neighbours_readings() {
    let mut rows = Rows::default();
    for day in 1..7 {
        let day = f64::from(day);
        let mut chatting = job(day, "code", "red-1", 1.0);
        chatting.beside_chat = true;
        rows.readings.push(reading(chatting.began, 10.0, 20.0));
        rows.readings.push(reading(chatting.ended, 30.0, 24.0));
        rows.jobs.push(chatting);
    }
    assert_eq!(cost(&rows, "a"), (10.0, 2.0));
    assert_eq!(learn(&rows, NOW).worth("a", ""), (None, None));
}

#[test]
fn a_job_that_moved_counts_once_with_a_part_on_each_plan() {
    let mut rows = risen(&[(8.0, 2.0); 6]);
    for job in &mut rows.jobs {
        job.part = 0.5;
    }
    assert_eq!(cost(&rows, "a"), (10.0, 2.0), "three jobs in all");
    rows.jobs
        .extend(rows.jobs.clone().into_iter().map(|job| JobRow {
            account: "b".into(),
            ..job
        }));
    let more = risen(&[(4.0, 1.0); 9]);
    let late = |at: f64| at + 0.5 * DAY;
    rows.jobs.extend(more.jobs.into_iter().map(|job| JobRow {
        began: late(job.began),
        ended: late(job.ended),
        ..job
    }));
    rows.readings
        .extend(more.readings.into_iter().map(|one| ReadingRow {
            at: late(one.at),
            ..one
        }));
    assert_eq!(cost(&rows, "a"), (7.0, 1.75));
    let ends = learn(&rows, NOW).usual("code", "red-1").ends_well;
    assert_eq!(ends, 1.0);
}

#[test]
fn a_plan_no_review_fits_on_does_not_share_the_kept_part() {
    let mut seats = [
        seat("main", "red-1"),
        seat("other", "blue-1"),
        seat("third", "green-1"),
    ];
    seats[2].week.as_mut().unwrap().used = 84.0;
    let learned = learn(&Rows::default(), NOW);
    learned.fill(&mut seats, &kinds(), Some("red"), NOW);
    assert_eq!(seats[1].needed, Kept::Share(30.0));
    assert_eq!(seats[2].needed, Kept::Nothing);
}

fn offer(model: &str, roles: &[&str]) -> Offer {
    Offer {
        model: model.into(),
        effort: String::new(),
        maker: model.split('-').next().unwrap().into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        ..Offer::default()
    }
}

fn seat(id: &str, model: &str) -> Seat {
    let window = Some(Window {
        used: 0.0,
        resets_at: Some(NOW + 2.0 * DAY),
        worth: None,
    });
    Seat {
        id: id.into(),
        tool: model.split('-').next().unwrap().into(),
        offers: vec![offer(model, &["code", "review"])],
        session: window,
        week: window,
        ..Seat::default()
    }
}

fn kinds() -> Vec<Special> {
    vec![Special {
        role: "review".into(),
        needs: Vec::new(),
        by_another: true,
    }]
}

#[test]
fn the_usual_cost_needs_five_jobs_and_cuts_the_odd_one() {
    let mut rows = Rows::default();
    for (at, work) in [4.0, 5.0, 6.0, 5.0].into_iter().enumerate() {
        rows.jobs.push(job(at as f64 + 0.5, "code", "red-1", work));
    }
    let few = learn(&rows, NOW).usual("code", "red-1");
    assert_eq!(few, plain_usual("red-1"));
    rows.jobs.push(job(5.0, "code", "red-1", 7.0));
    rows.jobs.push(job(6.0, "code", "red-1", 500.0));
    rows.jobs.push(job(20.0, "code", "red-1", 90.0));
    let known = learn(&rows, NOW).usual("code", "red-1");
    assert_eq!(known.middle.work, Some(5.0));
    assert_eq!(known.mark.work, Some(7.0));
    assert_eq!(
        learn(&rows, NOW).usual("review", "red-1"),
        plain_usual("red-1")
    );
}

#[test]
fn a_limit_or_a_stop_does_not_count_against_a_model() {
    let mut rows = Rows::default();
    let ends = [
        End::Well,
        End::Well,
        End::Well,
        End::Badly,
        End::Limit,
        End::Stopped,
        End::Limit,
    ];
    for (at, end) in ends.into_iter().enumerate() {
        rows.jobs.push(JobRow {
            end,
            ..job(at as f64, "code", "red-1", 5.0)
        });
    }
    assert_eq!(learn(&rows, NOW).usual("code", "red-1").ends_well, 1.0);
    rows.jobs.push(job(8.0, "code", "red-1", 5.0));
    assert_eq!(learn(&rows, NOW).usual("code", "red-1").ends_well, 0.8);
}

fn worked(pairs: usize) -> Rows {
    let mut rows = Rows::default();
    for at in 0..pairs {
        let start = NOW - 10.0 * DAY + at as f64 * 6.0 * HOUR;
        rows.readings.push(reading(start, 0.0, at as f64 * 2.0));
        rows.jobs.push(JobRow {
            began: start + 60.0,
            ended: start + 600.0,
            ..job(0.0, "code", "red-1", 8.0)
        });
        rows.readings
            .push(reading(start + HOUR, 16.0, at as f64 * 2.0 + 2.0));
    }
    rows
}

#[test]
fn the_worth_of_a_percent_comes_from_readings_around_jobs() {
    assert_eq!(learn(&worked(4), NOW).worth("a", ""), (None, None));
    assert_eq!(
        learn(&worked(6), NOW).worth("a", ""),
        (Some(0.5), Some(4.0))
    );
    assert_eq!(learn(&worked(6), NOW).worth("b", ""), (None, None));
}

#[test]
fn readings_during_the_persons_own_chat_are_left_out() {
    let mut rows = worked(8);
    for at in 0..3 {
        let start = rows.readings[at * 2].at;
        rows.readings[at * 2 + 1].week = Some(90.0);
        rows.chat.push(ChatRow {
            began: start + 700.0,
            ended: start + 900.0,
            account: "a".into(),
            work: 300.0,
        });
    }
    assert_eq!(learn(&rows, NOW).worth("a", ""), (Some(0.5), Some(4.0)));
    rows.chat.push(ChatRow {
        began: NOW - 10.0 * DAY,
        ended: NOW,
        account: "a".into(),
        work: 300.0,
    });
    assert_eq!(learn(&rows, NOW).worth("a", ""), (None, None));
}

#[test]
fn a_new_user_keeps_thirty_percent_for_reviews_and_for_the_chat() {
    let mut seats = [seat("main", "red-1"), seat("other", "blue-1")];
    seats[0].main = true;
    let learned = learn(&Rows::default(), NOW);
    learned.fill(&mut seats, &kinds(), Some("red"), NOW);
    assert_eq!(seats[0].chat, Kept::Share(30.0));
    assert_eq!(seats[0].needed, Kept::Nothing);
    assert_eq!(seats[1].needed, Kept::Share(30.0));
    assert_eq!(seats[1].chat, Kept::Nothing);
    let mut three = [
        seat("main", "red-1"),
        seat("other", "blue-1"),
        seat("third", "green-1"),
    ];
    learned.fill(&mut three, &kinds(), Some("red"), NOW);
    assert_eq!(three[1].needed, Kept::Share(15.0));
    assert_eq!(three[2].needed, Kept::Share(15.0));
}

fn a_week_of_reviews() -> Rows {
    let mut rows = Rows::default();
    for day in 0..10 {
        let many = if day == 3 { 6 } else { 2 };
        for _ in 0..many {
            rows.jobs.push(JobRow {
                written_by: Some("red".into()),
                ..job(day as f64 + 0.5, "review", "blue-1", 5.0)
            });
        }
    }
    rows
}

#[test]
fn reviews_are_forecast_per_day_and_shared_by_the_seats_that_can_do_them() {
    let rows = a_week_of_reviews();
    let learned = learn(&rows, NOW);
    let mut one = [seat("main", "red-1"), seat("other", "blue-1")];
    learned.fill(&mut one, &kinds(), Some("red"), NOW);
    assert_eq!(one[0].needed, Kept::Nothing);
    let Kept::Daily { usual, busy } = one[1].needed else {
        panic!("{:?}", one[1].needed);
    };
    assert_eq!(usual.percent.round(), 5.0);
    assert!(busy.percent >= usual.percent);
    let mut two = [seat("other", "blue-1"), seat("more", "blue-1")];
    learned.fill(&mut two, &kinds(), Some("red"), NOW);
    let Kept::Daily { usual: half, .. } = two[0].needed else {
        panic!("{:?}", two[0].needed);
    };
    assert_eq!(half.percent * 2.0, usual.percent);
}

#[test]
fn a_kind_of_work_the_log_never_saw_is_not_kept_for_after_a_week() {
    let mut rows = Rows::default();
    for at in 0..6 {
        rows.jobs
            .push(job(at as f64 * 1.5 + 0.5, "code", "red-1", 5.0));
    }
    let learned = learn(&rows, NOW);
    let mut seats = [seat("main", "red-1"), seat("other", "blue-1")];
    learned.fill(&mut seats, &kinds(), Some("red"), NOW);
    assert_eq!(seats[1].needed, Kept::Nothing);
}

#[test]
fn the_persons_chat_is_forecast_only_where_a_percent_has_a_known_worth() {
    let mut rows = worked(6);
    for day in 0..6 {
        let began = NOW - day as f64 * DAY - 2.0 * HOUR;
        rows.chat.push(ChatRow {
            began,
            ended: began + 60.0,
            account: "a".into(),
            work: 20.0,
        });
    }
    let learned = learn(&rows, NOW);
    let mut seats = [seat("a", "red-1"), seat("b", "red-1")];
    seats[0].main = true;
    learned.fill(&mut seats, &kinds(), Some("red"), NOW);
    assert!(
        matches!(seats[0].chat, Kept::Daily { usual, .. } if usual.work.is_some_and(|w| w > 0.0)),
        "{:?}",
        seats[0].chat
    );
    assert_eq!(seats[0].week.and_then(|week| week.worth), Some(4.0));
    assert_eq!(seats[1].chat, Kept::Nothing);
}

#[test]
fn the_percent_a_job_takes_comes_from_the_readings_around_it() {
    let mut rows = Rows::default();
    for at in 0..6 {
        let mut one = job(6.0 - f64::from(at), "code", "red-1", 0.0);
        one.work = None;
        rows.readings.push(reading(one.began, 10.0, 20.0));
        rows.readings.push(reading(one.ended, 14.0, 20.5));
        rows.jobs.push(one);
    }
    assert_eq!(cost(&rows, "a"), (4.0, 0.5));
    let mut beside = rows.jobs[0].clone();
    beside.model = "red-2".into();
    rows.jobs.push(beside);
    rows.jobs.truncate(7);
    rows.readings.truncate(10);
    assert_eq!(cost(&rows, "a"), (10.0, 2.0));
}
