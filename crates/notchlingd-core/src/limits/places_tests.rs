use super::renew_tests::{
    expired_over, expired_world, source, ticking, usage_reads, FakeRenewer, EXPIRED, FRESH,
    FRESH_TWO, LANE, USAGE,
};
use super::*;
use crate::accounts_login::{
    LoginDesk, LoginSessions, Logins, Place, SignInPage, SignedIn, State, Used,
};
use crate::accounts_ops_tests::{profile, slot, World, ID1, ID2};
use notchling_engine::accounts::claude::{ClaudeEnv, LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::accounts::keychain::{KeychainError, SecurityOutput, SecurityRunner};
use notchling_engine::accounts::Login;
use notchling_engine::lanes::{service_for, LaneStore};
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};

const OTHERS_USAGE: &str = r#"{"five_hour":{"utilization":88.0}}"#;
const ONE_NAMES_TWO: &str = r#"{"oauthAccount": {"accountUuid": "a2a2", "organizationUuid": "0202", "emailAddress": "two@example.com"}}"#;
const SHARED: &str =
    r#"{"claudeAiOauth":{"accessToken":"old","refreshToken":"one","expiresAt":1000}}"#;

#[derive(Default)]
struct Unread(Mutex<Vec<String>>);

struct Runner {
    chain: Arc<MemoryKeychain>,
    unread: Arc<Unread>,
}

impl SecurityRunner for Runner {
    fn run(&self, args: &[String], stdin: Option<&[u8]>) -> Result<SecurityOutput, KeychainError> {
        if lock(&self.unread.0).iter().any(|s| args.contains(s)) {
            return Err(KeychainError::Run("locked".into()));
        }
        self.chain.run(args, stdin)
    }
}

type Stuck = (World, Arc<MemoryKeychain>, Arc<ScriptedHttp>, Arc<Unread>);

fn stuck_world(tag: &str) -> Stuck {
    let unread = Arc::new(Unread::default());
    let held = unread.clone();
    let (w, chain, http) = expired_over(tag, move |chain| {
        Arc::new(Runner {
            chain,
            unread: held,
        })
    });
    (w, chain, http, unread)
}

fn main_is_twos(w: &World) {
    std::fs::write(w.d.0.join("home/.claude.json"), ONE_NAMES_TWO).unwrap();
}

fn restarted(w: &World) -> Arc<ClaudeAccounts> {
    let old = w.ops.store();
    let env = old.env();
    Arc::new(ClaudeAccounts::new(ClaudeEnv {
        keys: env.keys.clone(),
        undo_keys: env.undo_keys.clone(),
        http: env.http.clone(),
        now_ms: env.now_ms.clone(),
        config_file: env.config_file.clone(),
        data_dir: env.data_dir.clone(),
        list_file: env.list_file.clone(),
        lanes: LaneStore::new(&w.d.0.join("home"), &w.d.0.join("data")),
        events: env.events.clone(),
        history: env.history.clone(),
    }))
}

fn over(w: &World, store: Arc<ClaudeAccounts>, renewer: &Arc<FakeRenewer>) -> ClaudeLimits {
    ClaudeLimits::new(w.flag.clone(), store)
        .with_clock(Arc::new(|| 1_800_000_000.0))
        .with_renewer(renewer.clone())
}

fn seconds(clock: &Arc<AtomicU64>, w: &World) -> ClaudeLimits {
    ClaudeLimits::new(w.flag.clone(), w.ops.store()).with_clock(ticking(clock))
}

