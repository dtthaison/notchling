use super::fake::FakeGitHub;
use super::model::Issue;
use super::rate::Backoff;
use super::types::{Error, Etag, Repo, Untrusted};
use super::watch::*;
use super::GitHub;

fn issue(number: u64, state: &str, updated_at: &str) -> Issue {
    Issue {
        number,
        is_pull_request: false,
        state: state.into(),
        author: "a".into(),
        association: "NONE".into(),
        labels: Vec::new(),
        updated_at: updated_at.into(),
        title_hash: "t".into(),
        body_hash: "b".into(),
        title: Untrusted::new("t".into()),
        body: Untrusted::new("b".into()),
    }
}

const EVERY: i64 = 300_000;

#[test]
fn the_interval_is_five_minutes_and_stays_between_two_and_sixty() {
    assert_eq!(every_ms(None), 5 * MINUTE_MS);
    assert_eq!(every_ms(Some(1)), 2 * MINUTE_MS);
    assert_eq!(every_ms(Some(90)), 60 * MINUTE_MS);
    assert_eq!(every_ms(Some(10)), 10 * MINUTE_MS);
}

#[test]
fn a_new_issue_is_one_event_even_when_two_ticks_see_it() {
    let mut watch = RepoWatch::default();
    let list = vec![issue(7, "open", "2026-12-01T10:00:00Z")];
    let first = watch.fresh("o/r", &list, None, 0, EVERY);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].kind, EventKind::IssueNew);
    assert_eq!(first[0].key(), "issue.new:o/r#7");
    watch.queue(&first[0], false);
    let second = watch.fresh("o/r", &list, None, EVERY, EVERY);
    assert!(second.is_empty());
    assert_eq!(watch.since.as_deref(), Some("2026-12-01T10:00:00Z"));
}

#[test]
fn an_edit_is_a_changed_event_keyed_by_its_time_and_a_close_forgets_the_issue() {
    let mut watch = RepoWatch::default();
    let first = watch.fresh(
        "o/r",
        &[issue(7, "open", "2026-12-01T10:00:00Z")],
        None,
        0,
        EVERY,
    );
    watch.skip(&first[0]);
    let changed = watch.fresh(
        "o/r",
        &[issue(7, "open", "2026-12-01T11:00:00Z")],
        None,
        1,
        EVERY,
    );
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].kind, EventKind::IssueChanged);
    assert_eq!(changed[0].key(), "issue.changed:o/r#7:2026-12-01T11:00:00Z");
    let closed = watch.fresh(
        "o/r",
        &[issue(7, "closed", "2026-12-01T12:00:00Z")],
        None,
        2,
        EVERY,
    );
    assert!(closed.is_empty());
    assert!(watch.known.is_empty());
    assert!(watch.pending.is_empty());
    assert_eq!(watch.since.as_deref(), Some("2026-12-01T12:00:00Z"));
}

#[test]
fn pull_requests_in_the_issue_list_make_no_event() {
    let mut watch = RepoWatch::default();
    let mut pull = issue(9, "open", "2026-12-01T10:00:00Z");
    pull.is_pull_request = true;
    assert!(watch.fresh("o/r", &[pull], None, 0, EVERY).is_empty());
}

#[test]
fn a_not_modified_tick_waits_one_interval_and_keeps_its_state() {
    let mut watch = RepoWatch::default();
    watch.fresh(
        "o/r",
        &[issue(1, "open", "x")],
        Etag::new("\"e1\""),
        0,
        EVERY,
    );
    let before = watch.clone();
    watch.not_modified(EVERY, EVERY);
    assert_eq!(watch.next_ms, 2 * EVERY);
    assert_eq!(watch.known, before.known);
    assert_eq!(watch.etag, before.etag);
    assert!(!watch.due(2 * EVERY - 1));
    assert!(watch.due(2 * EVERY));
}

#[test]
fn server_errors_double_the_interval_up_to_an_hour_with_one_notice_a_day() {
    let mut watch = RepoWatch::default();
    assert_eq!(
        watch.failed(&Error::Server(502), 0, EVERY),
        Failure::Backoff { notice: true }
    );
    assert_eq!(watch.next_ms, 2 * EVERY);
    assert_eq!(
        watch.failed(&Error::Server(502), 1, EVERY),
        Failure::Backoff { notice: false }
    );
    assert_eq!(watch.next_ms, 1 + 4 * EVERY);
    for _ in 0..10 {
        watch.failed(&Error::Server(500), 2, EVERY);
    }
    assert_eq!(watch.slow_ms, MAX_MINUTES * MINUTE_MS);
    assert_eq!(
        watch.failed(&Error::Server(500), DAY_MS, EVERY),
        Failure::Backoff { notice: true }
    );
    watch.not_modified(DAY_MS + 1, EVERY);
    assert_eq!(watch.slow_ms, 0);
}

