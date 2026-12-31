use super::*;
use crate::bots_verify::tests::{open_range, rig, rig_with, Rig, NOW_MS, PROJECT, REPO};
use crate::bots_verify::turn::tests::{while_two_run, Stopping};
use crate::bots_verify::Place;
use notchling_work::github::watch::DAY_MS;
use notchling_work::github::Error;
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const LIST: &str = "repos/octo/hello/issues?state=open";
const SINCE: &str = "repos/octo/hello/issues?state=all";
const OTHER: &str = r#"{"class":"other","missing":[]}"#;

#[derive(Default)]
struct Told {
    said: Mutex<Vec<String>>,
}

impl WatchNotices for Told {
    fn signed_out(&self, _project: &str, repo: &str) {
        lock(&self.said).push(format!("signed_out {repo}"));
    }
    fn slowed(&self, _project: &str, repo: &str) {
        lock(&self.said).push(format!("slowed {repo}"));
    }
    fn capped(&self, _project: &str, repo: &str) {
        lock(&self.said).push(format!("capped {repo}"));
    }
}

fn issue(number: u64, updated: &str, association: &str) -> Value {
    json!({
        "number": number,
        "state": "open",
        "title": format!("Issue {number} about something"),
        "body": format!("Body {number}"),
        "updated_at": updated,
        "author_association": association,
        "user": {"login": "someone"},
        "labels": [],
    })
}

fn watch(r: &Rig) -> (Arc<GithubWatch>, Arc<Told>) {
    let told = Arc::new(Told::default());
    let w = GithubWatch::new(
        r.ops.store.clone(),
        r.github.clone(),
        r.verifier.clone(),
        told.clone(),
    );
    (w, told)
}

#[test]
fn two_ticks_that_get_not_modified_start_no_run_and_no_model_call() {
    let r = rig("watch-304");
    let (w, _) = watch(&r);
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    let first = w.tick(NOW_MS);
    assert_eq!(first.asked, 1);
    assert!(first.started.is_empty());
    let second = w.tick(NOW_MS + 300_000);
    assert_eq!(second.asked, 1);
    assert_eq!(second.not_modified, 1);
    let third = w.tick(NOW_MS + 600_000);
    assert_eq!(third.not_modified, 1);
    assert!(r.judge.asked().is_empty());
    assert!(r.numbers().is_empty());
    let sent: Vec<String> = r
        .github
        .transport()
        .requests()
        .iter()
        .filter_map(|q| q.etag.as_ref().map(|e| e.as_str().to_string()))
        .collect();
    assert_eq!(sent, ["\"e1\"", "\"e1\""]);
}

fn soon() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(60)
}

#[test]
fn a_poll_now_asks_github_before_the_interval_for_the_named_project_only() {
    let r = rig("watch-now");
    let (w, _) = watch(&r);
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    w.tick(NOW_MS);
    assert_eq!(
        w.poll_now(Some("elsewhere"), &|| NOW_MS + 60_000, soon())
            .asked,
        0
    );
    let early = w.poll_now(Some(PROJECT), &|| NOW_MS + 59_999, soon());
    assert_eq!(early.asked, 0);
    assert_eq!(early.waiting, [REPO]);
    let now = w.poll_now(Some(PROJECT), &|| NOW_MS + 60_000, soon());
    assert_eq!(now.asked, 1);
    assert_eq!(now.not_modified, 1);
    assert_eq!(w.poll_now(None, &|| NOW_MS + 61_000, soon()).asked, 0);
    assert_eq!(w.poll_now(None, &|| NOW_MS + 120_000, soon()).asked, 1);
    assert_eq!(r.github.transport().requests().len(), 3);
    let past = w.poll_now(None, &|| NOW_MS + 600_000, std::time::Instant::now());
    assert_eq!(past.asked, 0);
    assert_eq!(past.waiting, [REPO]);
}

#[test]
fn a_poll_now_waits_out_a_rate_limit_and_a_refusal() {
    let r = rig("watch-now-limited");
    let (w, _) = watch(&r);
    r.github.transport().fail(
        LIST,
        Error::RateLimited(notchling_work::github::rate::Backoff {
            not_before: ((NOW_MS + 3_600_000) / 1000) as u64,
        }),
    );
    w.tick(NOW_MS);
    let slow = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap()).slow_ms;
    for later in [60_000, 600_000, 3_599_000] {
        assert_eq!(w.poll_now(None, &|| NOW_MS + later, soon()).asked, 0);
    }
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert_eq!(state.slow_ms, slow);
    assert_eq!(r.github.transport().requests().len(), 1);
    let r = rig("watch-now-refused");
    let (w, _) = watch(&r);
    r.github.transport().fail(LIST, Error::Forbidden);
    w.tick(NOW_MS);
    assert_eq!(w.poll_now(None, &|| NOW_MS + 120_000, soon()).asked, 0);
    assert_eq!(r.github.transport().requests().len(), 1);
}

