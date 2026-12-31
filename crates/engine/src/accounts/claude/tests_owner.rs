use super::tests_safe::stuck_world;
use super::tests_support::*;
use super::*;
use crate::accounts::http::TOKEN_URL;
use crate::lanes::service_for;
use crate::sessions::Lane;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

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

fn signed_out(w: &World, n: u8) -> bool {
    let list = w.store.saved_list();
    list.iter().any(|a| a.id == id(n) && a.needs_login)
}

fn mark_signed_out(w: &World, n: u8) {
    let mut list = w.store.saved_list();
    for account in &mut list {
        account.needs_login = account.id == id(n);
    }
    w.store.save_list(&list).unwrap();
}

fn kept_aside(w: &World) -> usize {
    let names = w.chain.names();
    names.iter().filter(|(_, a)| a.ends_with(":aside")).count()
}

#[test]
fn a_new_main_login_nobody_can_name_yet_never_replaces_the_saved_one() {
    let w = world("owner-main");
    w.store.sync().unwrap();
    let (one, two) = (w.saved_item(1), w.saved_item(2));
    holds(&w, LIVE_SERVICE, oauth(2, 9, LATER + 1000));
    for status in [429, 503] {
        answers(&w, &token(2, 9), status, "");
        w.store.sync().unwrap();
        assert_eq!(w.saved_item(1), one, "{status}: the config still names 1");
        assert_eq!(w.saved_item(2), two);
    }
    let live = w.live_item();
    assert!(w.store.switch_to(&id(3)).is_err(), "it would be lost");
    assert_eq!(w.live_item(), live);

    is_of(&w, 2, 9);
    let snap = w.store.sync().unwrap();
    assert_eq!(snap.active, Some(id(2)));
    assert_eq!(w.saved_item(1), one);
    assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9");
    w.store.switch_to(&id(3)).unwrap();
    assert_eq!(refresh(&w.live_item()), "test-refresh-3-1");
}

#[test]
fn an_expired_login_nobody_can_name_is_kept_aside_and_tried_before_the_older_saved_one() {
    let w = world("owner-aside");
    w.saved(1, 1, NOW - 5_000);
    holds(&w, LIVE_SERVICE, oauth(1, 5, NOW - 1));
    w.store.sync().unwrap();
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-1", "not proven");
    w.store.switch_to(&id(2)).unwrap();

    w.http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-1-6","refresh_token":"test-refresh-1-6","expires_in":3600}"#,
    );
    assert_eq!(w.store.usage_token(&id(1)).unwrap(), None, "still unproven");
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-1");
    assert!(!signed_out(&w, 1));
    is_of(&w, 1, 6);
    let read = w.store.usage_token(&id(1)).unwrap().unwrap();
    assert_eq!(read.secret.expose(), token(1, 6));
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-6");
    assert_eq!(w.token_requests(), 1, "the old refresh token is never sent");
    w.store.remove(&id(1)).unwrap();
    assert!(w.chain.names().iter().all(|(_, a)| !a.starts_with(&id(1))));
}

#[test]
fn a_login_kept_aside_that_is_another_accounts_goes_to_that_account() {
    let w = world("owner-aside-other");
    w.saved(1, 1, NOW - 5_000);
    w.saved(3, 1, NOW - 5_000);
    holds(&w, LIVE_SERVICE, oauth(3, 5, NOW - 1));
    w.store.sync().unwrap();
    w.store.switch_to(&id(2)).unwrap();
    w.http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-3-6","refresh_token":"test-refresh-3-6","expires_in":3600}"#,
    );
    w.http
        .answer(TOKEN_URL, 400, r#"{"error":"invalid_grant"}"#);
    is_of(&w, 3, 6);
    mark_signed_out(&w, 3);
    assert_eq!(w.store.usage_token(&id(1)).unwrap(), None);
    assert!(signed_out(&w, 1), "its own saved login was refused");
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-1");
    assert_eq!(refresh(&w.saved_item(3)), "test-refresh-3-6");
    assert!(!signed_out(&w, 3));
}

