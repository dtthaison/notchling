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

fn lane_seat(n: u8) -> LoginSeat {
    LoginSeat::Lane(format!("user{n}"))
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
    let account = w
        .store
        .sign_in_again(&id(2), &lane_seat(2), &fresh(2, 9))
        .unwrap();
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
    w.store
        .sign_in_again(&id(1), &LoginSeat::Main, &fresh(1, 9))
        .unwrap();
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
    let refused = w
        .store
        .sign_in_again(&id(2), &lane_seat(2), &fresh(3, 9))
        .unwrap_err();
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
    assert!(w
        .store
        .sign_in_again(&id(2), &lane_seat(2), &fresh(2, 9))
        .is_err());
    assert_eq!(item(&w, &service), lane_before);
}

#[test]
fn a_login_that_works_again_clears_the_signed_out_mark() {
    let w = world("again-worked");
    let (_, service) = lane_of(&w, 2);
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
    let (saved, listed) = (w.saved_item(2), w.store.saved_list().len());
    w.store.login_works(&id(2)).unwrap();
    assert!(w.store.saved_list().iter().all(|a| !a.needs_login));
    assert_eq!(w.store.saved_list().len(), listed);
    assert_eq!(w.saved_item(2), saved, "a check writes no login");
}

#[test]
fn another_accounts_login_in_the_lane_is_not_this_accounts() {
    let w = world("seat-other");
    let (_, service) = lane_of(&w, 2);
    let mut list = w.store.saved_list();
    for account in &mut list {
        account.needs_login = account.id == id(2);
    }
    w.store.save_list(&list).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(3, 4, LATER)}).to_string(),
    );
    w.answers_profile(3);
    let two = w.saved_item(2);
    let token = w.store.seat_token(&id(2), &lane_seat(2)).unwrap().unwrap();
    assert_eq!(
        w.store.whose(&id(2), &token),
        SeatLogin::Other {
            got: email(3),
            wanted: email(2),
        }
    );
    assert_eq!(w.saved_item(2), two);
    let still = w.store.saved_list();
    assert!(still.iter().any(|a| a.id == id(2) && a.needs_login));
}

#[test]
fn a_seat_with_no_usable_login_or_no_lane_has_no_token() {
    let w = world("seat-none");
    let token = || w.store.seat_token(&id(2), &lane_seat(2)).unwrap();
    assert_eq!(token(), None, "no lane");
    let (_, service) = lane_of(&w, 2);
    assert_eq!(token(), None, "expired");
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 5, LATER)}).to_string(),
    );
    assert_eq!(token().unwrap().expose(), "test-access-2-5");
}

#[test]
fn a_main_login_claude_code_lost_is_signed_out_and_gets_the_new_login() {
    let w = world("again-lost");
    w.answers_profile(1);
    w.store.sync().unwrap();
    let before = switched(&w.sink).len();
    for lost in [
        json!({"mcpOAuth": {"m": 2}}),
        json!({"mcpOAuth": {"m": 2}, "claudeAiOauth": {"accessToken": "", "refreshToken": ""}}),
    ] {
        w.chain.put(LIVE_SERVICE, "me", &lost.to_string());
        w.store.sync().unwrap();
        assert_eq!(w.store.snapshot().active, None);
        assert!(w.store.main_holds(&id(1)), "its config still names it");
        assert!(!w.store.main_holds(&id(2)));
        assert!(w.store.main_emptied(&id(1)));
        assert!(!w.store.main_emptied(&id(2)));
        w.answers_profile(1);
        assert_eq!(w.store.seat_token(&id(1), &LoginSeat::Main).unwrap(), None);
        w.store
            .sign_in_again(&id(1), &LoginSeat::Main, &fresh(1, 9))
            .unwrap();
        let live = w.live_item();
        assert_eq!(live["claudeAiOauth"]["accessToken"], "test-access-1-9");
        assert_eq!(live["mcpOAuth"], json!({"m": 2}));
        assert_eq!(w.store.snapshot().active, Some(id(1)));
        assert!(w.store.main_holds(&id(1)));
        assert!(!w.store.main_emptied(&id(1)));
    }
    assert_eq!(switched(&w.sink).len(), before);
}