#[test]
fn signing_in_again_resumes_a_refused_poll_of_that_organization_at_once() {
    let r = rig("watch-sign-in");
    let (w, _) = watch(&r);
    r.github.transport().fail(LIST, Error::Forbidden);
    w.tick(NOW_MS);
    assert_eq!(w.tick(NOW_MS + 60_000).asked, 0);
    assert_eq!(w.sign_in_again("elsewhere"), 0);
    assert_eq!(
        w.sign_in_again(notchling_engine::organizations::PERSONAL_ID),
        1
    );
    assert_eq!(w.tick(NOW_MS + 60_000).asked, 1);
    let fresh = rig("watch-sign-in-fresh");
    let (w, _) = watch(&fresh);
    fresh.github.transport().ok(LIST, "[]", Some("\"e1\""));
    w.tick(NOW_MS);
    assert_eq!(
        w.sign_in_again(notchling_engine::organizations::PERSONAL_ID),
        0
    );
}

#[test]
fn a_tick_before_the_interval_asks_github_nothing() {
    let r = rig("watch-early");
    let (w, _) = watch(&r);
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    w.tick(NOW_MS);
    assert_eq!(w.tick(NOW_MS + 60_000).asked, 0);
    assert_eq!(r.github.transport().requests().len(), 1);
}

#[test]
fn one_new_issue_starts_one_verifier_run_even_when_two_ticks_see_it() {
    let r = rig("watch-new");
    let (w, _) = watch(&r);
    let list = Value::Array(vec![issue(5, "2026-12-01T10:00:00Z", "MEMBER")]).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.github.transport().ok(SINCE, &list, None);
    r.lists(&[], &[]);
    serve(&r, &issue(5, "2026-12-01T10:00:00Z", "MEMBER"));
    r.say(OTHER);
    let first = w.tick(NOW_MS);
    assert_eq!(first.events, ["issue.new:octo/hello#5"]);
    assert_eq!(first.started, [(REPO.to_string(), 5)]);
    let second = w.tick(NOW_MS + 300_000);
    assert!(second.events.is_empty());
    assert!(second.started.is_empty());
    assert_eq!(r.judge.asked().len(), 1);
    let row = r.stored(5).expect("a verdict");
    assert_eq!(row.trust.as_deref(), Some("collaborator"));
    assert_eq!(row.confidence.as_deref(), Some("low"));
}

#[test]
fn a_fresh_watcher_after_a_restart_does_not_verify_an_issue_twice() {
    let r = rig("watch-restart");
    let list = Value::Array(vec![issue(5, "2026-12-01T10:00:00Z", "MEMBER")]).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.lists(&[], &[]);
    serve(&r, &issue(5, "2026-12-01T10:00:00Z", "MEMBER"));
    r.say(OTHER);
    let (w, _) = watch(&r);
    w.tick(NOW_MS);
    assert_eq!(
        r.stored(5).and_then(|row| row.trust),
        Some("collaborator".into())
    );
    r.github.transport().ok(SINCE, &list, None);
    r.ops
        .store
        .put_watch_state(REPO, "{\"since\":\"2026-12-01T09:00:00Z\"}")
        .expect("reset");
    let (again, _) = watch(&r);
    let tick = again.tick(NOW_MS + 300_000);
    assert_eq!(tick.events.len(), 1);
    assert!(tick.started.is_empty());
    assert_eq!(r.judge.asked().len(), 1);
}

#[test]
fn an_edit_rechecks_only_an_issue_whose_verdict_asked_for_more() {
    let r = rig("watch-edit");
    let (w, _) = watch(&r);
    r.put_verdict(5, "needs_details", NOW_MS - 1);
    r.put_verdict(6, "reproduced", NOW_MS - 1);
    let before = Value::Array(vec![
        issue(5, "2026-12-01T10:00:00Z", "MEMBER"),
        issue(6, "2026-12-01T10:00:00Z", "MEMBER"),
    ])
    .to_string();
    let after = Value::Array(vec![
        issue(5, "2026-12-02T10:00:00Z", "MEMBER"),
        issue(6, "2026-12-02T10:00:00Z", "MEMBER"),
    ])
    .to_string();
    r.github.transport().ok(LIST, &before, None);
    r.github.transport().ok(SINCE, &after, None);
    r.lists(&[], &[]);
    r.say(OTHER);
    let first = w.tick(NOW_MS);
    assert!(first.started.is_empty());
    let second = w.tick(NOW_MS + 300_000);
    assert_eq!(
        second.events,
        [
            "issue.changed:octo/hello#5:2026-12-02T10:00:00Z",
            "issue.changed:octo/hello#6:2026-12-02T10:00:00Z"
        ]
    );
    assert_eq!(second.started, [(REPO.to_string(), 5)]);
}

