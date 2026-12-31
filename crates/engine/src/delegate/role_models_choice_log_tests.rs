use super::tests::*;
use super::*;
use crate::delegate::addresses::Keys;
use crate::delegate::choice::learn::learn;
use crate::delegate::record::{self, PlanUse};
use crate::delegate::test_support::Rig;

fn cost_after(jobs: &[record::Delegation]) -> f64 {
    let whole = (&Keys::default(), NOW);
    let rows = log::rows_of(jobs, &Default::default(), &[], whole);
    let usual = learn(&rows, NOW).usual_on("code", "opus", ("second", ""));
    usual.mark.session
}

fn read(session: f64, at: f64) -> Option<PlanUse> {
    Some(PlanUse {
        account: "second".into(),
        session: Some(session),
        session_resets_at: Some(NOW + DAY),
        read_at: Some(at),
        ..PlanUse::default()
    })
}

fn six(every: f64, reads: impl Fn(f64) -> [Option<PlanUse>; 2]) -> Vec<record::Delegation> {
    (0..6)
        .map(|turn| {
            let began = NOW - DAY + f64::from(turn) * every;
            let mut one = job(began, "opus", true, record::End::Ok);
            one.account = Some("second".into());
            [one.use_at_start, one.use_at_end] = reads(began);
            one
        })
        .collect()
}

#[test]
fn a_reading_older_than_the_end_of_the_job_teaches_nothing() {
    let cost = |before: f64, after: f64| {
        cost_after(&six(7_200.0, |began| {
            [read(10.0, began - before), read(16.0, began + 60.0 + after)]
        }))
    };
    assert_eq!(cost(300.0, 5.0), 6.0);
    assert_eq!(cost(599.0, 0.0), 6.0);
    assert_eq!(cost(601.0, 5.0), 10.0, "read too long before the start");
    assert_eq!(cost(300.0, -1.0), 10.0, "read before the end");
    let same = |began: f64| [read(10.0, began - 60.0), read(10.0, began - 60.0)];
    assert_eq!(cost_after(&six(7_200.0, same)), 10.0);
}

#[test]
fn the_first_reading_of_the_next_job_closes_the_one_before() {
    let jobs = six(600.0, |began| {
        let used = 10.0 + 6.0 * (began - (NOW - DAY)) / 600.0;
        [read(used, began - 60.0), read(used, began - 60.0)]
    });
    assert_eq!(cost_after(&jobs), 6.0);
    let mut unread = jobs.clone();
    for one in &mut unread {
        one.use_at_end = None;
    }
    assert_eq!(cost_after(&unread), 6.0);
    assert_eq!(cost_after(&jobs[..5]), 10.0, "the last one is still open");
}

#[test]
fn a_job_whose_process_is_gone_does_not_count_as_running() {
    let mut crashed = job(NOW - DAY - 60.0, "opus", true, record::End::Ok);
    (crashed.ended, crashed.outcome) = (None, None);
    crashed.account = Some("second".into());
    let mut jobs = six(7_200.0, |began| {
        [read(10.0, began - 30.0), read(16.0, began + 65.0)]
    });
    assert_eq!(cost_after(&jobs), 6.0);
    jobs.push(crashed);
    assert_eq!(cost_after(&jobs), 10.0, "it runs beside them");
    jobs[6].pid = 0;
    assert_eq!(cost_after(&jobs), 6.0);
}

#[test]
fn the_line_for_a_review_says_so_to_the_claim() {
    let mut seats = three();
    for (tool, account) in &mut seats {
        if *tool != Tool::Claude {
            account.week = Some(95.0);
        }
    }
    let mut rig = rig(seats);
    let line = |rig: &Rig, args: &[&str]| {
        let (_, said) = text(rig, args);
        let claude = said.lines().find(|line| line.starts_with("claude "));
        claude.unwrap_or_default().to_string()
    };
    let asked = ["--for", "review", "--written-by", "codex", "--urgent"];
    let review = line(&rig, &asked);
    assert!(review.ends_with(" --for review --urgent"), "{review}");
    let code = line(&rig, &["--for", "code"]);
    assert!(code.ends_with(" --account auto"), "{code}");
    rig.deps.new_choice = false;
    assert!(!line(&rig, &asked).contains("--for"));
}