#[test]
fn a_dead_main_login_never_replaces_the_better_one_its_lane_gave_back() {
    for refused in [true, false] {
        let w = world(&format!("owner-dead-main-{refused}"));
        let (two, service) = lane(&w, 2);
        let expires = if refused { LATER } else { NOW - 1 };
        w.signed_in(2, 5);
        is_of(&w, 2, 5);
        w.store.sync().unwrap();
        holds(&w, LIVE_SERVICE, oauth(2, 5, expires));
        if refused {
            w.store
                .token_answered(&Secret::new(token(2, 5).as_str()), false);
        }
        holds(&w, &service, oauth(2, 9, LATER));
        is_of(&w, 2, 9);
        assert!(w.store.close_lane(&two.name).unwrap());
        for _ in 0..2 {
            w.store.sync().unwrap();
            assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9", "{refused}");
        }
        w.store.switch_to(&id(3)).unwrap();
        assert_eq!(refresh(&w.saved_item(2)), "test-refresh-2-9", "{refused}");
    }
}

#[test]
fn a_saved_login_proven_to_be_another_accounts_is_never_used_as_this_ones() {
    let w = world("owner-saved");
    w.store.sync().unwrap();
    let slot = json!({"claudeAiOauth": oauth(3, 4, LATER), "oauthAccount": oauth_account(2)});
    w.chain.put(SAVED_SERVICE, &id(2), &slot.to_string());
    is_of(&w, 3, 4);
    let read = w.store.usage_token(&id(2)).unwrap().unwrap();
    assert!(!read.in_seat);
    let whose = w.store.whose_saved(&id(2), &read.secret);
    assert!(matches!(whose, SeatLogin::Other { .. }), "{whose:?}");
    assert!(signed_out(&w, 2) && !signed_out(&w, 3));
    assert_eq!(w.store.usage_token(&id(2)).unwrap(), None);
    let live = w.live_item();
    assert!(w.store.switch_to(&id(2)).is_err());
    assert!(w.store.open_lane(&id(2)).is_err());
    assert_eq!(w.live_item(), live);
    assert_eq!(w.store.snapshot().active, Some(id(1)));
}

#[test]
fn a_refresh_token_that_is_in_a_place_is_never_renewed_or_put_in_another() {
    let (w, stuck) = stuck_world("owner-in-place");
    fill(&w);
    w.store.sync().unwrap();
    let mains = json!({"accessToken": "older", "refreshToken": "test-refresh-1-1",
        "expiresAt": NOW - 1});
    let slot = json!({"claudeAiOauth": mains, "oauthAccount": oauth_account(2)});
    w.chain.put(SAVED_SERVICE, &id(2), &slot.to_string());
    assert_eq!(w.store.usage_token(&id(2)).unwrap(), None);
    assert!(w.store.switch_to(&id(2)).is_err());
    assert!(w.store.open_lane(&id(2)).is_err());

    w.saved(3, 1, NOW - 1);
    stuck.set(Some(("find-generic-password", LIVE_SERVICE.to_string())));
    assert!(w.store.usage_token(&id(3)).is_err(), "nobody can say");
    stuck.set(None);
    assert_eq!(w.token_requests(), 0);
    assert!(!signed_out(&w, 2) && !signed_out(&w, 3));
}

#[test]
fn an_account_signed_in_inside_another_ones_lane_is_not_renewed_from_its_older_copy() {
    let w = world("owner-in-lane");
    let (_, service) = lane(&w, 2);
    w.saved(3, 1, NOW - 1);
    holds(&w, &service, oauth(3, 7, LATER));
    answers(&w, &token(3, 7), 429, "");
    assert_eq!(w.store.usage_token(&id(3)).unwrap(), None, "not known yet");
    is_of(&w, 3, 7);
    assert_eq!(w.store.usage_token(&id(3)).unwrap(), None, "it lives there");
    assert_eq!(w.token_requests(), 0);
    assert!(!signed_out(&w, 3));
}

