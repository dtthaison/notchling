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
    }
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
    assert_eq!(usual.work.map(f64::round), Some(12.0));
    assert!(busy.work >= usual.work);
    let mut two = [seat("other", "blue-1"), seat("more", "blue-1")];
    learned.fill(&mut two, &kinds(), Some("red"), NOW);
    let Kept::Daily { usual: half, .. } = two[0].needed else {
        panic!("{:?}", two[0].needed);
    };
    assert_eq!(half.work.map(|w| w * 2.0), usual.work);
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
    let usual = learn(&rows, NOW).usual("code", "red-1");
    assert_eq!((usual.mark.session, usual.mark.week), (4.0, 0.5));
    let mut beside = rows.jobs[0].clone();
    beside.model = "red-2".into();
    rows.jobs.push(beside);
    rows.jobs.truncate(7);
    rows.readings.truncate(10);
    let usual = learn(&rows, NOW).usual("code", "red-1");
    assert_eq!(usual, plain_usual("red-1"));
}
