use super::renew_tests::{
    expired_world, source, ticking, usage_reads, FakeRenewer, EXPIRED, FRESH, FRESH_TWO, LANE,
    USAGE,
};
use super::*;
use crate::accounts_ops_tests::{profile, ID1, ID2};
use notchling_engine::accounts::claude::LIVE_SERVICE;
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::lanes::service_for;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

const OTHERS: &str = r#"{"claudeAiOauth":{"accessToken":"others","expiresAt":4000000000000}}"#;
const OTHERS_USAGE: &str = r#"{"five_hour":{"utilization":88.0}}"#;

fn held_by_another(source: &ClaudeLimits) -> bool {
    let paused = serde_json::to_value(source.paused(ID2)).unwrap();
    assert_eq!(paused["reason"], "login_expired", "older apps read this");
    paused["other_account"] == true
}

#[test]
fn a_tick_after_another_account_was_refused_keeps_the_failure_and_takes_no_numbers() {
    let (w, chain, http) = expired_world("own-tick");
    let lane = service_for(LANE).unwrap();
    http.always(PROFILE_URL, "others", 200, &profile(ID1, "one@example.com"));
    http.always(USAGE_URL, "others", 200, OTHERS_USAGE);
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(&clock));
    source.sync_usage_now();
    source.sign_in_failed(ID2);
    chain.put(&lane, "me", OTHERS);
    let seen = source.read_login(ID2, &LoginSeat::Lane("two".into()));
    assert!(matches!(seen, Check::NotHere(_)), "{seen:?}");
    for _ in 0..40 {
        clock.fetch_add(10, SeqCst);
        source.recheck_logins();
        assert!(source.paused(ID2).is_some(), "Log In stays on the row");
        assert_eq!(source.usage(ID2), None, "the other account's limits");
        assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    }
    assert_eq!(
        source.usage_error(ID2),
        Some(words::login_other_account(
            "one@example.com",
            "two@example.com"
        ))
    );
    assert!(usage_reads(&http) <= 8, "asked with a growing wait");

    chain.put(&lane, "me", FRESH);
    http.always(USAGE_URL, "fresh", 200, USAGE);
    source.recheck_logins();
    assert_eq!(source.paused(ID2), None);
    let own = source.usage(ID2).and_then(|u| u.session).map(|w| w.percent);
    assert_eq!(own, Some(42.0));
}

#[test]
fn a_refresh_over_another_accounts_login_keeps_the_last_own_numbers() {
    let (w, chain, http) = expired_world("own-refresh");
    let lane = service_for(LANE).unwrap();
    chain.put(&lane, "me", FRESH);
    http.always(USAGE_URL, "fresh", 200, USAGE);
    http.always(PROFILE_URL, "others", 200, &profile(ID1, "one@example.com"));
    http.always(USAGE_URL, "others", 200, OTHERS_USAGE);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    chain.put(&lane, "me", EXPIRED);
    source.sync_usage_now();
    assert!(!held_by_another(&source));
    chain.put(&lane, "me", FRESH);
    source.sync_usage_now();
    let own = source.usage(ID2);
    assert!(own.is_some());
    assert_eq!(source.paused(ID2), None);

    chain.put(&lane, "me", OTHERS);
    source.sync_usage_now();
    assert_eq!(source.usage(ID2), own);
    assert!(source.paused(ID2).is_some(), "it needs a Log In");
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    assert!(source.usage_error(ID2).is_some());
    assert!(held_by_another(&source));
    http.always(USAGE_URL, "others", 429, "");
    source.sync_usage();
    source.sync_usage_now();
    assert!(held_by_another(&source), "no answer changes nothing");
    chain.put(&lane, "me", EXPIRED);
    source.sync_usage_now();
    assert!(!held_by_another(&source));
}