#[test]
fn the_daily_verdict_cap_holds_new_issues_with_one_notice() {
    let r = rig("watch-cap");
    let (w, told) = watch(&r);
    let mut settings = r.ops.store.verify_settings(PROJECT).expect("settings");
    settings.caps.insert("verdicts".into(), 1);
    r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .expect("save");
    let list = Value::Array(vec![
        issue(5, "2026-12-01T10:00:00Z", "MEMBER"),
        issue(6, "2026-12-01T10:00:01Z", "MEMBER"),
        issue(7, "2026-12-01T10:00:02Z", "MEMBER"),
    ])
    .to_string();
    r.github.transport().ok(LIST, &list, None);
    r.lists(&[], &[]);
    serve(&r, &issue(5, "2026-12-01T10:00:00Z", "MEMBER"));
    r.say(OTHER);
    let tick = w.tick(NOW_MS);
    assert_eq!(tick.started, [(REPO.to_string(), 5)]);
    assert_eq!(*lock(&told.said), ["capped octo/hello"]);
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert_eq!(state.pending.keys().copied().collect::<Vec<_>>(), [5, 6, 7]);
    assert_eq!(state.pending[&5].started_ms, Some(NOW_MS));
    assert_eq!(state.pending[&6].started_ms, None);
    r.github.transport().ok(SINCE, "[]", None);
    let later = w.tick(NOW_MS + 300_000);
    assert!(later.started.is_empty());
    r.put(6, "Issue 6 about something");
    let tomorrow = w.tick(NOW_MS + DAY_MS);
    assert_eq!(tomorrow.started, [(REPO.to_string(), 6)]);
    assert_eq!(r.judge.asked().len(), 2);
}

#[test]
fn a_polled_check_stopped_before_it_starts_keeps_the_days_cap() {
    let r = crate::bots_verify::tests::rig_with("watch-cap-cancel", "maintainer", true);
    let (w, _) = watch(&r);
    let mut settings = r.ops.store.verify_settings(PROJECT).expect("settings");
    settings.caps.insert("verdicts".into(), 1);
    r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .expect("save");
    let list = Value::Array(vec![
        issue(5, "2026-12-01T10:00:00Z", "MEMBER"),
        issue(6, "2026-12-01T10:00:01Z", "MEMBER"),
    ])
    .to_string();
    r.github.transport().ok(LIST, &list, None);
    r.lists(&[], &[]);
    let tick = w.tick(NOW_MS);
    assert_eq!(tick.started, [(REPO.to_string(), 5)]);
    assert_eq!(r.verifier.stop(Some(PROJECT)), 1);
    r.run_jobs();
    assert!(r.judge.asked().is_empty());
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 1);
    r.github.transport().ok(SINCE, "[]", None);
    r.put(5, "Issue 5 about something");
    r.put(6, "Issue 6 about something");
    r.say(OTHER);
    r.say(OTHER);
    let later = w.tick(NOW_MS + 300_000);
    assert!(!later.started.contains(&(REPO.to_string(), 6)));
    r.run_jobs();
    assert!(r.judge.asked().len() <= 1);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 1);
}

#[test]
fn a_run_that_left_no_verdict_is_started_again_after_a_restart() {
    let r = rig("watch-lost-run");
    let list = Value::Array(vec![issue(5, "2026-12-01T10:00:00Z", "MEMBER")]).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.github.transport().ok(SINCE, "[]", None);
    r.lists(&[], &[]);
    r.say(OTHER);
    let mut state = RepoWatch::default();
    let events = state.fresh(REPO, &[], None, 0, 1);
    assert!(events.is_empty());
    state.queue(
        &notchling_work::github::watch::Event {
            kind: EventKind::IssueNew,
            repo: REPO.into(),
            number: 5,
            updated_at: "2026-12-01T10:00:00Z".into(),
        },
        false,
    );
    state.begin(5, NOW_MS - 60_000);
    state.since = Some("2026-12-01T10:00:00Z".into());
    state.next_ms = 0;
    r.ops
        .store
        .put_watch_state(REPO, &state.to_json())
        .expect("state");
    r.put(5, "Issue 5 about something");
    let (w, _) = watch(&r);
    let tick = w.tick(NOW_MS);
    assert_eq!(tick.started, [(REPO.to_string(), 5)]);
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert_eq!(state.pending[&5].started_ms, Some(NOW_MS));
    w.tick(NOW_MS + 300_000);
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert!(state.pending.is_empty());
    assert!(state.known.contains_key(&5));
}