#[test]
fn a_keychain_that_cannot_be_read_keeps_the_pause_and_is_tried_again_soon() {
    let (w, chain, http, unread) = stuck_world("place-unread");
    let lane = service_for(LANE).unwrap();
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = seconds(&clock, &w);
    source.sync_usage_now();
    assert!(source.paused(ID2).is_some());

    *lock(&unread.0) = vec![lane.clone()];
    source.sync_usage_now();
    assert!(source.paused(ID2).is_some(), "nobody read a login");
    source.recheck_logins();
    assert!(source.paused(ID2).is_some());

    lock(&unread.0).clear();
    chain.put(&lane, "me", FRESH);
    http.always(USAGE_URL, "fresh", 200, USAGE);
    clock.fetch_add(RECHECK_MIN as u64, SeqCst);
    source.recheck_logins();
    assert_eq!(source.paused(ID2), None);
    assert!(source.usage(ID2).is_some());
}

#[test]
fn a_healthy_account_nobody_could_name_is_asked_again_before_the_next_sync() {
    for unread_login in [false, true] {
        let (w, chain, http, unread) = stuck_world(&format!("place-soon-{unread_login}"));
        let lane = service_for(LANE).unwrap();
        chain.put(&lane, "me", FRESH);
        http.always(USAGE_URL, "fresh", 200, USAGE);
        if unread_login {
            *lock(&unread.0) = vec![lane.clone()];
        } else {
            http.always(PROFILE_URL, "fresh", 429, "");
        }
        let clock = Arc::new(AtomicU64::new(1_800_000_000));
        let source = seconds(&clock, &w);
        source.sync_usage();
        assert_eq!(source.usage(ID2), None);
        assert_eq!(source.paused(ID2), None, "not known is no pause");
        for _ in 0..5 {
            source.recheck_logins();
        }
        assert!(usage_reads(&http) <= 1, "it waits before it asks again");

        lock(&unread.0).clear();
        http.always(PROFILE_URL, "fresh", 200, &profile(ID2, "two@example.com"));
        clock.fetch_add(RECHECK_MIN as u64, SeqCst);
        source.recheck_logins();
        assert!(source.usage(ID2).is_some(), "{unread_login}");
        assert_eq!(source.usage_error(ID2), None);
    }
}

#[test]
fn refresh_renews_a_main_login_although_its_lane_works_also_after_a_restart() {
    for restart in [false, true] {
        let (w, chain, http) = expired_world(&format!("place-hidden-{restart}"));
        let lane = service_for(LANE).unwrap();
        main_is_twos(&w);
        chain.put(&lane, "me", FRESH);
        http.always(USAGE_URL, "fresh", 200, USAGE);
        http.always(USAGE_URL, "fresh-two", 200, USAGE);
        let mains = chain.clone();
        let renewer = FakeRenewer::new(move |dir| {
            assert_eq!(dir, None, "the lane works");
            mains.put(LIVE_SERVICE, "me", FRESH_TWO);
        });
        let mut source = source(&w, &renewer);
        source.sync_usage();
        assert!(source.paused(ID2).is_some(), "main needs it");
        if restart {
            source = over(&w, restarted(&w), &renewer);
        }
        source.sync_usage_now();
        assert_eq!(renewer.calls(), vec![None]);
        assert_eq!(source.paused(ID2), None);
        assert_eq!(source.renewal(ID2), None);
        assert!(source.usage(ID2).is_some());
        assert_eq!(chain.get(&lane, "me").as_deref(), Some(FRESH));
    }
}

#[test]
fn one_refresh_token_in_main_and_a_lane_is_busy_in_both_and_renewed_by_one_only() {
    let (w, chain, _http) = expired_world("place-shared");
    let lane = service_for(LANE).unwrap();
    chain.put(LIVE_SERVICE, "me", SHARED);
    chain.put(&lane, "me", SHARED);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    for place in [None, Some(LANE.to_string())] {
        lock(&renewer.busy).insert(place.clone());
        source.sync_usage_now();
        assert!(renewer.calls().is_empty(), "{place:?} is in use");
        assert!(source.seat_busy(None) && source.seat_busy(Some(LANE)));
        lock(&renewer.busy).clear();
    }

    source.sync_usage_now();
    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![None, None], "main may try again");
    chain.put(LIVE_SERVICE, "me", &SHARED.replace("one", "two"));
    assert!(!source.seat_busy(None));
    assert!(source.seat_busy(Some(LANE)), "main used its refresh token");
    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![None, None, None]);
    chain.put(&lane, "me", EXPIRED);
    assert!(!source.seat_busy(Some(LANE)));
}

