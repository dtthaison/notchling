use super::release::now_secs;
use super::tests::{agent, app, seed, setup, Setup};
use super::*;
use crate::event_assert::results;
use notchling_engine::vault::exec::{Ran, STOPPED_RUN};
use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Instant;

const PASSWORD: &str = "fake-password-0001";

fn asked(s: &Setup) -> usize {
    let events = s.room.events.lock().unwrap();
    events
        .iter()
        .filter(|e| e.1 == topics::VAULT_APPROVAL_PENDING)
        .count()
}

fn pending<R: Send + 'static>(
    s: &Setup,
    call: impl FnOnce(Arc<VaultOps>) -> R + Send + 'static,
) -> (JoinHandle<R>, Value) {
    s.room.follows.store(true, Ordering::SeqCst);
    let before = asked(s);
    let ops = s.ops.clone();
    let user = std::thread::spawn(move || call(ops));
    for _ in 0..500 {
        if asked(s) > before {
            return (
                user,
                s.room.pending(topics::VAULT_APPROVAL_PENDING).unwrap(),
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no approval asked");
}

fn use_args(names: &[&str], argv: &str) -> Value {
    json!({"names": names, "folder": std::env::temp_dir(), "argv": [argv]})
}

fn answer(s: &Setup, event: &Value, decision: &str, span: Option<&str>) -> Result<Value, ApiError> {
    let mut args = json!({"id": event["id"], "decision": decision, "digest": event["digest"]});
    if let Some(span) = span {
        args["for"] = json!(span);
    }
    s.ops.call(&app(), ops::VAULT_APPROVAL_ANSWER, &args)
}

fn save(s: &Setup, entry: Value, value: Value, replacing: &str) {
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": entry, "value": value, "replacing": replacing}),
        )
        .unwrap();
}

fn ran(reply: Value) -> Ran {
    Ran::from_json(&reply).unwrap()
}

#[test]
fn an_item_that_was_not_asked_about_and_changed_while_asking_is_not_released() {
    let s = setup("review-co-changed", true);
    seed(&s, true);
    let (user, event) = pending(&s, |ops| {
        ops.call(
            &agent(),
            ops::VAULT_USE,
            &use_args(&["gh", "reg"], "printenv"),
        )
    });
    assert_eq!(event["names"], json!(["gh"]));
    save(
        &s,
        json!({"name": "reg", "kind": "login", "ask": false}),
        json!({"username": "fake-user", "secret": "fake-password-0002"}),
        "reg",
    );
    answer(&s, &event, "once", None).unwrap();
    let e = user.join().unwrap().unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(results(&s.sink, "vault.secret_used"), ["cancelled"]);
}

#[test]
fn an_item_whose_grant_ended_while_asking_is_not_released() {
    let s = setup("review-co-expired", true);
    seed(&s, true);
    save(
        &s,
        json!({"name": "reg", "kind": "login", "ask": true}),
        json!({"username": "fake-user", "secret": PASSWORD}),
        "reg",
    );
    let reg = s.ops.store.entry("reg").unwrap().unwrap();
    let shown = BTreeMap::from([(reg.id(), reg.revision())]);
    assert!(s.ops.store.allow_until(&shown, now_secs() + 4).unwrap());
    let (user, event) = pending(&s, |ops| {
        ops.call(
            &agent(),
            ops::VAULT_USE,
            &use_args(&["gh", "reg"], "printenv"),
        )
    });
    assert_eq!(event["names"], json!(["gh"]));
    std::thread::sleep(Duration::from_millis(5100));
    answer(&s, &event, "once", None).unwrap();
    assert!(user.join().unwrap().is_err());
}

#[test]
fn a_caller_that_hangs_up_ends_its_approval_and_nothing_runs() {
    let s = setup("review-hangup", true);
    seed(&s, true);
    let (served, caller) = UnixStream::pair().unwrap();
    let (user, event) = pending(&s, move |ops| {
        let _watched = notchling_local_api::watch_caller(&served);
        ops.call(&agent(), ops::VAULT_USE, &use_args(&["gh"], "printenv"))
    });
    drop(caller);
    let started = Instant::now();
    while !user.is_finished() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let late = answer(&s, &event, "always", Some("8h"));
    assert_ne!(late.ok().map(|v| v["answered"].clone()), Some(json!(true)));
    assert!(user.join().unwrap().is_err());
    assert!(!s
        .ops
        .store
        .entry("gh")
        .unwrap()
        .unwrap()
        .allowed_at(now_secs()));
    assert_eq!(results(&s.sink, "vault.secret_used"), ["cancelled"]);
}

#[test]
fn a_caller_that_hangs_up_stops_its_command() {
    let s = setup("review-hangup-run", true);
    seed(&s, false);
    let (served, caller) = UnixStream::pair().unwrap();
    let ops = s.ops.clone();
    let started = Instant::now();
    let user = std::thread::spawn(move || {
        let _watched = notchling_local_api::watch_caller(&served);
        ops.call(&agent(), ops::VAULT_USE, &use_args(&["reg"], "sleep 30"))
    });
    std::thread::sleep(Duration::from_millis(400));
    drop(caller);
    assert_eq!(ran(user.join().unwrap().unwrap()).exit, STOPPED_RUN);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn always_allow_is_kept_only_once_the_use_went_through() {
    let s = setup("review-always-last", true);
    seed(&s, true);
    let who = ReleaseFor {
        node_name: "worker".into(),
        job: "j-1".into(),
        command: "make".into(),
        folder: "/w".into(),
        live: false,
        quiet: false,
    };
    let (user, event) = pending(&s, move |ops| {
        let revoked = || Err("the grant was revoked".to_string());
        ops.release(&who, &["gh".to_string()], &revoked).map(|_| ())
    });
    answer(&s, &event, "always", Some("1d")).unwrap();
    assert!(user.join().unwrap().is_err());
    let gh = s.ops.store.entry("gh").unwrap().unwrap();
    assert!(!gh.allowed_at(now_secs()));
}

#[test]
fn an_answer_that_allows_without_the_digest_is_refused() {
    let s = setup("review-digest", true);
    seed(&s, true);
    let (user, event) = pending(&s, |ops| {
        ops.call(&agent(), ops::VAULT_USE, &use_args(&["gh"], "printenv"))
    });
    for (decision, span) in [("once", None), ("always", Some("8h"))] {
        let mut args = json!({"id": event["id"], "decision": decision});
        if let Some(span) = span {
            args["for"] = json!(span);
        }
        let e = s
            .ops
            .call(&app(), ops::VAULT_APPROVAL_ANSWER, &args)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        assert_eq!(
            e.data.as_ref().and_then(|d| d.get("reason")),
            Some(&json!("needs_digest"))
        );
    }
    s.ops
        .call(
            &app(),
            ops::VAULT_APPROVAL_ANSWER,
            &json!({"id": event["id"], "decision": "deny"}),
        )
        .unwrap();
    assert!(user.join().unwrap().is_err());
}

#[test]
fn always_allow_for_a_machine_does_not_let_agents_use_the_secret() {
    let s = setup("review-admin-grant", true);
    seed(&s, false);
    save(
        &s,
        json!({"name": "reg", "kind": "login", "ask": true}),
        json!({"username": "fake-user", "secret": PASSWORD}),
        "reg",
    );
    let admin = json!({"name": "reg", "machine": "m2"});
    let sent = admin.clone();
    let (user, event) = pending(&s, move |ops| ops.call(&app(), ops::VAULT_ADMIN, &sent));
    answer(&s, &event, "always", Some("8h")).unwrap();
    assert_eq!(user.join().unwrap().unwrap()["secret"], PASSWORD);
    let reg = s.ops.store.entry("reg").unwrap().unwrap();
    assert!(!reg.allowed_at(now_secs()));
    let before = asked(&s);
    assert_eq!(
        s.ops.call(&app(), ops::VAULT_ADMIN, &admin).unwrap()["secret"],
        PASSWORD
    );
    assert_eq!(asked(&s), before);
    let (user, event) = pending(&s, |ops| {
        ops.call(&agent(), ops::VAULT_USE, &use_args(&["reg"], "printenv"))
    });
    assert_eq!(event["names"], json!(["reg"]));
    answer(&s, &event, "deny", None).unwrap();
    assert!(user.join().unwrap().is_err());
    let other = json!({"name": "reg", "machine": "m3"});
    let (user, _) = pending(&s, move |ops| ops.call(&app(), ops::VAULT_ADMIN, &other));
    s.room.follows.store(false, Ordering::SeqCst);
    assert!(user.join().unwrap().is_err());
}

#[test]
fn always_allow_is_not_kept_when_the_use_cannot_be_recorded() {
    let s = setup("review-always-unrecorded", true);
    seed(&s, true);
    let (user, event) = pending(&s, |ops| {
        ops.call(&agent(), ops::VAULT_USE, &use_args(&["gh"], "printenv"))
    });
    s.sink.fail_commits(true);
    answer(&s, &event, "always", Some("1d")).unwrap();
    assert!(user.join().unwrap().is_err());
    let gh = s.ops.store.entry("gh").unwrap().unwrap();
    assert!(!gh.allowed_at(now_secs()));
}

#[test]
fn always_allow_for_a_worker_is_kept_only_once_its_release_is_recorded() {
    let s = setup("review-always-worker", true);
    seed(&s, true);
    let who = ReleaseFor {
        node_name: "worker".into(),
        job: "j-1".into(),
        command: "make".into(),
        folder: "/w".into(),
        live: false,
        quiet: false,
    };
    let asking = who.clone();
    let (user, event) = pending(&s, move |ops| {
        ops.release(&asking, &["gh".to_string()], &|| Ok(()))
    });
    answer(&s, &event, "always", Some("1d")).unwrap();
    let got = user.join().unwrap().unwrap();
    let allowed = || {
        s.ops
            .store
            .entry("gh")
            .unwrap()
            .unwrap()
            .allowed_at(now_secs())
    };
    assert!(!allowed());
    s.sink.fail_commits(true);
    assert!(!s.ops.note_released(&who, "gh", &got));
    assert!(!allowed());
    s.sink.fail_commits(false);
    assert!(s.ops.note_released(&who, "gh", &got));
    assert!(allowed());
}

fn save_reg(s: &Setup) {
    save(
        s,
        json!({"name": "reg", "kind": "login", "ask": true}),
        json!({"username": "fake-user", "secret": PASSWORD}),
        "reg",
    );
}

fn admin_asks(s: &Setup, admin: &Value) -> Result<Value, ApiError> {
    let sent = admin.clone();
    let (user, event) = pending(s, move |ops| ops.call(&app(), ops::VAULT_ADMIN, &sent));
    answer(s, &event, "always", Some("8h")).unwrap();
    user.join().unwrap()
}

#[test]
fn a_machine_grant_is_not_kept_when_the_use_cannot_be_recorded() {
    let s = setup("review-admin-unkept", true);
    seed(&s, false);
    let admin = json!({"name": "reg", "machine": "m2"});
    save_reg(&s);
    s.sink.fail_commits(true);
    assert!(admin_asks(&s, &admin).is_err());
    assert!(s.ops.admin_grants().is_empty());
    s.sink.fail_commits(false);
    assert_eq!(admin_asks(&s, &admin).unwrap()["secret"], PASSWORD);
    assert_eq!(s.ops.admin_grants().len(), 1);
}

#[test]
fn removing_an_item_drops_its_machine_grants() {
    let s = setup("review-admin-removed", true);
    seed(&s, false);
    let admin = json!({"name": "reg", "machine": "m2"});
    save_reg(&s);
    assert_eq!(admin_asks(&s, &admin).unwrap()["secret"], PASSWORD);
    assert_eq!(s.ops.admin_grants().len(), 1);
    s.ops
        .call(&app(), ops::VAULT_REMOVE, &json!({"name": "reg"}))
        .unwrap();
    assert!(s.ops.admin_grants().is_empty());
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({
                "entry": {"name": "reg", "kind": "login", "ask": true},
                "value": {"username": "fake-user", "secret": PASSWORD},
            }),
        )
        .unwrap();
    assert_eq!(admin_asks(&s, &admin).unwrap()["secret"], PASSWORD);
}
