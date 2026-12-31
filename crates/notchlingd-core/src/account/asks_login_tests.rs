use super::follow::{AccountFollow, End, Entry, Watch, GRACE_MS, LOG_IN_FOR_MS};
use super::rig::*;
use super::*;
use notchling_local_api::topics;
use std::sync::Mutex;

const WHO: &str = "someone.else@example.com";

fn log_in_ended(r: &Rig, account: &str, run: u64, state: &str, agents: &str) {
    r.asks.follow().saw(
        topics::ACCOUNTS,
        topics::ACCOUNTS_LOGIN_ENDED,
        &json!({"account": account, "run": run, "state": state,
            "message": format!("The row says {WHO}."), "agentMessage": agents}),
    );
}

fn at_the_page(follow: &AccountFollow) {
    follow.saw(
        topics::ACCOUNTS,
        topics::ACCOUNTS_CHANGED,
        &json!({"logins": {A1: {"state": "sign_in", "message": "x"}}}),
    );
}

fn logging_in(tag: &str) -> (Rig, String) {
    let r = rig(tag);
    let id = r.card("login", json!({"account": r.acct(A1)}));
    r.apply(&id, json!({"state": "working", "account": A1, "run": 7}))
        .unwrap();
    assert_eq!(r.state(&id), "applying");
    (r, id)
}

#[test]
fn a_log_in_card_ends_with_what_its_own_run_said() {
    let (r, id) = logging_in("login-follow");
    log_in_ended(&r, "other", 7, "signed_in", "Signed in.");
    log_in_ended(&r, A1, 6, "failed", "An earlier run.");
    assert_eq!(r.state(&id), "applying");
    log_in_ended(&r, A1, 7, "signed_in", "Signed in.");
    assert_eq!(r.state(&id), "applied");
    assert_eq!(
        r.row(&id).result,
        Some(
            json!({"action": "login", "done": true, "account": r.acct(A1),
            "outcome": "Signed in."})
        )
    );
}

#[test]
fn a_log_in_that_did_not_work_tells_the_agent_no_address() {
    let (r, id) = logging_in("login-failed");
    log_in_ended(&r, A1, 7, "failed", "It was another account.");
    assert_eq!(r.state(&id), "failed");
    let everywhere = r.everywhere(std::slice::from_ref(&id));
    assert!(
        everywhere.contains("It was another account."),
        "{everywhere}"
    );
    assert!(!everywhere.contains(WHO), "{everywhere}");
}

#[test]
fn an_end_without_words_for_agents_shows_none_of_the_rows() {
    let (r, id) = logging_in("login-no-words");
    r.asks.follow().saw(
        topics::ACCOUNTS,
        topics::ACCOUNTS_LOGIN_ENDED,
        &json!({"account": A1, "run": 7, "state": "failed", "message": WHO}),
    );
    assert_eq!(r.state(&id), "failed");
    assert!(!r.everywhere(std::slice::from_ref(&id)).contains(WHO));
}

#[test]
fn a_log_in_card_waits_from_the_moment_the_page_opened() {
    let (r, id) = logging_in("login-page");
    r.advance(LOG_IN_FOR_MS - 1);
    at_the_page(r.asks.follow());
    r.advance(GRACE_MS + LOG_IN_FOR_MS - 1);
    at_the_page(r.asks.follow());
    r.consent.tick();
    assert_eq!(r.state(&id), "applying");
    r.advance(1);
    r.consent.tick();
    assert_eq!(
        r.state(&id),
        "withdrawn",
        "a later change of the list doesn't start the wait again"
    );
}

#[test]
fn every_card_on_one_run_ends_with_it() {
    let (r, id) = logging_in("login-two");
    let first = r.row(&id);
    let mut second = first.clone();
    second.id = "second".into();
    let follow = AccountFollow::new(Arc::new(|| 0));
    let ended: Arc<Mutex<Vec<(String, End)>>> = Arc::default();
    let seen = ended.clone();
    follow.bind(Arc::new(move |entry: Entry, end| {
        seen.lock().unwrap().push((entry.row.id, end));
    }));
    for row in [&first, &second] {
        let watch = Watch::LogIn {
            account: A1.into(),
            run: Some(7),
            at_page: false,
        };
        follow.start(row, watch, 0);
    }
    follow.saw(
        topics::ACCOUNTS,
        topics::ACCOUNTS_LOGIN_ENDED,
        &json!({"account": A1, "run": 7, "state": "signed_in", "agentMessage": "Signed in."}),
    );
    let ids: Vec<String> = ended.lock().unwrap().iter().map(|e| e.0.clone()).collect();
    assert_eq!(ids, [first.id, second.id]);
    assert!(follow.is_empty());
}