#[test]
fn started_runs_count_against_the_day_and_an_unsettled_run_keeps_its_reserved_recheck() {
    let r = rig("watch-rechecks");
    let (w, _) = watch(&r);
    let mut settings = r.ops.store.verify_settings(PROJECT).expect("settings");
    settings.caps.insert("rechecks".into(), 1);
    r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .expect("save");
    r.put_verdict(5, "needs_details", NOW_MS - 1);
    let edit = |at: &str| Value::Array(vec![issue(5, at, "MEMBER")]).to_string();
    r.github
        .transport()
        .ok(LIST, &edit("2026-12-01T10:00:00Z"), None);
    r.lists(&[], &[]);
    r.say(OTHER);
    w.tick(NOW_MS);
    r.github
        .transport()
        .ok(SINCE, &edit("2026-12-02T10:00:00Z"), None)
        .ok(SINCE, &edit("2026-12-03T10:00:00Z"), None);
    let first = w.tick(NOW_MS + 300_000);
    assert_eq!(first.started, [(REPO.to_string(), 5)]);
    assert_eq!(
        r.ops
            .store
            .quota_used(&verdicts_key(PROJECT), VERDICTS, NOW_MS)
            .unwrap(),
        1
    );
    r.put_verdict(5, "needs_details", NOW_MS + 300_001);
    let second = w.tick(NOW_MS + 3_600_000);
    assert_eq!(second.events.len(), 1);
    assert_eq!(second.started, [(REPO.to_string(), 5)]);
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert!(state.pending[&5].reserved);
    assert_eq!(state.pending[&5].updated_at, "2026-12-03T10:00:00Z");
}

#[test]
fn server_errors_slow_the_repository_with_one_notice_and_a_refusal_waits_an_hour() {
    let r = rig("watch-errors");
    let (w, told) = watch(&r);
    r.github.transport().fail(LIST, Error::Server(502));
    w.tick(NOW_MS);
    assert_eq!(w.tick(NOW_MS + 300_000).asked, 0);
    w.tick(NOW_MS + 600_000);
    assert_eq!(*lock(&told.said), ["slowed octo/hello"]);
    let r = rig("watch-refused");
    let (w, told) = watch(&r);
    r.github.transport().fail(LIST, Error::Forbidden);
    w.tick(NOW_MS);
    assert_eq!(w.tick(NOW_MS + 3_599_999).asked, 0);
    assert_eq!(w.tick(NOW_MS + 3_600_000).asked, 1);
    assert_eq!(*lock(&told.said), ["signed_out octo/hello"]);
    assert!(r.judge.asked().is_empty());
}

