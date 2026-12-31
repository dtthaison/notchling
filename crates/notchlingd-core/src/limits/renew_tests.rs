use super::*;
use crate::accounts_ops_tests::{profile, slot, world, World, ID1, ID2};
use notchling_engine::accounts::claude::{LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::{PROFILE_URL, TOKEN_URL};
use notchling_engine::accounts::keychain::SecurityRunner;
use notchling_engine::lanes::service_for;

pub(super) const USAGE: &str = r#"{"five_hour":{"utilization":42.0,"resets_at":"2027-01-15T10:00:00Z"},"seven_day":{"utilization":10.0}}"#;
pub(super) const EXPIRED: &str = r#"{"claudeAiOauth":{"accessToken":"old","expiresAt":1000}}"#;
pub(super) const FRESH: &str =
    r#"{"claudeAiOauth":{"accessToken":"fresh","expiresAt":4000000000000}}"#;

const FRESH_ONE: &str =
    r#"{"claudeAiOauth":{"accessToken":"fresh-one","expiresAt":4000000000000}}"#;

type OnRenew = Box<dyn Fn(Option<&str>) + Send + Sync>;

pub(super) struct FakeRenewer {
    pub(super) busy: Mutex<HashSet<Option<String>>>,
    pub(super) opens_late: Mutex<Option<Option<String>>>,
    calls: Mutex<Vec<Option<String>>>,
    result: Mutex<Result<(), String>>,
    on_renew: OnRenew,
}

impl FakeRenewer {
    pub(super) fn new(on_renew: impl Fn(Option<&str>) + Send + Sync + 'static) -> Arc<FakeRenewer> {
        Arc::new(FakeRenewer {
            busy: Mutex::new(HashSet::new()),
            opens_late: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            result: Mutex::new(Ok(())),
            on_renew: Box::new(on_renew),
        })
    }

    pub(super) fn calls(&self) -> Vec<Option<String>> {
        lock(&self.calls).clone()
    }
}

impl LoginRenewer for FakeRenewer {
    fn busy(&self, config_dir: Option<&str>) -> bool {
        let place = config_dir.map(String::from);
        let mut late = lock(&self.opens_late);
        if late.as_ref() == Some(&place) {
            *late = None;
            lock(&self.busy).insert(place);
            return false;
        }
        lock(&self.busy).contains(&place)
    }

    fn renew(&self, config_dir: Option<&str>) -> Result<(), String> {
        lock(&self.calls).push(config_dir.map(String::from));
        (self.on_renew)(config_dir);
        lock(&self.result).clone()
    }
}

pub(super) const LANE: &str = "/lanes/two";

pub(super) fn expired_world(tag: &str) -> (World, Arc<MemoryKeychain>, Arc<ScriptedHttp>) {
    expired_over(tag, |chain| chain)
}

pub(super) fn expired_over(
    tag: &str,
    wrap: impl FnOnce(Arc<MemoryKeychain>) -> Arc<dyn SecurityRunner>,
) -> (World, Arc<MemoryKeychain>, Arc<ScriptedHttp>) {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let w = world(tag, true, wrap(chain.clone()), http.clone());
    std::fs::write(
        w.d.0.join("home/.claude.json"),
        "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\", \"emailAddress\": \"one@example.com\"}}",
    )
    .unwrap();
    chain.put(LIVE_SERVICE, "me", EXPIRED);
    chain.put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
    chain.put(&service_for(LANE).unwrap(), "me", EXPIRED);
    std::fs::create_dir_all(w.d.0.join("data/daemon")).unwrap();
    std::fs::write(
        w.d.0.join("data/daemon/accounts.json"),
        format!(r#"[{{"id":"{ID2}","email":"two@example.com","plan":"Team"}}]"#),
    )
    .unwrap();
    std::fs::write(
        w.d.0.join("data/lanes.json"),
        format!(
            r#"[{{"name":"two","path":"{LANE}","accountID":"{ID2}","email":"two@example.com"}}]"#
        ),
    )
    .unwrap();
    for (token, id, email) in [
        ("fresh-one", ID1, "one@example.com"),
        ("fresh", ID2, "two@example.com"),
        ("fresh-two", ID2, "two@example.com"),
    ] {
        http.always(PROFILE_URL, token, 200, &profile(id, email));
    }
    (w, chain, http)
}

pub(super) fn source(w: &World, renewer: &Arc<FakeRenewer>) -> ClaudeLimits {
    ClaudeLimits::new(w.flag.clone(), w.ops.store())
        .with_clock(Arc::new(|| 1_800_000_000.0))
        .with_renewer(renewer.clone())
}

#[test]
fn refresh_asks_claude_code_to_renew_an_expired_login_once_and_reads_limits_again() {
    let (w, chain, http) = expired_world("lim-renew");
    let renewer = FakeRenewer::new(move |dir| match dir {
        Some(path) => chain.put(&service_for(path).unwrap(), "me", FRESH),
        None => chain.put(LIVE_SERVICE, "me", FRESH_ONE),
    });
    let source = source(&w, &renewer);

    source.sync_usage();
    assert!(renewer.calls().is_empty(), "a timer read never renews");
    assert!(source.usage_error(ID1).is_some());
    assert!(source.usage_error(ID2).is_some());

    http.answer(USAGE_URL, 200, USAGE);
    http.answer(USAGE_URL, 200, USAGE);
    source.sync_usage_now();
    let mut calls = renewer.calls();
    calls.sort();
    assert_eq!(calls, vec![None, Some(LANE.to_string())]);
    assert!(source.usage(ID1).is_some() && source.usage(ID2).is_some());
    assert_eq!(source.usage_error(ID1), None);
    assert_eq!(source.usage_error(ID2), None);
    assert_eq!(source.renewal(ID1), None);
    assert_eq!(source.renewal(ID2), None);
    assert!(!http.seen().iter().any(|(url, _)| url == TOKEN_URL));
}

#[test]
fn a_place_with_a_running_session_is_skipped_and_a_renewal_that_fails_says_so() {
    let (w, _chain, _http) = expired_world("lim-renew-skip");
    let renewer = FakeRenewer::new(|_| {});
    lock(&renewer.busy).insert(None);
    *lock(&renewer.result) = Err("couldn't start it".into());
    let source = source(&w, &renewer);

    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![Some(LANE.to_string())]);
    assert_eq!(source.renewal(ID1), None);
    assert!(source.usage_error(ID1).is_some());
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    assert!(source.usage_error(ID2).is_some());

    lock(&renewer.busy).insert(Some(LANE.to_string()));
    source.sync_usage_now();
    assert_eq!(renewer.calls().len(), 1, "busy now, so not run again");
    assert_eq!(
        source.renewal(ID2),
        None,
        "a new click clears the old failure"
    );
}

#[test]
fn a_place_log_in_is_renewing_is_left_out_and_the_claim_ends_with_the_renewal() {
    let (w, _chain, _http) = expired_world("lim-renew-claimed");
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    let log_in = source.claim(Some(LANE));
    assert!(log_in.is_some());

    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![None], "only the free place");
    assert_eq!(source.renewal(ID2), None);

    drop(log_in);
    source.sync_usage_now();
    assert!(renewer.calls().contains(&Some(LANE.to_string())));
    assert!(source.claim(None).is_some() && source.claim(Some(LANE)).is_some());
}