#[test]
fn a_rate_limit_waits_at_least_until_its_reset() {
    let mut watch = RepoWatch::default();
    let reset = Backoff { not_before: 10_000 };
    watch.failed(&Error::RateLimited(reset), 1_000_000, EVERY);
    assert_eq!(watch.next_ms, 10_000_000);
}

#[test]
fn a_refused_sign_in_is_asked_again_after_an_hour_and_a_good_answer_signs_it_in() {
    let mut watch = RepoWatch::default();
    assert_eq!(
        watch.failed(&Error::Forbidden, 0, EVERY),
        Failure::SignedOut { notice: true }
    );
    assert!(watch.signed_out);
    assert!(!watch.due(SIGNED_OUT_RETRY_MS - 1));
    assert!(watch.due(SIGNED_OUT_RETRY_MS));
    let mut answered = watch.clone();
    answered.not_modified(SIGNED_OUT_RETRY_MS, EVERY);
    assert!(!answered.signed_out);
    let mut listed = watch.clone();
    listed.fresh("o/r", &[], None, SIGNED_OUT_RETRY_MS, EVERY);
    assert!(!listed.signed_out);
    assert_eq!(
        watch.failed(&Error::Forbidden, 1, EVERY),
        Failure::SignedOut { notice: false }
    );
    watch.sign_in_again();
    assert!(watch.due(0));
    assert_eq!(watch.failed(&Error::NotFound, 0, EVERY), Failure::Skipped);
}

#[test]
fn the_state_round_trips_through_json_and_bad_json_starts_empty() {
    let mut watch = RepoWatch::default();
    watch.fresh(
        "o/r",
        &[issue(3, "open", "2026-12-01T10:00:00Z")],
        Etag::new("\"e\""),
        5,
        EVERY,
    );
    assert_eq!(RepoWatch::from_json(&watch.to_json()), watch);
    assert_eq!(RepoWatch::from_json("nope"), RepoWatch::default());
}

#[test]
fn the_first_list_asks_for_open_issues_then_for_all_since_the_last_change() {
    let gh = FakeGitHub::fake();
    let repo = Repo::parse("o/r").unwrap();
    gh.transport().ok("repos/o/r/issues", "[]", Some("\"e1\""));
    let page = gh.issues_since(&repo, None, None).unwrap();
    assert_eq!(page.etag().map(Etag::as_str), Some("\"e1\""));
    let again = gh
        .issues_since(&repo, None, Etag::new("\"e1\"").as_ref())
        .unwrap();
    assert!(again.is_not_modified());
    gh.issues_since(&repo, Some("2026-12-01T10:00:00Z"), None)
        .unwrap();
    let keys: Vec<String> = gh.transport().requests().iter().map(|r| r.key()).collect();
    assert!(keys[0].contains("state=open"), "{}", keys[0]);
    assert!(keys[2].contains("state=all"), "{}", keys[2]);
    assert!(keys[2].contains("since=2026-12-01T10"), "{}", keys[2]);
    assert!(gh.issues_since(&repo, Some("x&y=1"), None).is_err());
}

#[test]
fn an_issue_is_known_only_after_a_verdict_or_a_skip() {
    let mut watch = RepoWatch::default();
    let list = vec![
        issue(7, "open", "2026-12-01T10:00:00Z"),
        issue(8, "open", "2026-12-01T10:00:01Z"),
    ];
    let events = watch.fresh("o/r", &list, None, 0, EVERY);
    watch.queue(&events[0], false);
    watch.skip(&events[1]);
    assert!(watch.known.contains_key(&8));
    assert!(!watch.known.contains_key(&7));
    let again = RepoWatch::from_json(&watch.to_json());
    assert_eq!(again.pending[&7].updated_at, "2026-12-01T10:00:00Z");
    watch.begin(7, 5);
    assert_eq!(watch.pending[&7].started_ms, Some(5));
    watch.settle(7);
    assert!(watch.pending.is_empty());
    assert_eq!(watch.known[&7], "2026-12-01T10:00:00Z");
}

