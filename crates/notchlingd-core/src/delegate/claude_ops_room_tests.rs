use super::*;

const LIMIT: &str = "Claude AI usage limit reached|1800086400";

fn finish_with(s: &Setup, job: &str, error: &str, now: f64) {
    s.ops
        .done(
            &json!({"job": job, "ok": false, "error": error}),
            Some(CLI),
            now,
        )
        .unwrap();
}

fn limited(tag: &str) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], &["a", "b"]);
    let first = s.account(json!({}), T0);
    assert_eq!(first["id"], "b");
    finish_with(&s, first["job"].as_str().unwrap(), LIMIT, T0 + 5.0);
    s
}

#[test]
fn a_limit_error_is_stored_and_the_next_pick_goes_to_another_account() {
    let s = limited("limit-hit");
    let hits = s.ops.quota.hits(T0 + 6.0);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].account, "b");
    assert_eq!(hits[0].quota.out.pool, "Claude Code");
    assert!(hits[0].quota.out.resets_at.unwrap() > T0);
    let stored = DelegateQuota::open(&s.dir, Tool::Claude);
    assert_eq!(stored.hits(T0 + 6.0).len(), 1);
    let again = s.account(json!({}), T0 + 10.0);
    assert_eq!(again["id"], "a");
}

#[test]
fn an_error_without_a_limit_stores_nothing() {
    let s = setup("no-limit", vec![lane("a"), lane("b")], &["a", "b"]);
    let job = s.job(json!({}), T0);
    finish_with(&s, &job, "The job did not run.", T0 + 5.0);
    assert!(s.ops.quota.hits(T0 + 6.0).is_empty());
}

#[test]
fn every_account_out_refuses_with_limit_reached() {
    let s = limited("all-out");
    let second = s.account(json!({}), T0 + 10.0);
    assert_eq!(second["id"], "a");
    finish_with(&s, second["job"].as_str().unwrap(), LIMIT, T0 + 15.0);
    let reply = s.account(json!({}), T0 + 20.0);
    assert_eq!(reply["refused"]["code"], "limit_reached");
    let message = reply["refused"]["message"].as_str().unwrap();
    assert!(message.contains("at its limit"), "{message}");
}

#[test]
fn a_named_account_that_is_out_still_runs() {
    let s = limited("named-out");
    let reply = s.account(json!({"account": "b"}), T0 + 10.0);
    assert_eq!(reply["id"], "b");
}

#[test]
fn a_later_usage_reading_with_room_clears_the_hit() {
    let s = limited("cleared");
    assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a");
    *s.fake.fetched.lock().unwrap() = T0 + 100.0;
    let reply = s.account(json!({}), T0 + 110.0);
    assert_eq!(reply["id"], "b");
    assert!(s.ops.quota.hits(T0 + 111.0).is_empty());
}

#[path = "claude_late_tests.rs"]
mod late;

const AFTER_RESET: f64 = 1_800_007_200.0;

fn paused_b(tag: &str, enabled: &[&str]) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], enabled);
    *s.fake.session_of_b.lock().unwrap() = 100.0;
    s.fake.paused.lock().unwrap().push("b");
    s
}

#[test]
fn a_paused_account_is_picked_again_once_its_full_window_has_reset() {
    let s = paused_b("paused-reset", &["a", "b"]);
    let row = s
        .ops
        .pool(AFTER_RESET)
        .into_iter()
        .find(|row| row.id == "b")
        .unwrap();
    assert_eq!((row.session, row.week), (Some(0.0), Some(0.0)));
    assert_eq!(row.resets_at, None);
    assert!(!row.signed_out);
    assert_eq!(s.account(json!({}), AFTER_RESET)["id"], "b");
}

#[test]
fn a_paused_account_keeps_a_window_that_has_not_reset() {
    let s = paused_b("paused-full", &["a", "b"]);
    assert_eq!(s.account(json!({}), T0 + 100.0)["id"], "a");
}

#[test]
fn an_account_that_is_being_read_keeps_its_reading_as_it_is() {
    let s = paused_b("read-full", &["a", "b"]);
    s.fake.paused.lock().unwrap().clear();
    assert_eq!(s.account(json!({}), AFTER_RESET)["id"], "a");
}

#[test]
fn a_paused_account_with_no_reading_is_picked_after_those_with_known_room() {
    let mut fake = Fake::new(vec![lane("a"), lane("b")]);
    fake.active = "c";
    fake.unread_b.store(true, Ordering::SeqCst);
    fake.paused.lock().unwrap().push("b");
    let pick = |enabled: &[&str]| picked(choose(&fake, &on(enabled), &Request::Auto, None, &[])).0;
    assert_eq!(pick(&["b", "a"]), "a");
    assert_eq!(pick(&["b"]), "b");
}

#[test]
fn an_account_that_needs_a_sign_in_is_never_picked_even_when_paused() {
    let s = paused_b("paused-signed-out", &["c"]);
    s.fake.paused.lock().unwrap().push("c");
    let reply = s.account(json!({}), AFTER_RESET);
    assert_eq!(reply["id"], Value::Null, "{reply}");
    assert!(reply["refused"]["code"].is_string(), "{reply}");
}