#[test]
fn nothing_is_renewed_while_the_other_place_cannot_be_read() {
    let (w, chain, _http, unread) = stuck_world("place-unread-beside");
    chain.put(LIVE_SERVICE, "me", SHARED);
    *lock(&unread.0) = vec![service_for(LANE).unwrap()];
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    source.sync_usage_now();
    assert!(renewer.calls().is_empty(), "it may hold the same login");
    lock(&unread.0).clear();
    source.sync_usage_now();
    assert!(renewer.calls().contains(&None));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    Nothing,
    Works,
    Expired,
    Refused,
    Others,
    Nameless,
    Unread,
}

const EACH: [Has; 7] = [
    Has::Nothing,
    Has::Works,
    Has::Expired,
    Has::Refused,
    Has::Others,
    Has::Nameless,
    Has::Unread,
];

impl Has {
    fn is_broken(self) -> bool {
        matches!(self, Has::Nothing | Has::Expired | Has::Refused)
    }
}

struct Desk {
    limits: Arc<ClaudeLimits>,
    store: Arc<ClaudeAccounts>,
    http: Arc<ScriptedHttp>,
    signed: AtomicUsize,
}

impl LoginDesk for Desk {
    fn check(&self, place: &Place) -> Check {
        self.limits.read_login(&place.account, &place.seat())
    }

    fn changed(&self) {}

    fn claim(&self, config_dir: Option<&str>) -> Option<Claim> {
        self.limits.claim(config_dir)
    }

    fn busy(&self, config_dir: Option<&str>) -> bool {
        self.limits.seat_busy(config_dir)
    }

    fn renew(&self, config_dir: Option<&str>) {
        self.limits.renew_seat(config_dir);
    }

    fn sign_in(&self, place: &Place) -> Result<SignInPage, Why> {
        let n = self.signed.fetch_add(1, SeqCst) + 1;
        let token = format!("signed-{n}");
        self.http.always(USAGE_URL, &token, 200, USAGE);
        let own = profile(ID2, "two@example.com");
        self.http.always(PROFILE_URL, &token, 200, &own);
        let Value::Object(login) = json!({"accessToken": token, "refreshToken": format!("r-{token}"),
            "expiresAt": 4_100_000_000_000_i64})
        else {
            return Err(Why::plain("no login"));
        };
        let (store, id, seat) = (self.store.clone(), place.account.clone(), place.seat());
        Ok(SignInPage {
            url: "page".into(),
            wait: Box::new(
                move || match store.sign_in_again(&id, &seat, &Login(login)) {
                    Ok(_) => SignedIn::Yes,
                    Err(why) => SignedIn::No(Why::plain(&format!("{why:?}"))),
                },
            ),
        })
    }

    fn open(&self, _url: &str) -> bool {
        true
    }

    fn cancel(&self) {}
}

struct NoSessions;

impl LoginSessions for NoSessions {
    fn open(&self, _place: &Place, _name: &str) -> Result<Option<String>, String> {
        Err("none here".into())
    }

    fn find(&self, _name: &str) -> Option<String> {
        None
    }

    fn used(&self, _job: &str) -> Used {
        Used::Gone
    }

    fn close(&self, _job: &str) -> bool {
        false
    }
}

struct Table {
    w: World,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    unread: Arc<Unread>,
    renewer: Arc<FakeRenewer>,
    store: Arc<ClaudeAccounts>,
    limits: Arc<ClaudeLimits>,
    logins: Arc<Logins>,
}