#[test]
fn rechecks_are_counted_spaced_and_capped() {
    let mut watch = RepoWatch::default();
    let event = Event {
        kind: EventKind::IssueChanged,
        repo: "o/r".into(),
        number: 7,
        updated_at: "t1".into(),
    };
    assert_eq!(watch.recheck_room(7, 2, 0), RecheckRoom::Go);
    watch.queue(&event, true);
    watch.begin(7, 0);
    assert_eq!(
        watch.recheck_room(7, 2, RECHECK_GAP_MS - 1),
        RecheckRoom::Wait
    );
    assert_eq!(watch.recheck_room(7, 2, RECHECK_GAP_MS), RecheckRoom::Go);
    watch.queue(&event, true);
    watch.begin(7, RECHECK_GAP_MS);
    assert_eq!(
        watch.recheck_room(7, 2, 10 * RECHECK_GAP_MS),
        RecheckRoom::Spent
    );
    assert_eq!(watch.recheck_room(9, 0, 0), RecheckRoom::Spent);
}

#[test]
fn overflow_never_evicts_a_pending_claim() {
    let mut watch = RepoWatch::default();
    for n in 1..=KNOWN_MAX as u64 + 1 {
        watch.queue(
            &Event {
                kind: EventKind::IssueNew,
                repo: "o/r".into(),
                number: n,
                updated_at: "a".into(),
            },
            false,
        );
    }
    watch.fresh("o/r", &[], None, 0, EVERY);
    assert_eq!(watch.pending.len(), KNOWN_MAX + 1);
}

#[test]
fn a_first_page_of_only_pull_requests_still_moves_the_cursor() {
    let mut watch = RepoWatch::default();
    let mut pull = issue(9, "open", "2026-12-01T10:00:00Z");
    pull.is_pull_request = true;
    assert!(watch.fresh("o/r", &[pull], None, 0, EVERY).is_empty());
    assert_eq!(watch.since.as_deref(), Some("2026-12-01T10:00:00Z"));
}

#[test]
fn a_full_page_asks_for_the_next_one_at_once_while_the_cursor_moves() {
    let mut watch = RepoWatch::default();
    let page: Vec<Issue> = (1..=PAGE as u64)
        .map(|n| issue(n, "open", &format!("2026-12-01T10:00:00Z{n:03}")))
        .collect();
    watch.fresh("o/r", &page, None, 1_000, EVERY);
    assert_eq!(watch.next_ms, 1_000);
    watch.fresh("o/r", &page, None, 2_000, EVERY);
    assert_eq!(watch.next_ms, 2_000 + EVERY);
    let mut short = RepoWatch::default();
    short.fresh("o/r", &page[..3], None, 1_000, EVERY);
    assert_eq!(short.next_ms, 1_000 + EVERY);
}

#[test]
fn a_reserved_recheck_survives_a_timestamp_only_update() {
    let mut watch = RepoWatch::default();
    let first = watch.fresh("o/r", &[issue(4, "open", "a")], None, 0, EVERY);
    watch.queue(&first[0], true);
    let held = watch.pending.get_mut(&4).unwrap();
    held.reserved = true;
    held.revision = "r1".into();
    let again = watch.fresh("o/r", &[issue(4, "open", "b")], None, 1, EVERY);
    assert!(watch.holds(&again[0], "r1"));
    let kept = &watch.pending[&4];
    assert!(kept.reserved && kept.recheck);
    assert_eq!(kept.updated_at, "b");
    assert!(!watch.holds(&again[0], "r2"));
}

#[test]
fn a_forced_poll_waits_a_minute_after_the_last_poll_even_when_the_interval_grew() {
    let mut watch = RepoWatch::default();
    watch.not_modified(0, 5 * MINUTE_MS);
    let longer = 60 * MINUTE_MS;
    assert!(!watch.may_poll_now(30_000, longer));
    assert!(!watch.may_poll_now(POLL_NOW_GAP_MS - 1, longer));
    assert!(watch.may_poll_now(POLL_NOW_GAP_MS, longer));
}

#[test]
fn a_forced_poll_waits_a_minute_after_the_last_poll_even_when_the_interval_shrank() {
    let mut watch = RepoWatch::default();
    watch.not_modified(0, 60 * MINUTE_MS);
    let shorter = 2 * MINUTE_MS;
    assert!(!watch.may_poll_now(POLL_NOW_GAP_MS - 1, shorter));
    assert!(watch.may_poll_now(POLL_NOW_GAP_MS, shorter));
}

#[test]
fn a_saved_watch_without_the_last_poll_time_falls_back_to_the_interval() {
    let mut watch = RepoWatch::from_json(r#"{"nextMs":300000}"#);
    assert_eq!(watch.last_poll_ms, None);
    assert!(!watch.may_poll_now(POLL_NOW_GAP_MS - 1, EVERY));
    assert!(watch.may_poll_now(POLL_NOW_GAP_MS, EVERY));
    watch.fresh("o/r", &[], None, 10, EVERY);
    assert_eq!(watch.last_poll_ms, Some(10));
    assert_eq!(RepoWatch::from_json(&watch.to_json()), watch);
}
