use super::tests_safe::stuck_world;
use super::tests_support::*;
use super::*;
use crate::lanes::service_for;
use crate::sessions::Lane;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const NOT_SAVED: &str = "login couldn't be saved (it may be signed in to another account)";
const WAY_OUT: &str = "Use Log In on that account, or run /login in the lane.";

fn world(tag: &str) -> World {
    let w = World::new(tag);
    fill(&w);
    w
}

fn fill(w: &World) {
    w.signed_in(1, 1);
    for n in 1..=3 {
        w.saved(n, 1, LATER);
    }
    is_of(w, 1, 1);
}

fn token(n: u8, v: u8) -> String {
    format!("test-access-{n}-{v}")
}

fn answers(w: &World, token: &str, status: u16, body: &str) {
    w.http.always(PROFILE_URL, token, status, body);
}

fn is_of(w: &World, n: u8, v: u8) {
    answers(w, &token(n, v), 200, &profile_body(n));
}

fn holds(w: &World, service: &str, oauth: Value) {
    let item = json!({"claudeAiOauth": oauth, "mcpOAuth": {"m": 1}});
    w.chain.put(service, "me", &item.to_string());
}

fn lane(w: &World, n: u8) -> (Lane, String) {
    let lane = w.store.open_lane(&id(n)).unwrap();
    let service = service_for(&lane.path).unwrap();
    (lane, service)
}

fn names(lane: &Lane, n: u8) {
    let config = json!({"oauthAccount": oauth_account(n)}).to_string();
    std::fs::write(
        std::path::Path::new(&lane.path).join(".claude.json"),
        config,
    )
    .unwrap();
}

fn seat(lane: &Lane) -> LoginSeat {
    LoginSeat::Lane(lane.name.clone())
}

fn login(n: u8, v: u8, expires: i64) -> Login {
    match oauth(n, v, expires) {
        Value::Object(map) => Login(map),
        _ => Login::default(),
    }
}

fn refresh_in(w: &World, service: &str) -> String {
    let item: Value = serde_json::from_str(&w.chain.get(service, "me").unwrap_or_default())
        .unwrap_or(Value::Null);
    refresh(&item)
}

