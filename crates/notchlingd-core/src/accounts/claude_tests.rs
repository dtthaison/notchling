use super::ClaudeCodeProvider;
use crate::accounts_ops::AccountsOps;
use crate::accounts_ops_tests::{get, profile, slot, state_of, world, Dir, World, ID1, ID2};
use crate::acting_ops_tests::{app, FakeRoom};
use crate::limits_sources::ClaudeLimits;
use crate::op_group::OpGroup;
use crate::providers_contract_tests::every_method;
use notchling_engine::accounts::claude::{LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::{PROFILE_URL, TOKEN_URL, USAGE_URL};
use notchling_engine::limits::renew::LoginRenewer;
use notchling_engine::providers::usage::Kind;
use notchling_engine::providers::{AccountProvider, AddProgress};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ID3: &str = "a3a3:0303";
const USAGE: &str = r#"{"five_hour":{"utilization":42.0},"seven_day":{"utilization":10.0}}"#;

#[derive(Default)]
struct Renews(AtomicUsize);

impl LoginRenewer for Renews {
    fn busy(&self, _config_dir: Option<&str>) -> bool {
        false
    }

    fn renew(&self, _config_dir: Option<&str>) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct Rig {
    d: Dir,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    room: Arc<FakeRoom>,
    accounts: Arc<AccountsOps>,
    renews: Arc<Renews>,
    provider: ClaudeCodeProvider,
}

fn names(d: &Dir, id: &str, email: &str) {
    let (account, organization) = id.split_once(':').unwrap();
    std::fs::write(
        d.0.join("home/.claude.json"),
        json!({"oauthAccount": {"accountUuid": account, "organizationUuid": organization,
            "emailAddress": email}})
        .to_string(),
    )
    .unwrap();
}

fn expired(id: &str, email: &str, n: &str) -> String {
    let mut saved: Value = serde_json::from_str(&slot(id, email, n)).unwrap();
    saved["claudeAiOauth"]["expiresAt"] = json!(1);
    saved.to_string()
}

fn listed(d: &Dir, accounts: &[(&str, &str)]) {
    let list: Vec<Value> = accounts
        .iter()
        .map(|(id, email)| json!({"id": id, "email": email, "plan": "Pro"}))
        .collect();
    std::fs::create_dir_all(d.0.join("data/daemon")).unwrap();
    std::fs::write(
        d.0.join("data/daemon/accounts.json"),
        Value::Array(list).to_string(),
    )
    .unwrap();
}

fn rig(tag: &str, live: &str) -> Rig {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let World {
        d, flag, room, ops, ..
    } = world(&format!("adapter-{tag}"), true, chain.clone(), http.clone());
    names(&d, ID1, "one@example.com");
    chain.put(LIVE_SERVICE, "me", live);
    let accounts = Arc::new(ops);
    let renews = Arc::new(Renews::default());
    let limits = Arc::new(ClaudeLimits::new(flag, accounts.store()).with_renewer(renews.clone()));
    let provider = ClaudeCodeProvider::new(accounts.clone(), limits);
    Rig {
        d,
        chain,
        http,
        room,
        accounts,
        renews,
        provider,
    }
}

fn signed_in(tag: &str) -> Rig {
    let r = rig(
        tag,
        r#"{"claudeAiOauth":{"accessToken":"test-access-1","refreshToken":"test-refresh-1"}}"#,
    );
    r.chain
        .put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
    listed(&r.d, &[(ID1, "one@example.com"), (ID2, "two@example.com")]);
    r.http
        .answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
    r.accounts.store().sync().unwrap();
    r
}

fn sent(http: &ScriptedHttp, url: &str) -> usize {
    http.seen().iter().filter(|(to, _)| to == url).count()
}

#[test]
fn an_expired_login_in_the_main_login_is_never_renewed() {
    let live = r#"{"claudeAiOauth":{"accessToken":"test-access-1","refreshToken":"test-refresh-1","expiresAt":1}}"#;
    let r = rig("expired-main", live);
    r.chain
        .put(SAVED_SERVICE, ID1, &expired(ID1, "one@example.com", "1"));
    listed(&r.d, &[(ID1, "one@example.com")]);
    r.accounts.store().sync().unwrap();
    assert_eq!(r.provider.state().active_id.as_deref(), Some(ID1));
    every_method(&r.provider, ID1, ID1);
    assert!(r.renews.0.load(Ordering::SeqCst) > 0, "it was seen expired");
    assert_eq!(sent(&r.http, TOKEN_URL), 0);
}

#[test]
fn an_expired_login_in_a_lane_is_never_renewed() {
    let r = signed_in("expired-lane");
    r.accounts.store().open_lane(ID2).unwrap();
    let (service, account) = r
        .chain
        .names()
        .into_iter()
        .find(|(service, _)| service != LIVE_SERVICE && service != SAVED_SERVICE)
        .unwrap();
    let old = expired(ID2, "two@example.com", "2");
    r.chain.put(&service, &account, &old);
    r.chain.put(SAVED_SERVICE, ID2, &old);
    every_method(&r.provider, ID2, ID2);
    assert!(r.renews.0.load(Ordering::SeqCst) > 0, "it was seen expired");
    assert_eq!(sent(&r.http, TOKEN_URL), 0);
}

#[test]
fn an_expired_login_only_the_config_names_is_never_renewed() {
    let r = signed_in("expired-config");
    r.chain
        .put(SAVED_SERVICE, ID2, &expired(ID2, "two@example.com", "2"));
    names(&r.d, ID2, "two@example.com");
    r.provider.sync(true);
    assert_eq!(r.provider.state().active_id.as_deref(), Some(ID1));
    every_method(&r.provider, ID2, ID2);
    assert_eq!(sent(&r.http, TOKEN_URL), 0);
}

#[test]
fn an_expired_spare_login_is_renewed_so_the_checks_above_can_see_one() {
    let r = signed_in("expired-spare");
    r.chain
        .put(SAVED_SERVICE, ID2, &expired(ID2, "two@example.com", "2"));
    r.provider.sync(true);
    assert_eq!(sent(&r.http, TOKEN_URL), 1);
}

#[test]
fn the_state_names_every_account_and_one_in_a_lane_cannot_be_switched_to() {
    let r = signed_in("state");
    r.accounts.store().open_lane(ID2).unwrap();
    let state = r.provider.state();
    let rows: Vec<_> = state
        .accounts
        .iter()
        .map(|a| (a.id.as_str(), a.email.as_str(), a.switchable))
        .collect();
    assert_eq!(
        rows,
        [
            (ID1, "one@example.com", true),
            (ID2, "two@example.com", false)
        ]
    );
    assert_eq!(state.active_id.as_deref(), Some(ID1));
    assert!(state.accounts.iter().all(|a| a.plan.is_some()));
    let refused = r.provider.switch_to(ID2).unwrap_err();
    assert!(
        refused.message().contains("in use in the"),
        "{}",
        refused.message()
    );
    assert!(r.provider.remove(ID2).is_err());
}

#[test]
fn one_refresh_sends_one_usage_request_per_account_and_the_report_has_its_bars() {
    let r = signed_in("usage");
    assert_eq!(r.provider.usage_report(ID1), None);
    let two = profile(ID2, "two@example.com");
    r.http.always(PROFILE_URL, "test-access-2", 200, &two);
    r.http.answer(USAGE_URL, 200, USAGE);
    r.http.answer(USAGE_URL, 200, USAGE);
    r.provider.sync(true);
    assert_eq!(sent(&r.http, USAGE_URL), 2);
    let report = r.provider.usage_report(ID2).unwrap();
    let bars: Vec<_> = report
        .bars()
        .iter()
        .map(|b| (b.label.clone(), b.kind, b.percent))
        .collect();
    assert_eq!(
        bars,
        [
            ("5 hours".to_string(), Kind::Session, 42.0),
            ("Week".to_string(), Kind::Week, 10.0)
        ]
    );
    r.provider.sync(false);
    assert_eq!(sent(&r.http, USAGE_URL), 2, "read lately");
}

fn port_of(url: &str) -> u16 {
    url.split("localhost%3A")
        .nth(1)
        .unwrap()
        .split('%')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn ended(provider: &ClaudeCodeProvider) -> AddProgress {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match provider.poll_add() {
            AddProgress::Waiting { .. } => {
                assert!(Instant::now() < deadline, "the sign-in never ended");
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

fn answer_the_browser(url: &str) {
    get(
        port_of(url),
        &format!("/callback?code=test-code&state={}", state_of(url)),
    );
}

#[test]
fn an_add_through_the_adapter_saves_the_account_and_sends_the_same_events() {
    let r = signed_in("add");
    r.http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-3","refresh_token":"test-refresh-3","expires_in":3600}"#,
    );
    r.http
        .answer(PROFILE_URL, 200, &profile(ID3, "three@example.com"));
    let url = r.provider.begin_add().unwrap().sign_in_url.unwrap();
    let state = r.provider.state();
    assert!(state.adding);
    assert_eq!(state.sign_in_url.as_deref(), Some(url.as_str()));
    assert_eq!(
        r.provider.begin_add().unwrap().sign_in_url.as_deref(),
        Some(url.as_str()),
        "a second begin joins the first"
    );
    answer_the_browser(&url);
    assert_eq!(ended(&r.provider), AddProgress::Done);
    assert_eq!(r.provider.added_account(), Some(Some(ID3.to_string())));
    assert_eq!(r.provider.poll_add(), AddProgress::Idle);
    assert_eq!(r.room.named("accounts.add.ended")[0]["state"], "added");
    assert_eq!(r.room.named("accounts.changed").len(), 1);
    assert!(r.provider.state().accounts.iter().any(|a| a.id == ID3));
}

#[test]
fn a_sign_in_the_browser_fails_is_reported_as_failed() {
    let r = signed_in("add-fails");
    r.http.answer(TOKEN_URL, 400, "{}");
    let url = r.provider.begin_add().unwrap().sign_in_url.unwrap();
    answer_the_browser(&url);
    let progress = ended(&r.provider);
    assert!(matches!(progress, AddProgress::Failed(_)), "{progress:?}");
    assert_eq!(r.provider.added_account(), Some(None));
}

#[test]
fn a_cancelled_sign_in_that_is_still_ending_shows_no_page() {
    let r = signed_in("add-cancelled-slow");
    let url = r.provider.begin_add().unwrap().sign_in_url.unwrap();
    let held = std::net::TcpStream::connect(("127.0.0.1", port_of(&url))).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    r.provider.cancel_add();
    let state = r.provider.state();
    assert!(!state.adding);
    assert_eq!(state.sign_in_url, None);
    let again = r.provider.begin_add().unwrap().sign_in_url.unwrap();
    assert_ne!(again, url, "a new sign-in, not the cancelled one");
    drop(held);
    r.provider.abandon_add();
}

#[test]
fn a_sign_in_the_user_began_is_neither_replaced_nor_cancelled() {
    let r = signed_in("add-busy");
    let theirs = r
        .accounts
        .call(&app(), ops::ACCOUNTS_ADD_BEGIN, &json!({}))
        .unwrap();
    let refused = r.provider.begin_add().unwrap_err();
    assert!(refused.is_busy(), "{}", refused.message());
    assert!(r.provider.state().adding);
    assert_eq!(r.provider.state().sign_in_url, None);
    r.provider.cancel_add();
    r.provider.abandon_add();
    let still = r
        .accounts
        .call(
            &app(),
            ops::ACCOUNTS_ADD_FINISH,
            &json!({"login": theirs["login"]}),
        )
        .unwrap();
    assert_eq!(still["state"], "waiting");
    r.accounts.signins().cancel_all();
}
