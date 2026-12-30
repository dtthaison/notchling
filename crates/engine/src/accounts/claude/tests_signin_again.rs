use super::tests_support::*;
use super::*;
use crate::lanes::service_for;
use crate::sessions::Lane;
use serde_json::{json, Value};

fn world(tag: &str) -> World {
    let w = World::new(tag);
    w.signed_in(1, 1);
    w.saved(1, 1, LATER);
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w
}

fn fresh(n: u8, v: u8) -> Login {
    let Value::Object(map) = oauth(n, v, LATER) else {
        return Login::default();
    };
    Login(map)
}

fn lane_of(w: &World, n: u8) -> (Lane, String) {
    let lane = w.store.open_lane(&id(n)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(n, 1, NOW - 1), "mcpOAuth": {"m": 1}}).to_string(),
    );
    (lane, service)
}

fn item(w: &World, service: &str) -> Value {
    serde_json::from_str(&w.chain.get(service, "me").unwrap_or_default()).unwrap_or(Value::Null)
}

#[test]
fn a_lane_account_signed_in_again_gets_the_new_login_in_its_lane_only() {
    let w = world("again-lane");
    let (_, service) = lane_of(&w, 2);
    let live = w.live_item();
    let config = w.config_text();
    let before = switched(&w.sink).len();
    w.answers_profile(2);
    let account = w.store.sign_in_again(&id(2), &fresh(2, 9)).unwrap();
    assert_eq!(account.id, id(2));
    assert!(!account.needs_login);
    let after = item(&w, &service);
    assert_eq!(after["claudeAiOauth"]["accessToken"], "test-access-2-9");
    assert_eq!(after["mcpOAuth"], json!({"m": 1}));
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-9"
    );
    assert_eq!(w.live_item(), live, "the main login is not touched");
    assert_eq!(w.config_text(), config);
    assert_eq!(w.token_requests(), 0);
    assert_eq!(switched(&w.sink).len(), before);
}

#[test]
fn the_main_login_signed_in_again_changes_only_its_login_and_oauth_account() {
    let w = world("again-main");
    w.chain.put(
        LIVE_SERVICE,
        "me",
        &json!({"claudeAiOauth": oauth(1, 1, NOW - 1), "mcpOAuth": {"m": 2}}).to_string(),
    );
    w.answers_profile(1);
    w.store.sync().unwrap();
    let before = switched(&w.sink).len();
    w.store.sign_in_again(&id(1), &fresh(1, 9)).unwrap();
    let live = w.live_item();
    assert_eq!(live["claudeAiOauth"]["accessToken"], "test-access-1-9");
    assert_eq!(live["mcpOAuth"], json!({"m": 2}));
    let config = w.config_text();
    assert!(config.contains("\"numStartups\": 4"), "{config}");
    assert!(config.contains(&email(1)));
    assert_eq!(switched(&w.sink).len(), before);
}

#[test]
fn a_sign_in_as_another_account_is_refused_and_writes_nothing() {
    let w = world("again-wrong");
    let (_, service) = lane_of(&w, 2);
    let lane_before = item(&w, &service);
    let (live, two, three) = (w.live_item(), w.saved_item(2), w.saved_item(3));
    w.answers_profile(3);
    let refused = w.store.sign_in_again(&id(2), &fresh(3, 9)).unwrap_err();
    assert_eq!(
        refused,
        SignInError::OtherAccount {
            got: email(3),
            wanted: email(2),
        }
    );
    assert_eq!(item(&w, &service), lane_before);
    assert_eq!(w.live_item(), live);
    assert_eq!(w.saved_item(2), two);
    assert_eq!(w.saved_item(3), three);
}

#[test]
fn a_lane_that_now_holds_another_accounts_working_login_is_left_alone() {
    let w = world("again-taken");
    let (_, service) = lane_of(&w, 2);
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(3, 4, LATER)}).to_string(),
    );
    w.store.sync().unwrap();
    w.answers_profile(2);
    w.http.answer(PROFILE_URL, 200, &profile_body(3));
    let lane_before = item(&w, &service);
    assert!(w.store.sign_in_again(&id(2), &fresh(2, 9)).is_err());
    assert_eq!(item(&w, &service), lane_before);
}

#[test]
fn a_login_that_works_again_clears_the_signed_out_mark() {
    let w = world("again-worked");
    let (lane, service) = lane_of(&w, 2);
    let mut list = w.store.saved_list();
    for account in &mut list {
        account.needs_login = account.id == id(2);
    }
    w.store.save_list(&list).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 5, LATER)}).to_string(),
    );
    w.answers_profile(2);
    w.store.sign_in_worked(&id(2)).unwrap();
    assert!(w.store.saved_list().iter().all(|a| !a.needs_login));
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["accessToken"],
        "test-access-2-5",
        "the lane's renewed login is copied back to {}",
        lane.name
    );
}
