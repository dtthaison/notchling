use super::*;
use crate::accounts_ops_tests::ID1;
use crate::accounts_ops_tests::{profile, slot, world, World, ID2};
use notchling_engine::accounts::claude::{LoginSeat, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::{PROFILE_URL, TOKEN_URL, USAGE_URL};
use notchling_engine::lanes::service_for;
use notchling_engine::limits::sources::ClaudeSource;

const USAGE: &str = r#"{"five_hour":{"utilization":42.0,"resets_at":"2027-01-15T10:00:00Z"},"seven_day":{"utilization":100.0,"resets_at":"2027-01-19T10:00:00Z"}}"#;
const EXPIRED: &str = r#"{"claudeAiOauth":{"accessToken":"old","expiresAt":1000}}"#;
const FRESH: &str = r#"{"claudeAiOauth":{"accessToken":"fresh","expiresAt":4000000000000}}"#;

struct Rig {
    w: World,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    service: String,
}

fn rig(tag: &str) -> Rig {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let w = world(tag, true, chain.clone(), http.clone());
    let lane = w.d.0.join("lanes/two").to_string_lossy().into_owned();
    let service = service_for(&lane).unwrap();
    chain.put(&service, "me", EXPIRED);
    chain.put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
    std::fs::create_dir_all(w.d.0.join("data/daemon")).unwrap();
    std::fs::write(
        w.d.0.join("data/daemon/accounts.json"),
        format!(r#"[{{"id":"{ID2}","email":"two@example.com","plan":"Team","needsLogin":true}}]"#),
    )
    .unwrap();
    std::fs::write(
        w.d.0.join("data/lanes.json"),
        serde_json::json!([{"name": "two", "path": lane, "accountID": ID2, "email": "two@example.com"}])
            .to_string(),
    )
    .unwrap();
    Rig {
        w,
        chain,
        http,
        service,
    }
}

fn limits(r: &Rig) -> ClaudeLimits {
    ClaudeLimits::new(r.w.flag.clone(), r.w.ops.store()).with_clock(Arc::new(|| 1_800_000_000.0))
}

#[test]
fn a_login_claude_code_renewed_reads_at_once_with_its_used_up_week() {
    let r = rig("desk-renewed");
    let limits = limits(&r);
    assert_eq!(
        limits.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Expired
    );
    r.chain.put(&r.service, "me", FRESH);
    r.http.answer(USAGE_URL, 200, USAGE);
    r.http
        .answer(PROFILE_URL, 200, &profile(ID2, "two@example.com"));
    assert_eq!(
        limits.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Good
    );
    let used = limits.usage(ID2).unwrap();
    assert_eq!(used.week.map(|w| w.percent), Some(100.0));
    assert!(r.w.ops.store().saved_list().iter().all(|a| !a.needs_login));
    assert!(!r.http.seen().iter().any(|(url, _)| url == TOKEN_URL));
}

#[test]
fn a_read_with_no_answer_says_nothing_about_the_login() {
    let r = rig("desk-offline");
    r.chain.put(&r.service, "me", FRESH);
    assert!(matches!(
        limits(&r).read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Unreadable(_)
    ));
}

#[test]
fn a_busy_answer_after_an_expired_read_does_not_say_expired() {
    let r = rig("desk-busy-answer");
    let limits = limits(&r);
    assert_eq!(
        limits.read_login(ID2, &LoginSeat::Lane("two".into())),
        Check::Expired
    );
    r.chain.put(&r.service, "me", FRESH);
    for status in [429, 500] {
        r.http.answer(USAGE_URL, status, "{}");
        let seen = limits.read_login(ID2, &LoginSeat::Lane("two".into()));
        assert!(matches!(seen, Check::Unreadable(_)), "{status}: {seen:?}");
    }
    let seen = limits.read_login(ID2, &LoginSeat::Lane("two".into()));
    assert!(matches!(seen, Check::Unreadable(_)), "no answer: {seen:?}");
}

#[test]
fn another_accounts_login_in_the_lane_is_named_and_never_good() {
    let r = rig("desk-other");
    let limits = limits(&r);
    r.chain.put(&r.service, "me", FRESH);
    r.http.answer(USAGE_URL, 200, USAGE);
    r.http
        .answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
    let Check::NotHere(why) = limits.read_login(ID2, &LoginSeat::Lane("two".into())) else {
        panic!("another account's login passed");
    };
    assert_eq!(
        why.row,
        words::login_other_account("one@example.com", "two@example.com")
    );
    assert_eq!(why.agents, words::login_other_private());
    assert!(!why.agents.contains('@'));
    assert_eq!(limits.usage(ID2), None, "the other account's limits");
    assert!(r.w.ops.store().saved_list().iter().all(|a| a.needs_login));
}

#[test]
fn a_login_whose_account_nobody_can_name_is_not_good() {
    let r = rig("desk-nameless");
    r.chain.put(&r.service, "me", FRESH);
    r.http.answer(USAGE_URL, 200, USAGE);
    let seen = limits(&r).read_login(ID2, &LoginSeat::Lane("two".into()));
    assert!(matches!(seen, Check::Unreadable(_)), "{seen:?}");
}

#[test]
fn an_account_that_left_its_lane_meanwhile_is_not_here() {
    let r = rig("desk-moved");
    std::fs::write(r.w.d.0.join("data/lanes.json"), "[]").unwrap();
    let seen = limits(&r).read_login(ID2, &LoginSeat::Lane("two".into()));
    assert!(matches!(seen, Check::NotHere(_)), "{seen:?}");
}

#[test]
fn agents_never_get_an_address_from_a_sign_in_that_ended() {
    let text = "b@example.com signed in, not w@example.com.";
    for reason in [serde_json::json!(OTHER_ACCOUNT), Value::Null] {
        let ended = serde_json::json!({"state": "failed", "error": text, "reason": reason});
        let SignedIn::No(why) = how_it_ended(&ended) else {
            panic!("a failed sign-in passed");
        };
        assert_eq!(why.row, text);
        assert!(!why.agents.contains('@'), "{}", why.agents);
    }
    let ended = |state: &str| how_it_ended(&serde_json::json!({"state": state}));
    assert_eq!(ended("added"), SignedIn::Yes);
    assert_eq!(ended("cancelled"), SignedIn::Cancelled);
}