#[test]
fn edit_before_settlement_is_a_change() {
    let r = rig("watch-early-edit");
    let (w, _) = watch(&r);
    let first = issue(5, "2026-12-01T10:00:00Z", "MEMBER");
    let mut edited = issue(5, "2026-12-02T10:00:00Z", "MEMBER");
    edited["body"] = serde_json::json!("new steps");
    serve(&r, &first);
    r.github
        .transport()
        .ok(LIST, &Value::Array(vec![first]).to_string(), None)
        .ok(SINCE, &Value::Array(vec![edited]).to_string(), None);
    r.lists(&[], &[]);
    r.say(r#"{"class":"bug","missing":["steps"]}"#);
    w.tick(NOW_MS);
    assert_eq!(r.stored(5).unwrap().outcome, "needs_details");
    r.lists(&[], &[]);
    r.say(OTHER);
    let next = w.tick(NOW_MS + 300_000);
    assert_eq!(
        next.events,
        ["issue.changed:octo/hello#5:2026-12-02T10:00:00Z"]
    );
    assert_eq!(next.started.len(), 1);
}

#[test]
fn interrupted_last_recheck_keeps_its_reservation() {
    let r = rig("watch-reserved");
    let (w, _) = watch(&r);
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("rechecks".into(), 1);
    settings.caps.insert("verdicts".into(), 1);
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    let mut state = RepoWatch::default();
    state.queue(
        &Event {
            kind: EventKind::IssueChanged,
            repo: REPO.into(),
            number: 5,
            updated_at: "2026-12-01T10:00:00Z".into(),
        },
        true,
    );
    state.begin(5, NOW_MS - 1);
    assert!(r
        .ops
        .store
        .save_watch(
            REPO,
            None,
            &state.to_json(),
            Some((&verdicts_key(PROJECT), 1, NOW_MS - 1))
        )
        .unwrap());
    r.github.transport().ok(LIST, "[]", None);
    r.put(5, "Retry");
    r.lists(&[], &[]);
    r.say(OTHER);
    assert_eq!(w.tick(NOW_MS).started.len(), 1);
    let state = RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    assert_eq!(state.rechecks[&5].count, 1);
    assert_eq!(
        r.ops
            .store
            .quota_used(&verdicts_key(PROJECT), VERDICTS, NOW_MS)
            .unwrap(),
        1
    );
}

#[test]
fn an_outsiders_new_issue_is_stored_without_a_model_call() {
    let r = rig("watch-outsider");
    let (w, _told) = watch(&r);
    let list = Value::Array(vec![issue(5, "2026-12-01T10:00:00Z", "NONE")]).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.lists(&[], &[]);
    serve(&r, &issue(5, "2026-12-01T10:00:00Z", "NONE"));
    let first = w.tick(NOW_MS);
    assert_eq!(first.started, [(REPO.to_string(), 5)]);
    assert!(r.judge.asked().is_empty());
    assert_eq!(r.stored(5).expect("a verdict").outcome, "needs_maintainer");
}

#[test]
fn a_comment_by_the_reporter_or_a_collaborator_rechecks_and_a_strangers_does_not() {
    let r = rig("watch-comment");
    let (w, _) = watch(&r);
    let target = r.target();
    let said = [
        (5, "needs_details", "passer-by", "NONE", "Same here."),
        (
            6,
            "needs_details",
            "someone",
            "NONE",
            "Version 2.1, steps attached.",
        ),
        (7, "reproduced", "keeper", "MEMBER", "/notchling verify"),
        (
            8,
            "reproduced",
            "keeper",
            "MEMBER",
            "Please /notchling verify this",
        ),
    ];
    for (n, outcome, author, association, body) in said {
        let found = issue(n, "2026-12-01T10:00:00Z", "MEMBER").to_string();
        r.github
            .transport()
            .ok(&format!("repos/octo/hello/issues/{n}"), &found, None);
        let fetched = r.verifier.fetch(&target, n).expect("issue");
        r.put_verdict(n, outcome, NOW_MS - 1);
        let mut row = r.stored(n).expect("verdict");
        row.issue_hash = issue_hash(&fetched.title_hash, &fetched.body_hash);
        r.ops.store.put_verdict(&row).expect("verdict");
        let comment = json!([{"id": n, "user": {"login": author}, "author_association": association,
            "created_at": "2027-02-01T00:00:00Z", "body": body}]);
        r.github.transport().ok(
            &format!("repos/octo/hello/issues/{n}/comments"),
            &comment.to_string(),
            None,
        );
    }
    let listed = |updated: &str| {
        let rows: Vec<Value> = said.iter().map(|s| issue(s.0, updated, "MEMBER")).collect();
        Value::Array(rows).to_string()
    };
    r.github
        .transport()
        .ok(LIST, &listed("2026-12-01T10:00:00Z"), None);
    r.github
        .transport()
        .ok(SINCE, &listed("2026-12-02T10:00:00Z"), None);
    r.lists(&[], &[]);
    r.say(OTHER);
    assert!(w.tick(NOW_MS).started.is_empty());
    let second = w.tick(NOW_MS + 300_000);
    assert_eq!(
        second.started,
        [(REPO.to_string(), 6), (REPO.to_string(), 7)]
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let shown = |text: &str| {
        r.judge
            .asked()
            .iter()
            .any(|(_, prompt)| prompt.contains(text))
    };
    while !shown("@someone: Version 2.1, steps attached.") && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(shown("@someone: Version 2.1, steps attached."));
    assert!(!shown("Same here."));
}

fn polling_watch(r: &Rig, minutes: Arc<std::sync::atomic::AtomicI64>) -> Arc<GithubWatch> {
    GithubWatch::polling(
        r.ops.store.clone(),
        r.github.clone(),
        r.verifier.clone(),
        Arc::new(Told::default()),
        Arc::new(move || Some(minutes.load(std::sync::atomic::Ordering::SeqCst))),
    )
}

#[test]
fn the_poll_minutes_setting_sets_the_gap_and_a_change_applies_without_a_restart() {
    use std::sync::atomic::{AtomicI64, Ordering};
    let r = rig("watch-minutes");
    let minutes = Arc::new(AtomicI64::new(10));
    let w = polling_watch(&r, minutes.clone());
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    assert_eq!(w.tick(NOW_MS).asked, 1);
    assert_eq!(w.tick(NOW_MS + 5 * 60_000).asked, 0);
    assert_eq!(w.tick(NOW_MS + 9 * 60_000).asked, 0);
    assert_eq!(w.tick(NOW_MS + 10 * 60_000).asked, 1);
    minutes.store(2, Ordering::SeqCst);
    assert_eq!(w.tick(NOW_MS + 11 * 60_000).asked, 0);
    assert_eq!(w.tick(NOW_MS + 20 * 60_000).asked, 1);
    assert_eq!(w.tick(NOW_MS + 22 * 60_000).asked, 1);
}

#[test]
fn a_poll_now_keeps_its_one_minute_gap_below_the_shortest_interval() {
    use std::sync::atomic::AtomicI64;
    let r = rig("watch-minutes-now");
    let w = polling_watch(&r, Arc::new(AtomicI64::new(2)));
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    w.tick(NOW_MS);
    assert_eq!(
        w.poll_now(None, &|| NOW_MS + 59_999, soon()).waiting,
        [REPO]
    );
    assert_eq!(w.poll_now(None, &|| NOW_MS + 60_000, soon()).asked, 1);
}

#[test]
fn a_poll_now_reads_the_clock_again_for_each_repo() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let r = rig("watch-clock");
    let other = format!("{}/other", std::env::temp_dir().display());
    r.ops.install("maintainer", "elsewhere");
    r.ops
        .store
        .set_project_repo(&notchling_work::bots::review_state::ProjectRepo {
            project: "elsewhere".into(),
            repo: "octo/world".into(),
            root: other,
            trusted: vec![],
        })
        .expect("second repo");
    let (w, _) = watch(&r);
    r.github.transport().ok(LIST, "[]", Some("\"e1\""));
    r.github
        .transport()
        .ok("repos/octo/world/issues?state=open", "[]", Some("\"e2\""));
    assert_eq!(w.tick(NOW_MS).asked, 2);
    let calls = AtomicUsize::new(0);
    let clock = || {
        let n = calls.fetch_add(1, Ordering::SeqCst) as i64;
        NOW_MS + 59_999 + n
    };
    let tick = w.poll_now(None, &clock, soon());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(tick.asked, 1);
    assert_eq!(tick.waiting.len(), 1);
}

#[test]
fn checks_left_waiting_by_a_restart_run_two_at_a_time() {
    let r = rig_with("watch-two", "maintainer", true);
    let numbers: Vec<u64> = (1..=17).collect();
    let list: Vec<Value> = numbers
        .iter()
        .map(|n| issue(*n, "2026-12-01T10:00:00Z", "MEMBER"))
        .collect();
    let list = Value::Array(list).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.github.transport().ok(SINCE, "[]", None);
    let mut state = RepoWatch::default();
    state.fresh(REPO, &[], None, 0, 1);
    for number in &numbers {
        let event = notchling_work::github::watch::Event {
            kind: EventKind::IssueNew,
            repo: REPO.into(),
            number: *number,
            updated_at: "2026-12-01T10:00:00Z".into(),
        };
        state.queue(&event, false);
        state.begin(*number, NOW_MS - 60_000);
        r.put(*number, &format!("Issue {number} about something"));
        r.say(OTHER);
    }
    state.next_ms = 0;
    r.ops.store.put_watch_state(REPO, &state.to_json()).unwrap();
    r.lists(&[], &[]);

    let (w, _) = watch(&r);
    assert_eq!(w.tick(NOW_MS).started.len(), 17);
    assert_eq!(lock(&r.jobs).len(), 2);
    r.run_jobs();
    assert_eq!(r.numbers(), numbers);
    assert_eq!(r.judge.asked().len(), 17);
}

fn serve(r: &Rig, found: &Value) {
    let route = format!("repos/octo/hello/issues/{}", found["number"]);
    r.github.transport().ok(&route, &found.to_string(), None);
}

fn kept(r: &Rig) -> RepoWatch {
    RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap())
}