fn log_ins(
    w: &World,
    http: &Arc<ScriptedHttp>,
    store: &Arc<ClaudeAccounts>,
    limits: &Arc<ClaudeLimits>,
    signed: usize,
) -> Arc<Logins> {
    let desk = Arc::new(Desk {
        limits: limits.clone(),
        store: store.clone(),
        http: http.clone(),
        signed: AtomicUsize::new(signed),
    });
    let records = w.d.0.join("login-sessions");
    let logins = Logins::new(desk, Arc::new(NoSessions), w.room.clone(), records)
        .with_spawn(Arc::new(|job| {
            job();
            true
        }))
        .with_pause(Arc::new(|_| {}));
    Arc::new(logins)
}

fn refresh_of(login: &Value) -> String {
    let token = login["refreshToken"].as_str();
    token.unwrap_or_default().to_string()
}

impl Table {
    fn new(tag: &str, main: Option<Has>, lane: Option<Has>) -> Table {
        Table::renewing(tag, main, lane, |_, _| {})
    }

    fn renewing(
        tag: &str,
        main: Option<Has>,
        lane: Option<Has>,
        renew: impl Fn(&MemoryKeychain, Option<&str>) + Send + Sync + 'static,
    ) -> Table {
        let (w, chain, http, unread) = stuck_world(tag);
        chain.put(SAVED_SERVICE, ID1, &slot(ID1, "one@example.com", "1"));
        let list = json!([{"id": ID2, "email": "two@example.com", "plan": "Team"},
            {"id": ID1, "email": "one@example.com", "plan": "Team"}]);
        std::fs::write(w.d.0.join("data/daemon/accounts.json"), list.to_string()).unwrap();
        for (id, email, n) in [(ID1, "one@example.com", 1), (ID2, "two@example.com", 2)] {
            let token = format!("test-access-{n}");
            http.always(PROFILE_URL, &token, 200, &profile(id, email));
            http.always(USAGE_URL, &token, 200, USAGE);
        }
        chain.put(LIVE_SERVICE, "me", &slot(ID1, "one@example.com", "1"));
        if let Some(main) = main {
            main_is_twos(&w);
            holds(&chain, &http, LIVE_SERVICE, "main", main);
        }
        match lane {
            Some(lane) => holds(&chain, &http, &service_for(LANE).unwrap(), "lane", lane),
            None => std::fs::write(w.d.0.join("data/lanes.json"), "[]").unwrap(),
        }
        let store = w.ops.store();
        store.sync().unwrap();
        let places = [
            (main, LIVE_SERVICE.to_string()),
            (lane, service_for(LANE).unwrap()),
        ];
        *lock(&unread.0) = places
            .into_iter()
            .filter(|(has, _)| *has == Some(Has::Unread))
            .map(|(_, service)| service)
            .collect();
        let held = chain.clone();
        let renewer = FakeRenewer::new(move |dir| renew(&held, dir));
        let limits = Arc::new(over(&w, store.clone(), &renewer));
        let logins = log_ins(&w, &http, &store, &limits, 0);
        Table {
            w,
            chain,
            http,
            unread,
            renewer,
            store,
            limits,
            logins,
        }
    }

    fn restart(&mut self) {
        self.store = restarted(&self.w);
        self.limits = Arc::new(over(&self.w, self.store.clone(), &self.renewer));
        self.logins = log_ins(&self.w, &self.http, &self.store, &self.limits, 1);
    }

    fn place(&self, lane: bool) -> Place {
        Place {
            account: ID2.into(),
            lane: lane.then(|| "two".into()),
            config_dir: lane.then(|| LANE.into()),
            folder: String::new(),
        }
    }

    fn log_in(&self, lane: bool) -> Option<(State, Option<String>)> {
        let main = self.store.main_holds(ID2).then(|| self.place(false));
        let mut held: Vec<Place> = main
            .into_iter()
            .chain(lane.then(|| self.place(true)))
            .collect();
        if self.store.main_emptied(ID2) {
            held.reverse();
        }
        let mut held = held.into_iter();
        let end = self.logins.start(held.next()?, held.next());
        Some((end.state, end.lane))
    }

