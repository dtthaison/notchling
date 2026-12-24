use super::revert::{arm, armed, ready, Revert, Seen};
use super::shadow::DAY;
use super::train::history::{Event, Kind};
use super::train::landed::Ground;
use notchling_engine::sessions::testutil::TempDir;

const NOW: u64 = 10_000_000;

fn job(sha: &str, base: &str, prs: &[u64], at: u64) -> Revert {
    let members: Vec<(u64, String)> = prs.iter().map(|n| (*n, format!("h{n}"))).collect();
    Revert::new("octo/hello", sha, base, &members, at)
}

fn landed(at: u64, sha: &str) -> Event {
    Event {
        at,
        project: "octo/hello".into(),
        kind: Kind::Landed,
        prs: vec![1],
        sha: Some(sha.into()),
        reason: None,
        waited: Vec::new(),
        lines: 0,
        unattended: true,
    }
}

#[test]
fn an_unreadable_revert_doc_is_refused_not_reset() {
    let dir = TempDir::new("revert-unreadable");
    notchling_engine::store::update_doc(dir.root(), super::revert::DOC, |_| {
        Ok(Some("not json".into()))
    })
    .unwrap();
    assert!(ready(dir.root(), "octo/hello").is_err());
    assert!(arm(dir.root(), job("abc", "base", &[1], NOW)).is_err());
    assert!(!armed(
        dir.root(),
        "octo/hello",
        &[landed(NOW - 10, "abc")],
        NOW
    ));
}

#[test]
fn a_revert_job_is_kept_ready_for_a_merge_once() {
    let dir = TempDir::new("revert-ready");
    arm(dir.root(), job("abc", "base", &[1, 2], NOW)).unwrap();
    arm(dir.root(), job("abc", "base", &[1, 2], NOW + 5)).unwrap();
    let kept = ready(dir.root(), "octo/hello").unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].sha, "abc");
    assert_eq!(kept[0].base, "base");
    assert_eq!(kept[0].prs, vec![1, 2]);
    assert!(ready(dir.root(), "octo/other").unwrap().is_empty());
}

#[test]
fn auto_revert_is_armed_while_every_recent_merge_has_its_revert_job() {
    let dir = TempDir::new("revert-armed");
    assert!(armed(dir.root(), "octo/hello", &[], NOW));
    let events = vec![landed(NOW - 10, "abc"), landed(NOW - 20, "def")];
    arm(dir.root(), job("abc", "b", &[1], NOW - 10)).unwrap();
    assert!(!armed(dir.root(), "octo/hello", &events, NOW));
    arm(dir.root(), job("def", "b", &[1], NOW - 20)).unwrap();
    assert!(armed(dir.root(), "octo/hello", &events, NOW));
}

#[test]
fn a_merge_older_than_a_week_without_a_job_does_not_disarm() {
    let dir = TempDir::new("revert-old");
    let events = vec![landed(NOW - 8 * DAY, "old")];
    assert!(armed(dir.root(), "octo/hello", &events, NOW));
}

#[test]
fn a_merge_a_person_approved_needs_no_revert_job() {
    let dir = TempDir::new("revert-person");
    let mut event = landed(NOW - 10, "abc");
    event.unattended = false;
    assert!(armed(dir.root(), "octo/hello", &[event], NOW));
}

#[test]
fn a_record_of_an_older_version_reads_and_names_no_member_to_act_on() {
    let dir = TempDir::new("revert-older");
    notchling_engine::store::update_doc(dir.root(), super::revert::DOC, |_| {
        Ok(Some(
            r#"{"version":1,"ready":[{"project":"octo/hello","sha":"abc","base":"b","prs":[1],"at":5}]}"#
                .into(),
        ))
    })
    .unwrap();
    let kept = ready(dir.root(), "octo/hello").unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].members().is_empty());
}

const TIMEOUT: u64 = 5_400;

#[test]
fn a_landing_holds_the_next_one_up_until_it_is_judged_or_a_timeout_is_over() {
    let fresh = job("abc", "b", &[1], NOW);
    assert!(fresh.holds_up(NOW + TIMEOUT - 1, TIMEOUT));
    assert!(!fresh.holds_up(NOW + TIMEOUT, TIMEOUT));

    let mut failed = fresh.clone();
    failed.watch.once = vec!["rust-test".into()];
    failed.watch.once_at = NOW + 60;
    assert!(failed.holds_up(NOW + 50 * TIMEOUT, TIMEOUT), "one failure");

    for seen in [Seen::Broken, Seen::Reverted, Seen::Green, Seen::Left] {
        let judged = Revert {
            seen,
            ..failed.clone()
        };
        assert!(!judged.undecided());
        assert!(!judged.holds_up(NOW, TIMEOUT));
    }
    let older = Revert {
        heads: Vec::new(),
        ..fresh
    };
    assert!(!older.holds_up(NOW, TIMEOUT));
}