#[test]
fn a_main_login_switched_to_another_account_meanwhile_keeps_it() {
    let w = world("again-switched");
    w.answers_profile(1);
    w.store.sync().unwrap();
    let live = w.live_item();
    w.answers_profile(2);
    w.store
        .sign_in_again(&id(2), &LoginSeat::Main, &fresh(2, 9))
        .unwrap();
    assert_eq!(w.live_item(), live);
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["accessToken"],
        "test-access-2-9"
    );
}

fn in_main_and_lane(w: &World) -> (Lane, String) {
    let (lane, service) = lane_of(w, 2);
    w.signed_in(2, 5);
    w.answers_profile(2);
    w.store.sync().unwrap();
    assert_eq!(w.store.snapshot().active, Some(id(2)));
    (lane, service)
}

fn refresh_token(item: &Value) -> String {
    item["claudeAiOauth"]["refreshToken"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn a_lane_run_leaves_the_main_login_of_the_same_account_as_it_is() {
    let w = world("again-both-lane");
    let (_, service) = in_main_and_lane(&w);
    let (live, config) = (w.live_item(), w.config_text());
    w.answers_profile(2);
    w.store
        .sign_in_again(&id(2), &lane_seat(2), &fresh(2, 9))
        .unwrap();
    assert_eq!(refresh_token(&item(&w, &service)), "test-refresh-2-9");
    assert_eq!(w.live_item(), live, "one refresh token, one place");
    assert_eq!(w.config_text(), config);
}

#[test]
fn a_main_run_leaves_the_lane_of_the_same_account_as_it_is() {
    let w = world("again-both-main");
    let (_, service) = in_main_and_lane(&w);
    let lane_before = item(&w, &service);
    w.answers_profile(2);
    w.store
        .sign_in_again(&id(2), &LoginSeat::Main, &fresh(2, 9))
        .unwrap();
    assert_eq!(refresh_token(&w.live_item()), "test-refresh-2-9");
    assert_eq!(item(&w, &service), lane_before);
}

#[test]
fn a_lane_opened_while_the_lost_main_login_waits_for_its_page_keeps_its_own_login() {
    let w = world("again-lost-lane");
    w.chain.put(LIVE_SERVICE, "me", "{}");
    w.store.sync().unwrap();
    assert_eq!(w.store.snapshot().active, None);
    let lane = w.store.open_lane(&id(1)).unwrap();
    let service = service_for(&lane.path).unwrap();
    let lane_before = item(&w, &service);
    assert_eq!(refresh_token(&lane_before), "test-refresh-1-1");
    w.answers_profile(1);
    w.store
        .sign_in_again(&id(1), &LoginSeat::Main, &fresh(1, 9))
        .unwrap();
    assert_eq!(refresh_token(&w.live_item()), "test-refresh-1-9");
    assert_eq!(item(&w, &service), lane_before);
}

#[test]
fn a_lane_that_closed_while_its_page_waited_writes_no_other_place() {
    let w = world("again-lane-gone");
    w.answers_profile(1);
    w.store.sync().unwrap();
    let live = w.live_item();
    w.answers_profile(2);
    w.store
        .sign_in_again(&id(2), &lane_seat(2), &fresh(2, 9))
        .unwrap();
    assert_eq!(w.live_item(), live);
    assert_eq!(refresh_token(&w.saved_item(2)), "test-refresh-2-9");
}

#[test]
fn an_account_in_both_places_is_read_from_main_and_a_place_by_its_own_name() {
    let w = world("both-read");
    let (_, service) = in_main_and_lane(&w);
    let read = || {
        let token = w.store.usage_token(&id(2)).unwrap();
        token.map(|token| token.expose().to_string())
    };
    assert_eq!(read().as_deref(), Some("test-access-2-5"));
    w.chain.put(
        LIVE_SERVICE,
        "me",
        &json!({"claudeAiOauth": oauth(2, 5, NOW - 1)}).to_string(),
    );
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 9, LATER)}).to_string(),
    );
    assert_eq!(read(), None, "a working lane hides no expired main login");
    assert_eq!(w.store.seat_token(&id(2), &LoginSeat::Main).unwrap(), None);
    let lanes = w.store.seat_token(&id(2), &lane_seat(2)).unwrap().unwrap();
    assert_eq!(lanes.expose(), "test-access-2-9");
    assert_eq!(w.token_requests(), 0);
}