#[test]
fn an_expired_lane_login_pauses_its_stats_keeps_the_last_read_and_a_fresh_one_clears_it() {
    let (w, chain, http) = expired_world("lim-paused");
    let lane = service_for(LANE).unwrap();
    chain.put(&lane, "me", FRESH);
    http.answer(USAGE_URL, 200, USAGE);
    let source = Arc::new(
        ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(Arc::new(|| 1_800_000_000.0)),
    );

    source.sync_usage_now();
    let read = source.usage(ID2).expect("the lane's limits were read");
    assert_eq!(source.paused(ID2), None);
    assert_eq!(source.paused(ID1), Some(Paused::login_expired(None)));

    chain.put(&lane, "me", EXPIRED);
    source.sync_usage_now();
    assert_eq!(
        source.paused(ID2),
        Some(Paused::login_expired(Some(read.fetched)))
    );
    assert_eq!(
        source.usage(ID2),
        Some(read.clone()),
        "the last values stay"
    );

    let usage = crate::limits_usage::ClaudeUsage::default();
    usage.set_source(source.clone());
    let reply = usage.call(true, &serde_json::json!({})).unwrap();
    assert_eq!(
        reply["paused"][ID2],
        serde_json::json!({"reason": "login_expired", "fetched": read.fetched})
    );
    assert!(reply["reports"][ID2].is_object());

    chain.put(&lane, "me", FRESH);
    http.answer(USAGE_URL, 200, USAGE);
    source.sync_usage_now();
    assert_eq!(source.paused(ID2), None);
    let reply = usage.call(true, &serde_json::json!({})).unwrap();
    assert!(reply["paused"].get(ID2).is_none());
}

