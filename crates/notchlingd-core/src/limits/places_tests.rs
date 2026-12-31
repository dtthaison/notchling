use super::renew_tests::{
    expired_over, expired_world, source, ticking, usage_reads, FakeRenewer, EXPIRED, FRESH,
    FRESH_TWO, LANE, USAGE,
};
use super::*;
use crate::accounts_login::{
    LoginDesk, LoginSessions, Logins, Place, SignInPage, SignedIn, State, Used,
};
use crate::accounts_ops_tests::{profile, slot, World, ID1, ID2};
use notchling_engine::accounts::claude::{LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::accounts::keychain::{KeychainError, SecurityOutput, SecurityRunner};
use notchling_engine::accounts::Login;
use notchling_engine::lanes::service_for;
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};

const OTHERS_USAGE: &str = r#"{"five_hour":{"utilization":88.0}}"#;
const ONE_NAMES_TWO: &str = r#"{"oauthAccount": {"accountUuid": "a2a2", "organizationUuid": "0202", "emailAddress": "two@example.com"}}"#;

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
fn a_saved_copy_with_another_accounts_login_gives_no_numbers() {
    let (w, chain, http, _) = stuck_world("place-saved-other");
    std::fs::write(w.d.0.join("data/lanes.json"), "[]").unwrap();
    let wrong = json!({"claudeAiOauth": {"accessToken": "others", "refreshToken": "r-others"},
        "oauthAccount": {"accountUuid": "a2a2", "organizationUuid": "0202"}});
    chain.put(SAVED_SERVICE, ID2, &wrong.to_string());
    http.always(USAGE_URL, "others", 200, OTHERS_USAGE);
    http.always(PROFILE_URL, "others", 200, &profile(ID1, "one@example.com"));
    let clock = Arc::new(AtomicU64::new(1_800_000_000));
    let source = seconds(&clock, &w);
    source.sync_usage_now();
    assert_eq!(source.usage(ID2), None);
    let list = w.ops.store().saved_list();
    assert!(list.iter().any(|a| a.id == ID2 && a.needs_login));
}

#[test]
fn refresh_renews_a_main_login_its_lane_hides_and_pauses_when_it_cannot() {
    let (w, chain, http) = expired_world("place-hidden");
    let lane = service_for(LANE).unwrap();
    main_is_twos(&w);
    chain.put(&lane, "me", FRESH);
    http.always(USAGE_URL, "fresh", 200, USAGE);
    http.always(USAGE_URL, "fresh-two", 200, USAGE);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    source.sync_usage();
    assert_eq!(source.paused(ID2), None, "the lane's login reads");

    source.sync_usage_now();
    assert_eq!(renewer.calls(), vec![None], "only the broken place");
    assert!(source.paused(ID2).is_some(), "main needs a Log In");
    assert_eq!(source.renewal(ID2), Some(RenewState::Failed));
    assert!(source.usage(ID2).is_some());
    let reads = usage_reads(&http);
    source.recheck_logins();
    assert!(source.paused(ID2).is_some());
    assert_eq!(usage_reads(&http), reads, "the limits are known");

    chain.put(LIVE_SERVICE, "me", FRESH_TWO);
    source.recheck_logins();
    assert_eq!(source.paused(ID2), None);
    assert_eq!(source.renewal(ID2), None);
}

#[test]
fn one_refresh_token_in_main_and_a_lane_is_never_renewed_from_either() {
    let (w, chain, _http) = expired_world("place-shared");
    let both = r#"{"claudeAiOauth":{"accessToken":"old","refreshToken":"one","expiresAt":1000}}"#;
    main_is_twos(&w);
    chain.put(LIVE_SERVICE, "me", both);
    chain.put(&service_for(LANE).unwrap(), "me", both);
    let renewer = FakeRenewer::new(|_| {});
    let source = source(&w, &renewer);
    source.sync_usage_now();
    assert!(source.seat_busy(None) && source.seat_busy(Some(LANE)));
    assert!(renewer.calls().is_empty());
    chain.put(LIVE_SERVICE, "me", EXPIRED);
    assert!(!source.seat_busy(None) && !source.seat_busy(Some(LANE)));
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
    unread: Arc<Unread>,
    renewer: Arc<FakeRenewer>,
    limits: Arc<ClaudeLimits>,
    logins: Arc<Logins>,
}