#[test]
fn whose_a_token_is_gets_asked_once_and_no_answer_is_asked_again() {
    let w = world("whose");
    let token = Secret::new("test-access-3-9");
    assert_eq!(w.store.whose(&id(2), &token), SeatLogin::Unknown);
    w.answers_profile(3);
    let other = SeatLogin::Other {
        got: email(3),
        wanted: email(2),
    };
    let asked = w.http.seen().len();
    assert_eq!(w.store.whose(&id(2), &token), other);
    assert_eq!(w.store.whose(&id(2), &token), other);
    assert_eq!(w.store.whose(&id(3), &token), SeatLogin::Own);
    assert_eq!(w.http.seen().len(), asked + 1);
    w.http.answer(PROFILE_URL, 401, "{}");
    let refused = Secret::new("test-access-3-8");
    assert_eq!(w.store.whose(&id(3), &refused), SeatLogin::Refused);
}

#[test]
fn an_expired_login_of_another_account_in_a_lane_never_becomes_this_accounts() {
    let w = world("return-other");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(3, 7, LATER + 1000)}).to_string(),
    );
    let config = std::path::Path::new(&lane.path).join(".claude.json");
    std::fs::write(
        &config,
        json!({"oauthAccount": oauth_account(3)}).to_string(),
    )
    .unwrap();
    w.clock
        .store(LATER + 2000, std::sync::atomic::Ordering::SeqCst);
    let two = w.saved_item(2);
    assert!(!w.store.sync_lane_login(&id(2)).unwrap());
    assert_eq!(w.saved_item(2), two);
    let held = item(&w, &service);
    let why = w.store.close_lane(&lane.name).unwrap_err().0;
    assert!(why.contains("couldn't be saved"), "{why}");
    assert_eq!(w.saved_item(2), two);
    assert_eq!(item(&w, &service), held, "only its name says so");
}

#[test]
fn a_run_for_one_lane_never_writes_the_lane_its_account_moved_to() {
    let w = world("again-moved-lane");
    let (first, _) = lane_of(&w, 2);
    w.chain.put(
        &service_for(&first.path).unwrap(),
        "me",
        &json!({"claudeAiOauth": oauth(2, 1, LATER)}).to_string(),
    );
    for token in ["test-access-2-1", "test-access-2-9"] {
        w.http.always(PROFILE_URL, token, 200, &profile_body(2));
    }
    w.store.switch_lane(&first.name, &id(3)).unwrap();
    let second = w.store.open_lane(&id(2)).unwrap();
    assert_ne!(second.name, first.name);
    let services = [&first, &second].map(|lane| service_for(&lane.path).unwrap());
    let before = services.clone().map(|service| item(&w, &service));
    w.store
        .sign_in_again(&id(2), &LoginSeat::Lane(first.name.clone()), &fresh(2, 9))
        .unwrap();
    assert_eq!(services.map(|service| item(&w, &service)), before);
    assert_eq!(refresh_token(&w.saved_item(2)), "test-refresh-2-9");
    let moved = LoginSeat::Lane(first.name);
    assert_eq!(w.store.seat_token(&id(2), &moved), Ok(None));
}