#[test]
fn a_changed_lane_login_clears_paused_without_waiting_for_the_next_sync() {
    let (w, chain, http) = expired_world("lim-recheck");
    let lane = service_for(LANE).unwrap();
    chain.put(&lane, "me", FRESH);
    http.answer(USAGE_URL, 200, USAGE);
    let source =
        ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(Arc::new(|| 1_800_000_000.0));
    source.sync_usage_now();
    chain.put(&lane, "me", EXPIRED);
    source.sync_usage_now();
    assert!(source.paused(ID2).is_some());
    let reads = || {
        http.seen()
            .iter()
            .filter(|(url, _)| url == USAGE_URL)
            .count()
    };
    let before = reads();

    source.recheck_logins();
    assert!(
        source.paused(ID2).is_some(),
        "an unchanged login stays paused"
    );
    assert_eq!(reads(), before, "an expired login is not sent anywhere");

    chain.put(&lane, "me", FRESH);
    http.answer(USAGE_URL, 200, USAGE);
    source.recheck_logins();
    assert_eq!(source.paused(ID2), None);
    assert_eq!(reads(), before + 1);
    assert_eq!(source.usage_error(ID2), None);
}

#[test]
fn nothing_is_renewed_while_accounts_is_off() {
    let (w, _chain, _http) = expired_world("lim-renew-off");
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    w.flag.set(false);
    source.sync_usage_now();
    assert!(renewer.calls().is_empty());
}

pub(super) const FRESH_TWO: &str =
    r#"{"claudeAiOauth":{"accessToken":"fresh-two","expiresAt":4000000000000}}"#;

pub(super) fn ticking(
    clock: &Arc<std::sync::atomic::AtomicU64>,
) -> Arc<dyn Fn() -> f64 + Send + Sync> {
    let clock = clock.clone();
    Arc::new(move || clock.load(std::sync::atomic::Ordering::SeqCst) as f64)
}

pub(super) fn usage_reads(http: &ScriptedHttp) -> usize {
    http.seen()
        .iter()
        .filter(|(url, _)| url == USAGE_URL)
        .count()
}

#[test]
fn a_rejected_login_is_reread_only_when_it_changes_or_after_a_backoff() {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    let (w, chain, http) = expired_world("lim-backoff");
    let lane = service_for(LANE).unwrap();
    chain.put(&lane, "me", FRESH);
    for _ in 0..40 {
        http.answer(USAGE_URL, 401, "{}");
    }
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(&clock));
    source.sync_usage_now();
    assert!(source.paused(ID2).is_some());
    let first = usage_reads(&http);

    source.recheck_logins();
    assert_eq!(
        usage_reads(&http),
        first,
        "the same token is not sent again at once"
    );

    clock.fetch_add(11, SeqCst);
    source.recheck_logins();
    assert_eq!(
        usage_reads(&http),
        first + 1,
        "after the first wait it is tried once"
    );
    assert!(source.paused(ID2).is_some());

    clock.fetch_add(11, SeqCst);
    source.recheck_logins();
    assert_eq!(
        usage_reads(&http),
        first + 1,
        "the wait doubled to 20 seconds"
    );

    clock.fetch_add(10, SeqCst);
    source.recheck_logins();
    assert_eq!(usage_reads(&http), first + 2);

    for _ in 0..10 {
        clock.fetch_add(300, SeqCst);
        source.recheck_logins();
    }
    let last = usage_reads(&http);
    clock.fetch_add(299, SeqCst);
    source.recheck_logins();
    assert_eq!(usage_reads(&http), last, "the wait stops at five minutes");
    clock.fetch_add(1, SeqCst);
    source.recheck_logins();
    assert_eq!(usage_reads(&http), last + 1);

    chain.put(&lane, "me", FRESH_TWO);
    source.recheck_logins();
    assert_eq!(
        usage_reads(&http),
        last + 2,
        "a changed token is tried at once"
    );
}