#[test]
fn a_landing_without_a_result_is_given_up_after_four_timeouts() {
    let mut record = job("abc", "b", &[1], NOW);
    assert!(!record.overdue(NOW + 4 * TIMEOUT - 1, TIMEOUT));
    assert!(record.overdue(NOW + 4 * TIMEOUT, TIMEOUT));
    record.watch.once = vec!["rust-test".into()];
    record.watch.once_at = NOW + 3 * TIMEOUT;
    assert!(!record.overdue(NOW + 4 * TIMEOUT, TIMEOUT));
    assert!(record.overdue(NOW + 7 * TIMEOUT, TIMEOUT));
}

#[test]
fn a_check_is_asked_for_again_at_most_five_times() {
    let mut record = job("abc", "b", &[1], NOW);
    record.watch.asks = 4;
    assert!(record.may_ask(NOW, TIMEOUT));
    assert!(!record.may_ask(NOW + 4 * TIMEOUT, TIMEOUT));
    record.watch.asks = 5;
    assert!(!record.may_ask(NOW, TIMEOUT));
}

#[test]
fn a_revert_that_goes_nowhere_is_stuck_unless_somebody_was_told_why() {
    let mut record = job("abc", "b", &[1], NOW);
    record.seen = Seen::Broken;
    record.broken_at = NOW + 60;
    let late = NOW + 60 + 4 * TIMEOUT;
    assert!(!record.stuck(late - 1, TIMEOUT));
    assert!(record.stuck(late, TIMEOUT));
    record.work.asked = vec!["the checks didn't finish in time".into()];
    assert!(!record.stuck(late, TIMEOUT));
    record.work.asked.clear();
    record.work.blocked = Some("it conflicts".into());
    assert!(!record.stuck(late, TIMEOUT));
}

#[test]
fn an_old_landing_is_done_with_once_somebody_was_told() {
    let mut record = job("abc", "b", &[1], NOW);
    let late = NOW + 3 * DAY;
    assert!(!record.wants_work(NOW), "nothing failed");
    record.seen = Seen::Broken;
    assert!(record.wants_work(late));
    record.work.blocked = Some("it gave no result".into());
    assert!(record.wants_work(late), "nobody knows yet");
    record.work.told = true;
    assert!(!record.wants_work(late));
    assert!(record.wants_work(NOW + DAY));
}

#[test]
fn a_landing_is_shown_for_two_days_and_as_long_as_its_revert_is_open() {
    let late = NOW + 3 * DAY;
    let kept = job("abc", "b", &[1], NOW);
    assert!(
        !kept.shown(NOW),
        "nothing watches it without a delivery App"
    );
    let mut watched = kept.on(Ground {
        mark: 7,
        ..Ground::default()
    });
    assert!(watched.shown(NOW + DAY));
    assert!(!watched.shown(late));
    watched.seen = Seen::Broken;
    assert!(watched.shown(late));
    watched.work.blocked = Some("it conflicts".into());
    watched.work.told = true;
    assert!(!watched.shown(late));
}

#[test]
fn a_landing_keeps_what_was_known_before_it() {
    let dir = TempDir::new("revert-ground");
    let ground = Ground {
        mark: 7,
        failed: vec!["guard".into()],
        unsure: vec!["rust-test".into()],
    };
    arm(dir.root(), job("abc", "b", &[1], NOW).on(ground.clone())).unwrap();
    let kept = &ready(dir.root(), "octo/hello").unwrap()[0];
    assert_eq!(kept.ground, ground);
    assert_eq!(kept.watch.mark, 7);
    assert!(kept.undecided());
}

#[test]
fn a_change_to_a_landing_that_is_no_longer_kept_is_an_error() {
    let dir = TempDir::new("revert-change");
    arm(dir.root(), job("abc", "b", &[1], NOW)).unwrap();
    super::revert::change(dir.root(), "octo/hello", "abc", |r| r.work.dropped = true).unwrap();
    assert!(ready(dir.root(), "octo/hello").unwrap()[0].work.dropped);
    assert!(super::revert::change(dir.root(), "octo/hello", "gone", |_| {}).is_err());
}

#[test]
fn the_runner_needs_the_delivery_app_and_phase_3() {
    let mut config = super::config::Config::defaults();
    config.phase = 3;
    assert!(!super::revert::runs(&config));
    config.delivery_app_id = Some("12".into());
    config.delivery_app_key = Some("key".into());
    assert!(super::revert::runs(&config));
    config.phase = 2;
    assert!(!super::revert::runs(&config));
}