impl Table {
    fn new(tag: &str, main: Option<Has>, lane: Option<Has>) -> Table {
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
        w.ops.store().sync().unwrap();
        let places = [
            (main, LIVE_SERVICE.to_string()),
            (lane, service_for(LANE).unwrap()),
        ];
        *lock(&unread.0) = places
            .into_iter()
            .filter(|(has, _)| *has == Some(Has::Unread))
            .map(|(_, service)| service)
            .collect();
        let renewer = FakeRenewer::new(|_| {});
        let limits = Arc::new(source(&w, &renewer));
        let desk = Arc::new(Desk {
            limits: limits.clone(),
            store: w.ops.store(),
            http: http.clone(),
            signed: AtomicUsize::new(0),
        });
        let records = w.d.0.join("login-sessions");
        let logins = Logins::new(desk, Arc::new(NoSessions), w.room.clone(), records)
            .with_spawn(Arc::new(|job| {
                job();
                true
            }))
            .with_pause(Arc::new(|_| {}));
        Table {
            w,
            chain,
            unread,
            renewer,
            limits,
            logins: Arc::new(logins),
        }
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
        let main = self.w.ops.store().snapshot().active.as_deref() == Some(ID2);
        let main = main.then(|| self.place(false));
        let mut held = main.into_iter().chain(lane.then(|| self.place(true)));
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
    let t = Table::new(&format!("table-{at}"), main, lane);
    let in_main = main.filter(|has| !matches!(has, Has::Nothing | Has::Others));
    let active = t.w.ops.store().snapshot().active;
    assert_eq!(active.as_deref() == Some(ID2), in_main.is_some(), "{at}");
    let before = t.logins_now();
    let Some((state, lane_named)) = t.log_in(lane.is_some()) else {
        assert!(in_main.is_none() && lane.is_none(), "{at}");
        return;
    };
    let fix_main = in_main.is_some_and(Has::is_broken);
    let fix_lane = !fix_main && lane.is_some_and(Has::is_broken);
    let held = || in_main.into_iter().chain(lane);
    let good = fix_main || fix_lane || held().all(|has| has == Has::Works);
    let wanted = if good { State::SignedIn } else { State::Failed };
    assert_eq!(state, wanted, "{at}");
    let after = t.logins_now();
    for (n, fixed) in [fix_main, fix_lane].into_iter().enumerate() {
        if fixed {
            assert_eq!(after[n]["refreshToken"], "r-signed-1", "{at}");
            assert_eq!(lane_named.is_some(), n == 1, "{at}");
        } else {
            assert_eq!(after[n], before[n], "{at}: the other place stays");
        }
    }
    let refresh = after.each_ref().map(|l| l["refreshToken"].as_str());
    assert!(refresh[0].is_none() || refresh[0] != refresh[1], "{at}");

    let saved = |id: &str| {
        let login = &t.item(SAVED_SERVICE, id)["claudeAiOauth"]["accessToken"];
        login.as_str().unwrap_or_default().to_string()
    };
    let own = [
        "test-access-2",
        "main-works",
        "main-unread",
        "lane-works",
        "signed-1",
    ];
    assert!(own.contains(&saved(ID2).as_str()), "{at}: {}", saved(ID2));
    let ones = ["test-access-1", "main-others"];
    assert!(ones.contains(&saved(ID1).as_str()), "{at}: {}", saved(ID1));
    let list = t.w.ops.store().saved_list();
    assert!(list.iter().all(|a| !a.needs_login), "{at}");

    lock(&t.unread.0).clear();
    t.limits.sync_usage_now();
    let numbers = t.limits.usage(ID2).and_then(|u| u.session);
    assert_ne!(numbers.map(|n| n.percent), Some(88.0), "{at}");
    let works = |has: Option<Has>, fixed| fixed || has.is_none_or(|h| h == Has::Works);
    if works(in_main, fix_main) && works(lane, fix_lane) {
        assert_eq!(t.limits.paused(ID2), None, "{at}");
        assert_eq!(t.limits.usage_error(ID2), None, "{at}");
    }
    if fix_main && lane.is_some_and(Has::is_broken) {
        let again = t.log_in(true).map(|(state, _)| state);
        assert_eq!(again, Some(State::SignedIn), "{at}");
        let last = t.logins_now();
        assert_eq!(last[0], after[0], "{at}: main keeps its new login");
        assert_eq!(last[1]["refreshToken"], "r-signed-2", "{at}");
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