#[test]
fn a_tick_while_the_main_login_became_another_accounts_takes_no_numbers() {
    let (w, chain, http) = expired_world("own-main");
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(&clock));
    source.sync_usage_now();
    assert_eq!(source.active_id().as_deref(), Some(ID1));
    assert!(source.paused(ID1).is_some());
    chain.put(LIVE_SERVICE, "me", OTHERS);
    let third = profile("c3c3:0303", "three@example.com");
    http.always(PROFILE_URL, "others", 200, &third);
    http.always(USAGE_URL, "others", 200, OTHERS_USAGE);
    clock.fetch_add(11, SeqCst);
    source.recheck_logins();
    assert_eq!(source.usage(ID1), None);
    assert!(source.paused(ID1).is_some());

    source.sync_usage_now();
    assert_eq!(source.active_id().as_deref(), Some("c3c3:0303"));
    assert!(source.usage("c3c3:0303").is_some());
    assert_eq!(source.usage(ID1), None);
}

#[test]
fn a_login_nobody_can_name_stays_paused_and_is_asked_with_a_growing_wait() {
    let (w, chain, http) = expired_world("own-nameless");
    let lane = service_for(LANE).unwrap();
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(&clock));
    source.sync_usage_now();
    chain.put(&lane, "me", OTHERS);
    http.always(USAGE_URL, "others", 200, USAGE);
    for _ in 0..12 {
        clock.fetch_add(10, SeqCst);
        source.recheck_logins();
        assert!(source.paused(ID2).is_some());
        assert_eq!(source.usage(ID2), None);
    }
    assert!(usage_reads(&http) <= 4, "{}", usage_reads(&http));

    http.always(PROFILE_URL, "others", 200, &profile(ID2, "two@example.com"));
    clock.fetch_add(300, SeqCst);
    source.recheck_logins();
    assert_eq!(source.paused(ID2), None);
    assert!(source.usage(ID2).is_some());
}

#[test]
fn log_in_reads_the_place_it_runs_for_when_main_and_a_lane_hold_one_account() {
    let (w, chain, http) = expired_world("own-both");
    let lane = service_for(LANE).unwrap();
    std::fs::write(
        w.d.0.join("home/.claude.json"),
        "{\"oauthAccount\": {\"accountUuid\": \"a2a2\", \"organizationUuid\": \"0202\", \"emailAddress\": \"two@example.com\"}}",
    )
    .unwrap();
    http.always(USAGE_URL, "fresh", 200, USAGE);
    http.always(USAGE_URL, "fresh-two", 200, USAGE);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    source.sync_usage_now();
    assert_eq!(source.active_id().as_deref(), Some(ID2));
    assert!(source.paused(ID2).is_some());

    chain.put(&lane, "me", FRESH);
    assert_eq!(source.read_login(ID2, &LoginSeat::Main), Check::Expired);
    assert_eq!(
        source.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Good
    );
    source.recheck_logins();
    assert!(source.paused(ID2).is_some(), "main still needs it");

    chain.put(&lane, "me", EXPIRED);
    chain.put(LIVE_SERVICE, "me", FRESH_TWO);
    assert_eq!(source.read_login(ID2, &LoginSeat::Main), Check::Good);
    assert_eq!(source.paused(ID2), None);
    assert_eq!(
        source.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Expired
    );
    assert_eq!(source.paused(ID2), None, "main is the one that is read");
    assert_eq!(source.usage_error(ID2), None);

    chain.put(&lane, "me", FRESH);
    http.always(USAGE_URL, "fresh-two", 401, "{}");
    assert_eq!(source.read_login(ID2, &LoginSeat::Main), Check::Expired);
    assert_eq!(
        source.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Good
    );
}

#[test]
fn a_session_opened_before_refresh_had_its_claim_is_never_raced() {
    let (w, _chain, _http) = expired_world("own-late");
    let renewer = FakeRenewer::new(|_| {});
    *lock(&renewer.opens_late) = Some(Some(LANE.to_string()));
    let source = source(&w, &renewer);
    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![None], "only the free place");
    assert_eq!(source.renewal(ID2), None);
    assert!(
        source.claim(Some(LANE)).is_some(),
        "the claim is given back"
    );
}
