use super::login::{fake_email_login, fake_login};
use super::store_tests::Rig;
use crate::accounts::book::Saved;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::providers::{AccountProvider, AddProgress};

#[test]
fn a_full_login_joins_the_saved_email_only_account_with_that_email() {
    let rig = Rig::new("email-first", FakeApps::new());
    rig.set_live(&fake_email_login("a@example.com", "t1"));
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().active_id.as_deref(),
        Some("email:a@example.com")
    );
    rig.set_live(&fake_login("1234", "A@EXAMPLE.com", "t2"));
    rig.store.sync(false);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1, "no second row for the same person");
    assert_eq!(state.active_id.as_deref(), Some("email:a@example.com"));
}

#[test]
fn a_refresh_after_a_new_login_writes_the_new_plan_into_the_same_row() {
    let procs = FakeProcs::new()
        .answer(
            "/usr/bin/pgrep -f bin/language_server --standalone",
            "4242\n",
        )
        .answer("/bin/ps -o command= -p 4242", "x --csrf_token tok\n")
        .answer(
            "/usr/sbin/lsof -nP -a -p 4242 -iTCP -sTCP:LISTEN",
            "l 4242 me 1u IPv4 0 0t0 TCP 127.0.0.1:5000 (LISTEN)\n",
        );
    let rig = Rig::with_procs("plan-refresh", procs, FakeApps::new());
    rig.set_live(&fake_email_login("a@example.com", "t1"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Starter Quota"}}}"#,
    );
    rig.http.ok(200, "{}");
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().accounts[0].plan.as_deref(),
        Some("Starter")
    );
    rig.set_live(&fake_login("1234", "A@example.com", "t2"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Starter Quota"},"planInfo":{"planName":"Pro"}}}"#,
    );
    rig.http.ok(200, "{}");
    rig.store.sync(false);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1);
    assert_eq!(state.accounts[0].plan.as_deref(), Some("Google AI Pro"));
}

fn agy_procs() -> FakeProcs {
    FakeProcs::new()
        .answer(
            "/usr/bin/pgrep -f bin/language_server --standalone",
            "4242\n",
        )
        .answer("/bin/ps -o command= -p 4242", "x --csrf_token tok\n")
        .answer(
            "/usr/sbin/lsof -nP -a -p 4242 -iTCP -sTCP:LISTEN",
            "l 4242 me 1u IPv4 0 0t0 TCP 127.0.0.1:5000 (LISTEN)\n",
        )
}

#[test]
fn a_new_login_of_a_saved_account_reads_the_plan_at_once_and_never_keeps_the_old_one() {
    let rig = Rig::with_procs("relogin", agy_procs(), FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "t1"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Starter Quota"}}}"#,
    );
    rig.http.ok(200, "{}");
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().accounts[0].plan.as_deref(),
        Some("Starter")
    );
    rig.store.begin_add().unwrap();
    rig.set_live(&fake_login("1", "a@example.com", "t2"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","planInfo":{"planName":"Pro"}}}"#,
    );
    rig.http.ok(200, "{}");
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1);
    assert_eq!(state.accounts[0].plan.as_deref(), Some("Google AI Pro"));

    rig.store.begin_add().unwrap();
    rig.set_live(&fake_login("1", "a@example.com", "t3"));
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1);
    assert_eq!(
        state.accounts[0].plan, None,
        "no plan shows until the fresh one is read"
    );
}

#[test]
fn a_saved_email_row_with_other_case_still_gets_the_plan_of_the_new_login() {
    let rig = Rig::with_procs("plan-case", agy_procs(), FakeApps::new());
    rig.set_live(&fake_email_login("A@Example.COM", "t1"));
    rig.store.sync(false);
    rig.set_live(&fake_login("1234", "a@example.com", "t2"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","planInfo":{"planName":"Pro"}}}"#,
    );
    rig.http.ok(200, "{}");
    rig.store.sync(false);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1);
    assert_eq!(state.accounts[0].plan.as_deref(), Some("Google AI Pro"));
}

#[test]
fn add_account_joins_a_saved_email_row_with_a_full_login_of_that_email() {
    let rig = Rig::with_procs("add-join", agy_procs(), FakeApps::new());
    rig.set_live(&fake_email_login("a@example.com", "t1"));
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().active_id.as_deref(),
        Some("email:a@example.com")
    );
    rig.store.begin_add().unwrap();
    rig.set_live(&fake_login("1234", "A@Example.com", "t2"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","planInfo":{"planName":"Plus"}}}"#,
    );
    rig.http.ok(200, "{}");
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1, "no second row for the same person");
    assert_eq!(state.active_id.as_deref(), Some("email:a@example.com"));
    assert_eq!(state.accounts[0].plan.as_deref(), Some("Google AI Plus"));
}

fn row(id: &str, email: &str) -> Saved {
    Saved {
        id: id.to_string(),
        email: email.to_string(),
        plan: None,
        organization: None,
    }
}

#[test]
fn a_full_login_with_its_own_saved_row_stays_on_it_beside_an_email_row() {
    let book = [
        row("email:a@example.com", "a@example.com"),
        row("1234", "a@example.com"),
    ];
    let rig = Rig::seeded("exact-row", agy_procs(), FakeApps::new(), &book);
    rig.set_live(&fake_login("1234", "a@example.com", "t1"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","planInfo":{"planName":"Pro"}}}"#,
    );
    rig.http.ok(200, "{}");
    rig.store.sync(false);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 2, "no row added or lost");
    assert_eq!(state.active_id.as_deref(), Some("1234"));

    rig.store.begin_add().unwrap();
    rig.set_live(&fake_login("1234", "a@example.com", "t2"));
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 2, "no duplicate");
    assert_eq!(state.active_id.as_deref(), Some("1234"));
    assert!(state.accounts.iter().any(|a| a.id == "email:a@example.com"));
}