#[test]
fn a_throttled_or_failing_reread_keeps_the_login_paused() {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    for status in [429, 500, 503, 0] {
        let (w, chain, http) = expired_world(&format!("lim-keep-{status}"));
        let lane = service_for(LANE).unwrap();
        chain.put(&lane, "me", FRESH);
        http.answer(USAGE_URL, 401, "{}");
        let clock = Arc::new(AtomicU64::new(1_800_000_000));
        let source = ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(&clock));
        source.sync_usage_now();
        assert!(source.paused(ID2).is_some());

        http.answer(USAGE_URL, status, "{}");
        clock.fetch_add(11, SeqCst);
        let before = usage_reads(&http);
        source.recheck_logins();
        assert_eq!(usage_reads(&http), before + 1, "{status}");
        assert!(source.paused(ID2).is_some(), "{status} keeps it paused");
    }
}

#[test]
fn a_sign_in_a_job_asked_for_reads_as_failed_until_a_good_reading() {
    let (w, chain, http) = expired_world("lim-asked");
    chain.put(&service_for(LANE).unwrap(), "me", FRESH);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    source.sign_in_failed(ID2);
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    source.sync_usage_now();
    assert_eq!(
        source.renewal(ID2),
        Some(RenewState::Failed),
        "a Refresh that reads nothing keeps it"
    );
    http.answer(USAGE_URL, 200, USAGE);
    source.sync_usage_now();
    assert_eq!(source.renewal(ID2), None);
}

#[test]
fn a_failed_renewal_or_sign_in_lapses_after_an_hour_until_it_fails_again() {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    let (w, _chain, _http) = expired_world("lim-lapse");
    let renewer = FakeRenewer::new(|_| {});
    *lock(&renewer.result) = Err("couldn't start it".into());
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = ClaudeLimits::new(w.flag.clone(), w.ops.store())
        .with_clock(ticking(&clock))
        .with_renewer(renewer.clone());

    source.sync_usage_now();
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    clock.fetch_add(3_599, SeqCst);
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    clock.fetch_add(1, SeqCst);
    assert_eq!(source.renewal(ID2), None, "a failed renewal lapses");

    source.sync_usage_now();
    assert_eq!(
        source.renewal(ID2),
        Some(RenewState::Failed),
        "marked again"
    );

    clock.fetch_add(3_600, SeqCst);
    source.sign_in_failed(ID2);
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    clock.fetch_add(3_599, SeqCst);
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    clock.fetch_add(1, SeqCst);
    assert_eq!(source.renewal(ID2), None, "a failed sign-in lapses");
    source.sign_in_failed(ID2);
    assert_eq!(
        source.renewal(ID2),
        Some(RenewState::Failed),
        "marked again"
    );
}

#[test]
fn a_good_job_clears_a_failed_renewal_and_a_sign_in_that_was_asked_for() {
    let (w, _chain, _http) = expired_world("lim-good-job");
    let renewer = FakeRenewer::new(|_| {});
    *lock(&renewer.result) = Err("couldn't start it".into());
    let source = source(&w, &renewer);
    source.sync_usage_now();
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    source.login_worked(ID2);
    assert_eq!(source.renewal(ID2), None);
    source.sign_in_failed(ID2);
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    source.login_worked(ID2);
    assert_eq!(source.renewal(ID2), None);
}