#[test]
fn a_waiting_check_reads_its_issue_again_when_its_turn_comes() {
    let r = rig_with("watch-fresh", "maintainer", true);
    let first = "2026-12-01T10:00:00Z";
    let list = [5, 6, 7].map(|n| issue(n, first, "MEMBER"));
    let transport = r.github.transport();
    transport.ok(LIST, &json!(list).to_string(), None);
    let mut edited = issue(5, "2026-12-01T10:05:00Z", "MEMBER");
    edited["body"] = "Rewritten while it waited".into();
    let mut closed = issue(6, "2026-12-01T10:06:00Z", "MEMBER");
    closed["state"] = "closed".into();
    serve(&r, &edited);
    serve(&r, &closed);
    transport.status("repos/octo/hello/issues/7", 404, &[]);
    transport.ok(SINCE, &json!([edited, closed]).to_string(), None);
    r.lists(&[], &[]);
    r.say(OTHER);
    let (w, _) = watch(&r);
    assert_eq!(w.tick(NOW_MS).started.len(), 3);
    r.run_jobs();
    let asked = r.judge.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].1.contains("Rewritten while it waited"));
    assert_eq!(r.numbers(), [5]);
    for tick in 1..4 {
        let tick = w.tick(NOW_MS + tick * 300_000);
        assert!(tick.started.is_empty(), "{:?}", tick.started);
        r.run_jobs();
    }
    assert_eq!(r.judge.asked().len(), 1);
    assert!(kept(&r).pending.is_empty(), "{:?}", kept(&r).pending);
}

