use super::rate::{DEFAULT_WAIT, MAX_WAIT};
use super::*;

const NOW: u64 = 1_000;

fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn headers_are_read() {
    let rate = RateLimit::from_headers(&headers(&[
        ("x-ratelimit-remaining", "12"),
        ("x-ratelimit-reset", "1700"),
        ("retry-after", " 30 "),
    ]));
    assert_eq!(rate.remaining, Some(12));
    assert_eq!(rate.reset_at, Some(1700));
    assert_eq!(rate.retry_after, Some(30));
}

#[test]
fn junk_headers_are_ignored() {
    let rate = RateLimit::from_headers(&headers(&[
        ("x-ratelimit-remaining", "many"),
        ("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT"),
    ]));
    assert_eq!(rate, RateLimit::default());
}

#[test]
fn plenty_left_means_no_wait() {
    let rate = RateLimit {
        remaining: Some(4000),
        reset_at: Some(NOW + 3000),
        retry_after: None,
    };
    assert!(rate.backoff(200, NOW).is_none());
    assert!(rate.backoff(200, NOW).may_ask(NOW));
}

#[test]
fn retry_after_wins_and_is_capped() {
    let rate = RateLimit {
        retry_after: Some(90),
        ..RateLimit::default()
    };
    assert_eq!(rate.backoff(429, NOW).not_before, NOW + 90);
    assert_eq!(rate.backoff(200, NOW).wait_secs(NOW), 90);
    let huge = RateLimit {
        retry_after: Some(10_000_000),
        ..RateLimit::default()
    };
    assert_eq!(huge.backoff(429, NOW).not_before, NOW + MAX_WAIT);
}

#[test]
fn an_empty_budget_waits_for_the_reset() {
    let rate = RateLimit {
        remaining: Some(0),
        reset_at: Some(NOW + 120),
        retry_after: None,
    };
    assert_eq!(rate.backoff(403, NOW).not_before, NOW + 121);
    assert_eq!(rate.backoff(200, NOW).not_before, NOW + 121);
    assert!(!rate.backoff(403, NOW).may_ask(NOW + 120));
    assert!(rate.backoff(403, NOW).may_ask(NOW + 121));
}

#[test]
fn a_reset_in_the_past_still_waits_one_second() {
    let rate = RateLimit {
        remaining: Some(0),
        reset_at: Some(NOW - 50),
        retry_after: None,
    };
    assert_eq!(rate.backoff(403, NOW).not_before, NOW + 1);
}

#[test]
fn limited_without_any_hint_uses_the_default() {
    let rate = RateLimit::default();
    assert_eq!(rate.backoff(429, NOW).not_before, NOW + DEFAULT_WAIT);
}

#[test]
fn a_plain_403_is_not_a_rate_limit() {
    let rate = RateLimit {
        remaining: Some(4000),
        ..RateLimit::default()
    };
    assert!(!rate.limited(403));
    assert!(rate.backoff(403, NOW).is_none());
    assert!(RateLimit::default().limited(429));
}

#[test]
fn a_low_budget_spreads_the_remaining_calls() {
    let rate = RateLimit {
        remaining: Some(10),
        reset_at: Some(NOW + 1000),
        retry_after: None,
    };
    assert_eq!(rate.backoff(200, NOW).not_before, NOW + 100);
    let one = RateLimit {
        remaining: Some(1),
        reset_at: Some(NOW + 5000),
        retry_after: None,
    };
    assert_eq!(one.backoff(200, NOW).not_before, NOW + MAX_WAIT);
}

#[test]
fn later_of_keeps_the_longer_wait() {
    let a = Backoff { not_before: 5 };
    let b = Backoff { not_before: 9 };
    assert_eq!(a.later_of(b), b);
    assert_eq!(Backoff::NONE.later_of(a), a);
}
