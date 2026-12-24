use super::history::{
    ejected, held, landed, load, note_ready, resumed, summary, Event, Kind, DAY, KEEP,
};
use notchling_engine::sessions::testutil::TempDir;

const NOW: u64 = 100 * DAY;

#[test]
fn a_landed_batch_keeps_the_time_each_pull_request_waited() {
    let tmp = TempDir::new("train-history-landed");
    let data = tmp.path("data");
    note_ready(&data, "octo/hello", &[(7, NOW - 600), (8, NOW - 120)]).expect("ready");
    let event = landed(&data, "octo/hello", NOW, &[7, 8], "abc1234", 0, false).expect("landed");
    assert_eq!(event.waited, vec![600, 120]);
    assert_eq!(event.kind, Kind::Landed);
    let all = load(&data, None).expect("load");
    assert_eq!(all, vec![event]);
}

#[test]
fn a_pull_request_that_landed_is_not_counted_twice() {
    let tmp = TempDir::new("train-history-once");
    let data = tmp.path("data");
    note_ready(&data, "octo/hello", &[(7, NOW - 60)]).expect("ready");
    landed(&data, "octo/hello", NOW, &[7], "aaa", 0, false).expect("first");
    let second = landed(&data, "octo/hello", NOW + 10, &[7], "bbb", 0, false).expect("second");
    assert!(second.waited.is_empty());
}

#[test]
fn a_landing_noted_again_after_a_restart_is_kept_once() {
    let tmp = TempDir::new("train-history-again");
    let data = tmp.path("data");
    note_ready(&data, "octo/hello", &[(7, NOW - 60)]).expect("ready");
    let first = landed(&data, "octo/hello", NOW, &[7], "aaa", 3, true).expect("first");
    let again = landed(&data, "octo/hello", NOW + 60, &[7], "aaa", 0, false).expect("again");
    assert_eq!(again, first);
    let other = landed(&data, "octo/other", NOW, &[7], "aaa", 0, false).expect("other");
    assert_eq!(load(&data, None).expect("load"), vec![first, other]);
}

#[test]
fn a_repeated_ready_note_writes_nothing_new() {
    let tmp = TempDir::new("train-history-same");
    let data = tmp.path("data");
    note_ready(&data, "octo/hello", &[(7, NOW)]).expect("one");
    note_ready(&data, "octo/hello", &[(7, NOW)]).expect("two");
    note_ready(&data, "octo/hello", &[]).expect("none");
    assert!(load(&data, None).expect("load").is_empty());
}

#[test]
fn an_ejected_pull_request_waits_afresh_when_it_comes_back() {
    let tmp = TempDir::new("train-history-eject");
    let data = tmp.path("data");
    note_ready(&data, "octo/hello", &[(7, NOW - 900)]).expect("ready");
    ejected(&data, "octo/hello", NOW, 7, "abc", "failed unit twice").expect("ejected");
    let back = landed(&data, "octo/hello", NOW + 5, &[7], "ccc", 0, false).expect("landed");
    assert!(back.waited.is_empty());
    let events = load(&data, None).expect("load");
    assert_eq!(events[0].kind, Kind::Ejected);
    assert_eq!(events[0].sha.as_deref(), Some("abc"));
    assert_eq!(events[0].reason.as_deref(), Some("failed unit twice"));
}

#[test]
fn holds_and_resumes_are_kept_with_their_reason_cut() {
    let tmp = TempDir::new("train-history-hold");
    let data = tmp.path("data");
    let long = "x".repeat(900);
    held(&data, "octo/hello", NOW, Vec::new(), &long).expect("held");
    resumed(&data, "octo/hello", NOW + 1, Vec::new()).expect("resumed");
    let events = load(&data, None).expect("load");
    assert_eq!(events[0].kind, Kind::Held);
    assert_eq!(
        events[0].reason.as_ref().map(|r| r.chars().count()),
        Some(300)
    );
    assert_eq!(events[1].kind, Kind::Resumed);
    assert_eq!(events[1].reason, None);
}

#[test]
fn the_log_is_bounded_and_keeps_the_newest() {
    let tmp = TempDir::new("train-history-bound");
    let data = tmp.path("data");
    for n in 0..(KEEP as u64 + 25) {
        ejected(&data, "octo/hello", NOW + n, n + 1, "abc", "no").expect("ejected");
    }
    let events = load(&data, None).expect("load");
    assert_eq!(events.len(), KEEP);
    assert_eq!(events[0].prs, vec![26]);
}

#[test]
fn projects_are_read_apart() {
    let tmp = TempDir::new("train-history-apart");
    let data = tmp.path("data");
    ejected(&data, "octo/one", NOW, 1, "abc", "a").expect("one");
    ejected(&data, "octo/two", NOW, 2, "def", "b").expect("two");
    let two = load(&data, Some("octo/two")).expect("load");
    assert_eq!(two.len(), 1);
    assert_eq!(two[0].prs, vec![2]);
}

fn landed_at(at: u64, prs: &[u64], waited: &[u64]) -> Event {
    Event {
        at,
        project: "octo/hello".into(),
        kind: Kind::Landed,
        prs: prs.to_vec(),
        sha: Some("abc".into()),
        reason: None,
        waited: waited.to_vec(),
        lines: 0,
        unattended: false,
    }
}

#[test]
fn the_summary_counts_a_week_and_a_month_and_takes_the_median_wait() {
    let ejected = Event {
        kind: Kind::Ejected,
        prs: vec![9],
        ..landed_at(NOW - DAY, &[], &[])
    };
    let held = Event {
        kind: Kind::Held,
        prs: Vec::new(),
        ..landed_at(NOW - 20 * DAY, &[], &[])
    };
    let events = vec![
        landed_at(NOW - 40 * DAY, &[1], &[999]),
        landed_at(NOW - 20 * DAY, &[2, 3], &[100, 300]),
        landed_at(NOW - 2 * DAY, &[4], &[200]),
        ejected,
        held,
    ];
    let got = summary(&events, NOW);
    assert_eq!((got.last7.batches, got.last7.prs), (1, 1));
    assert_eq!((got.last30.batches, got.last30.prs), (2, 3));
    assert_eq!((got.last7.ejected, got.last30.ejected), (1, 1));
    assert_eq!((got.last7.held, got.last30.held), (0, 1));
    assert_eq!(got.median_wait_seconds, Some(200));
}

#[test]
fn an_empty_log_has_no_median() {
    let got = summary(&[], NOW);
    assert_eq!(got.median_wait_seconds, None);
    assert_eq!(got.last30.prs, 0);
}

#[test]
fn an_even_count_takes_the_middle_pair() {
    let events = vec![landed_at(NOW - DAY, &[1, 2], &[100, 301])];
    assert_eq!(summary(&events, NOW).median_wait_seconds, Some(200));
}

#[test]
fn a_landing_keeps_its_changed_lines() {
    let tmp = TempDir::new("train-history-lines");
    let data = tmp.path("data");
    let event = landed(&data, "octo/hello", NOW, &[7], "abc", 120, true).expect("landed");
    assert_eq!(event.lines, 120);
    assert!(event.unattended);
    assert_eq!(load(&data, None).expect("load"), vec![event]);
}