#[test]
fn an_expired_lane_login_proven_to_be_another_accounts_goes_back_to_its_owner() {
    let w = world("owner-lane-other");
    let (two, service) = lane(&w, 2);
    holds(&w, &service, oauth(3, 7, LATER + 1000));
    is_of(&w, 3, 7);
    let whose = w.store.whose(&id(2), &Secret::new(token(3, 7).as_str()));
    assert!(matches!(whose, SeatLogin::Other { .. }), "{whose:?}");
    w.clock.store(LATER + 2000, Ordering::SeqCst);
    let saved = w.saved_item(2);
    assert!(!w.store.sync_lane_login(&id(2)).unwrap());
    assert_eq!(w.saved_item(2), saved);
    assert!(w.store.close_lane(&two.name).unwrap());
    assert_eq!(w.saved_item(2), saved);
    assert_eq!(refresh(&w.saved_item(3)), "test-refresh-3-7");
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
fn one_refresh_token_in_two_places_is_noticed_and_an_unread_place_is_not_known() {
    let (w, stuck) = stuck_world("owner-shared");
    fill(&w);
    let (two, service) = lane(&w, 2);
    let lane_dir = Some(two.path.as_str());
    assert_eq!(w.store.login_shared(None), Ok(false));
    assert_eq!(w.store.login_shared(lane_dir), Ok(false));
    holds(&w, &service, oauth(1, 1, LATER));
    assert_eq!(w.store.login_shared(None), Ok(true));
    assert_eq!(w.store.login_shared(lane_dir), Ok(true));
    stuck.set(Some(("find-generic-password", service)));
    assert!(w.store.login_shared(None).is_err());
}

#[test]
fn the_signed_out_mark_ends_only_with_a_proven_login() {
    let w = world("owner-mark");
    w.store.sync().unwrap();
    mark_signed_out(&w, 1);
    holds(&w, LIVE_SERVICE, oauth(1, 5, LATER));
    answers(&w, &token(1, 5), 429, "");
    w.store.sync().unwrap();
    assert!(signed_out(&w, 1), "nobody said whose it is");
    is_of(&w, 1, 5);
    w.store.sync().unwrap();
    assert!(!signed_out(&w, 1));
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
        holds(&w, &service, oauth(3, 7, NOW - 1));
        if named {
            let config = json!({"oauthAccount": oauth_account(3)});
            std::fs::write(
                std::path::Path::new(&two.path).join(".claude.json"),
                config.to_string(),
            )
            .unwrap();
        } else {
            holds(&w, &service, oauth(3, 7, LATER + 1000));
            is_of(&w, 3, 7);
            w.store.whose(&id(2), &Secret::new(token(3, 7).as_str()));
            w.clock.store(LATER + 2000, Ordering::SeqCst);
        }
        w.store
            .switch_swapping(&id(2), None, &SwitchWhy::USER)
            .unwrap();
        assert_eq!(refresh(&w.live_item()), "test-refresh-2-1", "{named}");
    }
}

#[test]
fn switching_back_takes_the_login_kept_aside_or_changes_nothing() {
    let w = world("owner-back");
    w.saved(1, 1, NOW - 5_000);
    holds(&w, LIVE_SERVICE, oauth(1, 5, NOW - 1));
    w.store.switch_to(&id(2)).unwrap();
    assert_eq!(kept_aside(&w), 1);
    let live = w.live_item();
    assert!(w.store.switch_to(&id(1)).is_err(), "no answer yet");
    assert!(w.store.open_lane(&id(1)).is_err());
    assert_eq!(w.live_item(), live);
    assert_eq!(w.store.snapshot().active, Some(id(2)));
    assert!(!signed_out(&w, 1));

    w.http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-1-6","refresh_token":"test-refresh-1-6","expires_in":3600}"#,
    );
    is_of(&w, 1, 6);
    w.store.switch_to(&id(1)).unwrap();
    assert_eq!(refresh(&w.live_item()), "test-refresh-1-6");
    assert_eq!(kept_aside(&w), 0);
}

#[test]
fn a_login_already_saved_for_its_owner_is_not_kept_aside_for_another_account() {
    let w = world("owner-twice");
    w.saved(1, 1, NOW - 5_000);
    w.saved(3, 5, NOW - 1);
    holds(&w, LIVE_SERVICE, oauth(3, 5, NOW - 1));
    w.store.sync().unwrap();
    w.store.switch_to(&id(2)).unwrap();
    assert_eq!(kept_aside(&w), 0, "it would have two renewers");
    assert_eq!(refresh(&w.saved_item(3)), "test-refresh-3-5");
    assert_eq!(refresh(&w.saved_item(1)), "test-refresh-1-1");
}

#[test]
fn a_dead_lane_login_that_names_another_account_is_kept_aside() {
    let w = world("owner-lane-named");
    let (two, service) = lane(&w, 2);
    w.saved(2, 1, NOW - 5_000);
    w.saved(3, 1, NOW - 5_000);
    let saved = w.saved_item(2);
    holds(&w, &service, oauth(3, 7, NOW - 1));
    let config = json!({"oauthAccount": oauth_account(3)}).to_string();
    std::fs::write(std::path::Path::new(&two.path).join(".claude.json"), config).unwrap();
    assert!(w.store.close_lane(&two.name).unwrap());
    assert_eq!(w.saved_item(2), saved);
    assert_eq!(kept_aside(&w), 1, "nobody proved whose it is");
}