    fn item(&self, service: &str, account: &str) -> Value {
        let text = self.chain.get(service, account).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    fn logins_now(&self) -> [Value; 2] {
        [LIVE_SERVICE.to_string(), service_for(LANE).unwrap()]
            .map(|service| self.item(&service, "me")["claudeAiOauth"].clone())
    }

    fn saved(&self, id: &str) -> String {
        refresh_of(&self.item(SAVED_SERVICE, id)["claudeAiOauth"])
    }

    fn refresh_tokens(&self) -> BTreeSet<String> {
        let names = self.chain.names().into_iter();
        names
            .map(|(service, account)| self.item(&service, &account))
            .map(|item| refresh_of(&item["claudeAiOauth"]))
            .filter(|token| !token.is_empty())
            .collect()
    }
}

fn holds(chain: &MemoryKeychain, http: &ScriptedHttp, service: &str, at: &str, has: Has) {
    let token = format!("{at}-{has:?}").to_lowercase();
    let expires = match has {
        Has::Expired => 1000,
        _ => 4_000_000_000_000_i64,
    };
    let item = match has {
        Has::Nothing => json!({"mcpOAuth": {"m": 1}}),
        _ => json!({"mcpOAuth": {"m": 1}, "claudeAiOauth": {"accessToken": token,
            "refreshToken": format!("r-{token}"), "expiresAt": expires}}),
    };
    chain.put(service, "me", &item.to_string());
    let (two, one) = (
        profile(ID2, "two@example.com"),
        profile(ID1, "one@example.com"),
    );
    let ((usage, numbers), (whose, body)) = match has {
        Has::Refused => ((401, "{}"), (401, "{}")),
        Has::Others => ((200, OTHERS_USAGE), (200, one.as_str())),
        Has::Nameless => ((200, OTHERS_USAGE), (429, "")),
        _ => ((200, USAGE), (200, two.as_str())),
    };
    http.always(USAGE_URL, &token, usage, numbers);
    http.always(PROFILE_URL, &token, whose, body);
}

fn try_places(main: Option<Has>, lane: Option<Has>) {
    let at = format!("{main:?}-{lane:?}").replace(['(', ')'], "");
    let mut t = Table::new(&format!("table-{at}"), main, lane);
    let in_main = main.filter(|has| *has != Has::Others);
    let signed_in = in_main.is_some_and(|has| has != Has::Nothing);
    let active = t.store.snapshot().active;
    assert_eq!(active.as_deref() == Some(ID2), signed_in, "{at}");
    let (before, copy, had) = (t.logins_now(), t.saved(ID2), t.refresh_tokens());
    let Some((state, lane_named)) = t.log_in(lane.is_some()) else {
        assert!(in_main.is_none() && lane.is_none(), "{at}");
        return;
    };
    let lane_first = in_main == Some(Has::Nothing) && lane.is_some_and(Has::is_broken);
    let fix_main = !lane_first && in_main.is_some_and(Has::is_broken);
    let fix_lane = !fix_main && lane.is_some_and(Has::is_broken);
    let held = || in_main.into_iter().chain(lane);
    let good = fix_main || fix_lane || held().all(|has| has == Has::Works);
    let wanted = if good { State::SignedIn } else { State::Failed };
    assert_eq!(state, wanted, "{at}");
    let after = t.logins_now();
    let mut replaced = BTreeSet::new();
    for (n, fixed) in [fix_main, fix_lane].into_iter().enumerate() {
        if fixed {
            assert_eq!(after[n]["refreshToken"], "r-signed-1", "{at}");
            assert_eq!(lane_named.is_some(), n == 1, "{at}");
            replaced.extend([refresh_of(&before[n]), copy.clone()]);
        } else {
            assert_eq!(after[n], before[n], "{at}: the other place stays");
        }
    }
    let refresh = after.each_ref().map(|l| l["refreshToken"].as_str());
    assert!(refresh[0].is_none() || refresh[0] != refresh[1], "{at}");
    let list = t.store.saved_list();
    assert!(list.iter().all(|a| !a.needs_login), "{at}");

    lock(&t.unread.0).clear();
    for restarted in [false, true] {
        if restarted {
            t.restart();
        }
        t.limits.sync_usage_now();
        let now = t.refresh_tokens();
        let gone: Vec<&String> = had.difference(&now).collect();
        assert!(
            gone.iter().all(|token| replaced.contains(*token)),
            "{at}: {gone:?}"
        );
        assert_eq!(t.logins_now(), after, "{at}: {restarted}");
        assert!(!t.saved(ID2).contains("others"), "{at}: {}", t.saved(ID2));
        let numbers = t.limits.usage(ID2).and_then(|u| u.session);
        assert_ne!(numbers.map(|n| n.percent), Some(88.0), "{at}");
        let works = |has: Option<Has>, fixed| fixed || has.is_none_or(|h| h == Has::Works);
        if works(in_main, fix_main) && works(lane, fix_lane) {
            assert_eq!(t.limits.paused(ID2), None, "{at}");
            assert_eq!(t.limits.usage_error(ID2), None, "{at}");
        }
    }
    if fix_main && lane.is_some_and(Has::is_broken) {
        t.restart();
        let again = t.log_in(true).map(|(state, _)| state);
        assert_eq!(again, Some(State::SignedIn), "{at}");
        let last = t.logins_now();
        assert_eq!(last[0], after[0], "{at}: main keeps its new login");
        assert_eq!(last[1]["refreshToken"], "r-signed-2", "{at}");
    }
    if lane_first {
        assert_eq!(t.log_in(true), Some((State::SignedIn, None)), "{at}");
        let last = t.logins_now();
        assert_eq!(last[1], after[1], "{at}: the lane keeps its new login");
        assert!(last[0]["refreshToken"].is_string(), "{at}");
    }
}

#[test]
fn log_in_repairs_the_broken_place_for_every_mix_of_main_and_lane() {
    let both = EACH
        .into_iter()
        .map(|main| EACH.map(|lane| (Some(main), Some(lane))));
    let alone = [
        EACH.map(|has| (Some(has), None)),
        EACH.map(|has| (None, Some(has))),
    ];
    let rows: Vec<[(Option<Has>, Option<Has>); 7]> = both.chain(alone).collect();
    std::thread::scope(|scope| {
        for row in rows {
            scope.spawn(move || {
                for (main, lane) in row {
                    try_places(main, lane);
                }
            });
        }
    });
}

#[test]
fn log_in_for_a_refresh_token_in_two_places_opens_the_page_and_renews_neither() {
    let t = Table::new("shared-run", Some(Has::Expired), Some(Has::Expired));
    let lane = service_for(LANE).unwrap();
    let main = t.item(LIVE_SERVICE, "me");
    t.chain.put(&lane, "me", &main.to_string());
    assert_eq!(t.log_in(true), Some((State::SignedIn, None)));
    assert!(t.renewer.calls().is_empty(), "the lane may still use it");
    let [now, other] = t.logins_now();
    assert_eq!(now["refreshToken"], "r-signed-1");
    assert_eq!(other, main["claudeAiOauth"]);
    assert_eq!(t.log_in(true), Some((State::SignedIn, Some("two".into()))));
    assert_eq!(t.renewer.calls(), vec![Some(LANE.to_string())]);
}

#[test]
fn a_login_claude_code_renews_for_log_in_changes_its_own_place_only() {
    for lane_run in [false, true] {
        let (main, lane) = match lane_run {
            true => (Has::Works, Has::Expired),
            false => (Has::Expired, Has::Works),
        };
        let tag = format!("renewed-{lane_run}");
        let t = Table::renewing(&tag, Some(main), Some(lane), |chain, dir| {
            let service = dir.map_or(LIVE_SERVICE.to_string(), |dir| service_for(dir).unwrap());
            chain.put(&service, "me", FRESH_TWO);
        });
        t.http.always(USAGE_URL, "fresh-two", 200, USAGE);
        let (before, had) = (t.logins_now(), t.refresh_tokens());
        let named = lane_run.then(|| "two".to_string());
        assert_eq!(t.log_in(true), Some((State::SignedIn, named)));
        let (own, other) = (usize::from(lane_run), usize::from(!lane_run));
        let after = t.logins_now();
        assert_eq!(after[own]["accessToken"], "fresh-two");
        assert_eq!(after[other], before[other]);
        let now = t.refresh_tokens();
        let gone: Vec<&String> = had.difference(&now).collect();
        assert_eq!(gone, [&refresh_of(&before[own])], "the renewed one");
    }
}

#[test]
fn a_main_login_lost_while_log_in_ran_keeps_its_reason_and_log_in_when_the_sign_in_fails() {
    let empty = json!({"claudeAiOauth": {"accessToken": "", "refreshToken": ""}});
    for (n, lost) in [json!({"mcpOAuth": {"m": 1}}), empty].iter().enumerate() {
        let mut t = Table::new(&format!("lost-{n}"), Some(Has::Expired), None);
        t.limits.sync_usage();
        assert!(t.limits.paused(ID2).is_some());
        t.chain.put(LIVE_SERVICE, "me", &lost.to_string());
        let seen = t.limits.read_login(ID2, &LoginSeat::Main);
        assert_eq!(seen, Check::Expired);
        for restarted in [false, true] {
            if restarted {
                t.restart();
            }
            t.limits.sync_usage();
            assert!(t.limits.paused(ID2).is_some(), "{n}: {restarted}");
            t.limits.recheck_logins();
            t.limits.sync_usage_now();
            assert!(t.limits.paused(ID2).is_some(), "{n}: {restarted}");
            let why = t.limits.usage_error(ID2).unwrap_or_default();
            assert!(why.starts_with("Its login has expired."), "{why}");
        }
        assert_eq!(t.log_in(false), Some((State::SignedIn, None)));
        assert_eq!(t.limits.paused(ID2), None);
        assert_eq!(t.logins_now()[0]["refreshToken"], "r-signed-2");
    }
}

#[test]
fn an_emptied_main_login_keeps_the_pause_although_another_copy_still_works() {
    for lane in [None, Some(Has::Works)] {
        let tag = format!("lost-works-{}", lane.is_some());
        let t = Table::new(&tag, Some(Has::Expired), lane);
        t.limits.sync_usage();
        assert!(t.limits.paused(ID2).is_some());
        t.chain.put(LIVE_SERVICE, "me", r#"{"mcpOAuth":{"m":1}}"#);
        let saved = slot(ID2, "two@example.com", "2");
        t.chain.put(SAVED_SERVICE, ID2, &saved);
        t.limits.sign_in_failed(ID2);
        t.limits.sync_usage_now();
        let read = t.limits.usage(ID2).is_some();
        assert!(read, "{lane:?}: the copy that works is still read");
        let renewed = t.renewer.calls();
        assert!(renewed.is_empty(), "{lane:?}: it works: {renewed:?}");
        let asked = usage_reads(&t.http);
        for _ in 0..3 {
            t.limits.recheck_logins();
        }
        assert_eq!(usage_reads(&t.http), asked, "{lane:?}: not on every tick");
        assert!(t.limits.paused(ID2).is_some(), "{lane:?}");
        assert_eq!(t.limits.renewal(ID2), Some(RenewState::Failed), "{lane:?}");
        let why = t.limits.usage_error(ID2).unwrap_or_default();
        assert!(why.starts_with("Its login has expired."), "{lane:?}: {why}");

        assert_eq!(t.log_in(false), Some((State::SignedIn, None)));
        assert_eq!(t.limits.paused(ID2), None, "{lane:?}");
        assert_eq!(t.limits.usage_error(ID2), None, "{lane:?}");
    }
}