fn refresh(item: &Value) -> String {
    item["claudeAiOauth"]["refreshToken"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn saved_names(w: &World) -> Vec<String> {
    let names = w.chain.names().into_iter();
    let mut saved: Vec<String> = names
        .filter(|(service, _)| service == SAVED_SERVICE)
        .map(|(_, account)| account)
        .collect();
    saved.sort();
    saved
}

#[test]
fn a_profile_that_cannot_be_read_leaves_the_name_in_the_config_and_blocks_no_switch() {
    for status in [0, 429, 503] {
        let w = world(&format!("owner-config-{status}"));
        holds(&w, LIVE_SERVICE, oauth(1, 5, LATER + 1000));
        answers(&w, &token(1, 5), status, "");
        assert_eq!(w.store.sync().unwrap().active, Some(id(1)), "{status}");
        assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-5", "{status}");
        w.store.switch_to(&id(2)).unwrap();
        w.store.switch_to(&id(1)).unwrap();
        assert_eq!(refresh(&w.live_item()), "test-refresh-1-5", "{status}");
    }
}

#[test]
fn an_expired_main_login_is_saved_and_comes_back_and_a_login_has_no_third_place() {
    let w = world("owner-back");
    w.saved(1, 1, NOW - 5_000);
    holds(&w, LIVE_SERVICE, oauth(1, 5, NOW - 1));
    w.store.switch_to(&id(2)).unwrap();
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-5");
    assert_eq!(saved_names(&w), [id(1), id(2), id(3)]);
    w.store.switch_to(&id(1)).unwrap();
    assert_eq!(refresh(&w.live_item()), "test-refresh-1-5");
    assert_eq!(w.token_requests(), 0);
}

#[test]
fn an_expired_lane_login_goes_back_to_its_own_copy_when_the_lane_closes() {
    let w = world("owner-lane-own");
    let (two, service) = lane(&w, 2);
    w.saved(2, 1, NOW - 5_000);
    holds(&w, &service, oauth(2, 5, NOW - 1));
    assert!(w.store.close_lane(&two.name).unwrap());
    assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-5");
    assert_eq!(saved_names(&w), [id(1), id(2), id(3)]);
}

#[test]
fn a_dead_lane_login_that_names_another_account_is_never_written_over_this_ones_copy() {
    for (named, restarted) in [(true, false), (true, true), (false, false)] {
        let w = world(&format!("owner-lane-other-{named}-{restarted}"));
        let (two, service) = lane(&w, 2);
        holds(&w, &service, oauth(3, 7, LATER + 1000));
        is_of(&w, 3, 7);
        if named {
            names(&two, 3);
        } else {
            let whose = w.store.whose(&id(2), &Secret::new(token(3, 7).as_str()));
            assert!(matches!(whose, SeatLogin::Other { .. }), "{whose:?}");
        }
        let before = [w.saved_item(2), w.saved_item(3)];
        assert!(!w.store.sync_lane_login(&id(2)).unwrap(), "while it works");
        w.clock.store(LATER + 2000, Ordering::SeqCst);
        let again = w.restarted();
        let store = if restarted { &again } else { &w.store };
        assert!(!store.sync_lane_login(&id(2)).unwrap());
        let closed = store.close_lane(&two.name).map_err(|e| e.0);
        if named {
            assert!(closed.unwrap_err().contains(NOT_SAVED), "{restarted}");
            assert_eq!(refresh_in(&w, &service), "test-refresh-3-7");
        } else {
            assert_eq!(closed, Ok(true), "proven to be another's");
        }
        assert_eq!([w.saved_item(2), w.saved_item(3)], before);
    }
}

#[test]
fn a_lane_login_proven_to_be_its_own_goes_back_whatever_an_old_config_says() {
    let w = world("owner-lane-old-config");
    let (two, service) = lane(&w, 2);
    names(&two, 3);
    holds(&w, &service, oauth(2, 7, LATER + 1000));
    is_of(&w, 2, 7);
    let whose = w.store.whose(&id(2), &Secret::new(token(2, 7).as_str()));
    assert_eq!(whose, SeatLogin::Own);
    w.clock.store(LATER + 2000, Ordering::SeqCst);
    assert!(w.store.close_lane(&two.name).unwrap());
    assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-7");
}

#[test]
fn a_main_login_proven_to_be_another_accounts_is_no_longer_saved_for_the_one_in_the_config() {
    for restarted in [false, true] {
        let w = world(&format!("owner-main-other-{restarted}"));
        w.store.sync().unwrap();
        holds(&w, LIVE_SERVICE, oauth(2, 9, LATER + 1000));
        answers(&w, &token(2, 9), 429, "");
        assert_eq!(w.store.sync().unwrap().active, Some(id(1)));
        is_of(&w, 2, 9);
        w.saved(1, 1, LATER);
        let again = w.restarted();
        let store = if restarted { &again } else { &w.store };
        let whose = store.whose(&id(1), &Secret::new(token(2, 9).as_str()));
        assert!(matches!(whose, SeatLogin::Other { .. }), "{whose:?}");
        assert_eq!(store.sync().unwrap().active, Some(id(2)));
        assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-1");
        assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9");
    }
}

#[test]
fn a_place_whose_login_the_server_refused_takes_the_new_login() {
    let w = world("owner-refused");
    let (two, service) = lane(&w, 2);
    holds(&w, &service, oauth(2, 5, LATER));
    answers(&w, &token(2, 5), 401, "{}");
    is_of(&w, 2, 9);
    w.store
        .sign_in_again(&id(2), &seat(&two), &login(2, 9, LATER))
        .unwrap();
    assert_eq!(refresh_in(&w, &service), "test-refresh-2-9");

    holds(&w, LIVE_SERVICE, oauth(1, 5, LATER));
    answers(&w, &token(1, 5), 401, "{}");
    is_of(&w, 1, 9);
    w.store
        .sign_in_again(&id(1), &LoginSeat::Main, &login(1, 9, LATER))
        .unwrap();
    assert_eq!(refresh(&w.live_item()), "test-refresh-1-9");
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-9");
}

#[test]
fn a_lane_is_signed_in_again_while_the_main_login_cannot_be_read() {
    let (w, stuck) = stuck_world("owner-main-stuck");
    fill(&w);
    let (two, service) = lane(&w, 2);
    holds(&w, &service, oauth(2, 1, NOW - 1));
    is_of(&w, 2, 9);
    is_of(&w, 1, 9);
    stuck.set(Some(("find-generic-password", LIVE_SERVICE.to_string())));
    w.store
        .sign_in_again(&id(2), &seat(&two), &login(2, 9, LATER))
        .unwrap();
    assert_eq!(refresh_in(&w, &service), "test-refresh-2-9");
    let live = w.live_item();
    let main = w
        .store
        .sign_in_again(&id(1), &LoginSeat::Main, &login(1, 9, LATER));
    assert!(main.is_err());
    assert_eq!(w.live_item(), live);
}

#[test]
fn a_sign_in_writes_its_place_and_the_saved_copy_and_a_restart_reads_the_same() {
    for lane_run in [false, true] {
        let w = world(&format!("owner-one-place-{lane_run}"));
        let (two, service) = lane(&w, 2);
        w.signed_in(2, 5);
        is_of(&w, 2, 5);
        is_of(&w, 2, 9);
        holds(&w, LIVE_SERVICE, oauth(2, 5, NOW - 1));
        w.store.sync().unwrap();
        holds(&w, &service, oauth(2, 7, NOW - 1));
        let place = if lane_run {
            seat(&two)
        } else {
            LoginSeat::Main
        };
        w.store
            .sign_in_again(&id(2), &place, &login(2, 9, LATER))
            .unwrap();
        assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9");
        let wanted = match lane_run {
            true => ["test-refresh-2-5", "test-refresh-2-9"],
            false => ["test-refresh-2-9", "test-refresh-2-7"],
        };
        let places = || [refresh(&w.live_item()), refresh_in(&w, &service)];
        assert_eq!(places(), wanted);

        let again = w.restarted();
        assert!(again.main_holds(&id(2)), "nobody has asked it to sync yet");
        assert!(!again.main_holds(&id(1)));
        assert_eq!(again.sync().unwrap().active, Some(id(2)));
        assert_eq!(places(), wanted);
        assert_eq!(w.token_requests(), 0);
    }
}

#[test]
fn a_lane_that_takes_over_mains_account_gets_the_login_main_really_had() {
    let w = world("owner-swap");
    let (two, service) = lane(&w, 2);
    w.saved(1, 1, NOW - 5_000);
    holds(&w, LIVE_SERVICE, oauth(1, 5, NOW - 1));
    w.store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();
    assert_eq!(w.store.lanes()[0].account_id, id(1), "{}", two.name);
    assert_eq!(refresh_in(&w, &service), "test-refresh-1-5");
    assert_eq!(refresh(&w.live_item()), "test-refresh-2-1");
}

#[test]
fn main_takes_the_login_a_lane_really_had_and_not_its_older_copy() {
    let w = world("owner-swap-main");
    let (_, service) = lane(&w, 2);
    w.saved(2, 1, NOW - 5_000);
    holds(&w, &service, oauth(2, 5, NOW - 1));
    w.store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();
    assert_eq!(refresh(&w.live_item()), "test-refresh-2-5");
    assert_eq!(refresh_in(&w, &service), "test-refresh-1-1");
}

#[test]
fn main_never_takes_the_login_of_another_account_that_signed_in_to_the_lane() {
    for named in [false, true] {
        let w = world(&format!("owner-swap-other-{named}"));
        let (two, service) = lane(&w, 2);
        w.saved(2, 1, NOW - 5_000);
        holds(&w, &service, oauth(3, 7, LATER + 1000));
        is_of(&w, 3, 7);
        if named {
            names(&two, 3);
        } else {
            w.store.whose(&id(2), &Secret::new(token(3, 7).as_str()));
        }
        w.clock.store(LATER + 2000, Ordering::SeqCst);
        let swapped = w.store.switch_swapping(&id(2), None, &SwitchWhy::USER);
        let main = match named {
            true => "test-refresh-1-1",
            false => "test-refresh-2-1",
        };
        assert_eq!(swapped.is_ok(), !named);
        assert_eq!(refresh(&w.live_item()), main);
    }
}

#[test]
fn a_lanes_own_newer_login_under_an_old_name_is_neither_saved_nor_dropped_until_it_works() {
    type Leave = fn(&ClaudeAccounts, &str) -> Result<(), AccountError>;
    let ways: [(&str, Leave); 3] = [
        ("close", |store, lane| store.close_lane(lane).map(|_| ())),
        ("switch", |store, lane| {
            store.switch_lane(lane, &id(3)).map(|_| ())
        }),
        ("swap", |store, _| {
            let swapped = store.switch_swapping(&id(2), None, &SwitchWhy::USER);
            swapped.map(|_| ())
        }),
    ];
    let long = LATER + 90_000_000;
    for (way, leave) in ways {
        let w = world(&format!("owner-old-name-{way}"));
        w.saved(3, 1, long);
        let (two, service) = lane(&w, 2);
        names(&two, 3);
        holds(&w, &service, oauth(2, 7, LATER + 1000));
        w.clock.store(LATER + 2000, Ordering::SeqCst);
        let store = w.restarted();
        let places = || [w.live_item(), w.saved_item(2), w.saved_item(3)];
        let before = places();
        let refused = leave(&store, &two.name).map_err(|e| e.0).unwrap_err();
        assert!(refused.contains(NOT_SAVED), "{way}");
        assert!(refused.ends_with(WAY_OUT), "{way}: {refused}");
        assert_eq!(refresh_in(&w, &service), "test-refresh-2-7", "{way}");
        assert_eq!(places(), before, "{way}");
        assert_eq!(store.lanes()[0].account_id, id(2), "{way}");

        holds(&w, &service, oauth(2, 9, long));
        is_of(&w, 2, 9);
        leave(&store, &two.name).unwrap();
        assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9", "{way}");
    }
}

#[test]
fn one_refresh_token_in_two_places_is_noticed_and_only_its_first_renewer_goes_on() {
    let (w, stuck) = stuck_world("owner-shared");
    fill(&w);
    let (two, service) = lane(&w, 2);
    let dir = Some(two.path.as_str());
    let alone = Ok(Sharing::default());
    assert_eq!(w.store.sharing(None), alone);
    assert_eq!(w.store.sharing(dir), alone);
    holds(&w, &service, oauth(1, 1, LATER));
    let with = |places: Vec<Option<String>>, spent| Ok(Sharing { places, spent });
    assert_eq!(
        w.store.sharing(None),
        with(vec![Some(two.path.clone())], false)
    );
    assert_eq!(w.store.sharing(dir), with(vec![None], false));

    w.store.renews_in(None);
    w.store.renews_in(dir);
    assert_eq!(
        w.store.sharing(None),
        with(vec![Some(two.path.clone())], false)
    );
    assert_eq!(w.store.sharing(dir), with(vec![None], true));
    holds(&w, LIVE_SERVICE, oauth(1, 5, LATER));
    assert_eq!(w.store.sharing(None), alone);
    assert_eq!(w.store.sharing(dir), with(vec![], true));

    stuck.set(Some(("find-generic-password", service)));
    assert!(w.store.sharing(None).is_err(), "not known");
}