#[test]
fn a_waiting_check_that_github_does_not_answer_or_a_pause_stops_is_kept_for_later() {
    let r = rig_with("watch-later", "maintainer", true);
    let found = issue(5, "2026-12-01T10:00:00Z", "MEMBER");
    let transport = r.github.transport();
    transport.ok(LIST, &json!([found]).to_string(), None);
    transport.ok(SINCE, "[]", None);
    let route = "repos/octo/hello/issues/5";
    transport.fail(route, Error::Unavailable("no network"));
    r.lists(&[], &[]);
    r.say(OTHER);
    let (w, _) = watch(&r);
    let five = [(REPO.to_string(), 5)];
    assert_eq!(w.tick(NOW_MS).started, five);
    r.run_jobs();
    assert!(r.numbers().is_empty());
    serve(&r, &found);
    assert!(r.verifier.read(&r.target(), 5).is_err());
    assert_eq!(w.tick(NOW_MS + 300_000).started, five);
    r.ops.store.set_paused(Some(PROJECT), true).unwrap();
    r.run_jobs();
    assert!(r.judge.asked().is_empty());
    assert!(r.numbers().is_empty());
    r.ops.store.set_paused(Some(PROJECT), false).unwrap();
    assert_eq!(w.tick(NOW_MS + 600_000).started, five);
    r.run_jobs();
    assert_eq!(r.numbers(), [5]);
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 1);
}

#[test]
fn a_watched_check_stopped_while_it_reads_from_github_runs_again_later() {
    for (n, route) in ["repos/octo/hello/issues/5", LIST].into_iter().enumerate() {
        let r = rig_with(&format!("watch-stop-{n}"), "maintainer", true);
        let found = issue(5, "2026-12-01T10:00:00Z", "MEMBER");
        r.github
            .transport()
            .ok(LIST, &json!([found]).to_string(), None)
            .ok(SINCE, "[]", None);
        serve(&r, &found);
        r.lists(&[], &[]);
        r.say(OTHER);
        let stopping = Stopping::new(&r);
        let w = GithubWatch::new(
            r.ops.store.clone(),
            r.github.clone(),
            stopping.verifier.clone(),
            Arc::new(Told::default()),
        );
        let five = [(REPO.to_string(), 5)];
        assert_eq!(w.tick(NOW_MS).started, five);
        stopping.run_and_stop_at(&r, route);
        assert!(r.numbers().is_empty(), "{route}");
        assert_eq!(w.tick(NOW_MS + 300_000).started, five, "{route}");
        r.run_jobs();
        assert_eq!(r.numbers(), [5]);
        assert_eq!(r.judge.asked().len(), 1);
        let who = crate::github_watch::verdicts_key(PROJECT);
        assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 1);
    }
}

#[test]
fn a_watched_check_a_person_moved_up_says_that_github_failed_and_runs_later() {
    let r = rig_with("watch-asked-fail", "maintainer", true);
    open_range(&r, &[10, 11, 12, 13]);
    let (verifier, target, github) = (r.verifier.clone(), r.target(), r.github.clone());
    while_two_run(&r, move || {
        assert_eq!(verifier.start(&target, 13), Ok(Place::Queued));
        let gone = Error::Unavailable("no network");
        github.transport().fail("repos/octo/hello/issues/13", gone);
        assert!(verifier.read(&target, 13).is_ok());
    });
    let row = r.stored(13).expect("a row that says why");
    assert_eq!(row.outcome, "failed");
    assert_eq!(row.detail, "github");
    r.put(13, "Distinct issue 13");
    assert!(r.verifier.read(&r.target(), 13).is_err());
    let (w, _) = watch(&r);
    assert_eq!(w.tick(NOW_MS).started, [(REPO.to_string(), 13)]);
    r.run_jobs();
    assert_eq!(r.stored(13).unwrap().outcome, "other");
}

#[test]
fn a_waiting_recheck_reads_the_comments_made_while_it_waited() {
    let r = rig_with("watch-comments", "maintainer", true);
    let found = issue(6, "2026-12-01T10:00:00Z", "MEMBER");
    let later = issue(6, "2026-12-02T10:00:00Z", "MEMBER");
    let transport = r.github.transport();
    serve(&r, &found);
    transport.ok(LIST, &json!([found]).to_string(), None);
    transport.ok(SINCE, &json!([later]).to_string(), None);
    r.lists(&[], &[]);
    r.say(OTHER);
    let (w, _) = watch(&r);
    let fetched = r.verifier.fetch(&r.target(), 6).unwrap();
    r.put_verdict(6, "needs_details", NOW_MS - 1);
    let mut row = r.stored(6).unwrap();
    row.issue_hash = issue_hash(&fetched.title_hash, &fetched.body_hash);
    r.ops.store.put_verdict(&row).unwrap();
    let comment = |id: u64, body: &str| {
        json!({"id": id, "user": {"login": "someone"}, "author_association": "NONE",
            "created_at": "2027-02-01T00:00:00Z", "body": body})
    };
    let route = "repos/octo/hello/issues/6/comments";
    let one = comment(1, "Version 2.1.");
    transport.ok(route, &json!([one]).to_string(), None);
    assert!(w.tick(NOW_MS).started.is_empty());
    assert_eq!(w.tick(NOW_MS + 300_000).started, [(REPO.to_string(), 6)]);
    let two = comment(2, "It needs dark mode.");
    transport.ok(route, &json!([one, two]).to_string(), None);
    assert_eq!(
        r.github.issue_comments(&r.target().repo, 6).unwrap().len(),
        1
    );
    r.run_jobs();
    let asked = r.judge.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].1.contains("@someone: Version 2.1."));
    assert!(asked[0].1.contains("@someone: It needs dark mode."));
}

#[test]
fn a_restart_repeats_no_check_that_is_done_for_an_unchanged_issue() {
    let r = rig("watch-restart-done");
    let list = [5, 6].map(|n| issue(n, "2026-12-01T10:00:00Z", "MEMBER"));
    list.iter().for_each(|found| serve(&r, found));
    let list = Value::Array(list.to_vec()).to_string();
    let state = |r: &Rig| RepoWatch::from_json(&r.ops.store.watch_state(REPO).unwrap().unwrap());
    r.github.transport().ok(LIST, &list, None);
    r.github.transport().ok(SINCE, &list, None);
    r.lists(&[], &[]);
    r.say(OTHER);
    r.say(OTHER);
    let (before, _) = watch(&r);
    assert_eq!(before.tick(NOW_MS).started.len(), 2);
    assert_eq!(r.numbers(), [5, 6]);
    assert_eq!(r.judge.asked().len(), 2);
    assert!(state(&r).pending[&5].started_ms.is_some());
    drop(before);

    let verifier = r.with_reproducer(r.repro.clone());
    let after = GithubWatch::new(
        r.ops.store.clone(),
        r.github.clone(),
        verifier,
        Arc::new(Told::default()),
    );
    for tick in 1..4 {
        let tick = after.tick(NOW_MS + tick * 300_000);
        assert!(tick.started.is_empty(), "{:?}", tick.started);
    }
    assert_eq!(r.judge.asked().len(), 2);
    assert!(state(&r).pending.is_empty());
}

#[test]
fn a_new_issue_no_account_has_room_for_waits_and_is_judged_later() {
    use crate::bots_review_ports::ReviewError;
    let r = rig("watch-no-room");
    let (w, _) = watch(&r);
    let found = issue(5, "2026-12-01T10:00:00Z", "MEMBER");
    serve(&r, &found);
    let list = Value::Array(vec![found]).to_string();
    r.github.transport().ok(LIST, &list, None);
    r.github.transport().ok(SINCE, &list, None);
    r.lists(&[], &[]);
    r.judge.reply(Err(ReviewError::Limit { resets_at: 9 }));
    assert_eq!(w.tick(NOW_MS).started.len(), 1);
    assert!(r.stored(5).is_none(), "nothing was judged");
    r.say(OTHER);
    let again = w.tick(NOW_MS + 300_000);
    assert_eq!(again.started, [(REPO.to_string(), 5)]);
    assert_eq!(r.stored(5).expect("a verdict").outcome, "other");
    let who = verdicts_key(PROJECT);
    let used = r.ops.store.quota_used(&who, VERDICTS, NOW_MS).unwrap();
    assert_eq!(used, 1, "the second try is not counted again");
}
