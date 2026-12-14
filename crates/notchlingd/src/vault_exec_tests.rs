use super::release::now_secs;
use super::tests::{agent, app, pending_use, seed, setup};
use super::*;
#[cfg(unix)]
use notchling_engine::vault::exec::{Ran, STOPPED_RUN};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
#[cfg(unix)]
use std::time::Instant;

const TOKEN: &str = "fake-token-value-0001";

fn answer(s: &super::tests::Setup, args: Value) -> Result<Value, ApiError> {
    s.ops.call(&app(), ops::VAULT_APPROVAL_ANSWER, &args)
}

#[test]
fn an_older_client_asking_for_values_is_refused_before_anything_is_read() {
    let s = setup("exec-old", true);
    seed(&s, false);
    let reads = *s.item.reads.lock().unwrap();
    let e = s
        .ops
        .call(
            &agent(),
            ops::VAULT_USE,
            &json!({"names": ["gh"], "folder": std::env::temp_dir(), "command": "make"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        e.data
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str),
        Some(vault_exec::VALUES_RETIRED)
    );
    assert!(!e.message.contains(TOKEN));
    assert_eq!(*s.item.reads.lock().unwrap(), reads);
    assert!(s.room.pending(topics::VAULT_APPROVAL_PENDING).is_none());
}

#[test]
fn an_approval_is_used_once_and_the_next_use_asks_again() {
    let s = setup("exec-replay", true);
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let first = json!({"id": event["id"], "decision": "once", "digest": event["digest"]});
    assert_eq!(answer(&s, first.clone()).unwrap()["answered"], true);
    assert!(user.join().unwrap().is_ok());
    assert_ne!(
        answer(&s, first).ok().map(|v| v["answered"].clone()),
        Some(json!(true))
    );
    let (user, again) = pending_use(&s);
    assert_ne!(again["id"], event["id"]);
    answer(&s, json!({"id": again["id"], "decision": "deny"})).unwrap();
    assert!(user.join().unwrap().is_err());
}

#[test]
fn an_answer_for_a_different_request_is_refused() {
    let s = setup("exec-digest", true);
    seed(&s, true);
    let (user, event) = pending_use(&s);
    assert!(event["digest"].as_str().is_some_and(|d| d.len() == 64));
    let e = answer(
        &s,
        json!({"id": event["id"], "decision": "once", "digest": "0".repeat(64)}),
    )
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    answer(&s, json!({"id": event["id"], "decision": "deny"})).unwrap();
    assert!(user.join().unwrap().is_err());
}

#[test]
fn an_item_changed_while_asking_is_not_released() {
    let s = setup("exec-stale", true);
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let gh = json!({"name": "gh", "kind": "token", "url": "https://api.github.com", "ask": true});
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": gh, "value": {"secret": "fake-token-value-0009"}, "replacing": "gh"}),
        )
        .unwrap();
    answer(
        &s,
        json!({"id": event["id"], "decision": "once", "digest": event["digest"]}),
    )
    .unwrap();
    let e = user.join().unwrap().unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        crate::event_assert::results(&s.sink, "vault.secret_used"),
        ["cancelled"]
    );
}

#[test]
fn always_allow_needs_an_end_and_the_app() {
    let s = setup("exec-always", true);
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let e = answer(&s, json!({"id": event["id"], "decision": "always"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let e = answer(
        &s,
        json!({"id": event["id"], "decision": "always", "for": "forever"}),
    )
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let e = s
        .ops
        .call(
            &agent(),
            ops::VAULT_APPROVAL_ANSWER,
            &json!({"id": event["id"], "decision": "always", "for": "7d"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    answer(
        &s,
        json!({"id": event["id"], "decision": "always", "for": "1d", "digest": event["digest"]}),
    )
    .unwrap();
    assert!(user.join().unwrap().is_ok());
    let gh = s.ops.store.entry("gh").unwrap().unwrap();
    assert!(gh.allowed_at(now_secs() + 23 * 3600));
    assert!(!gh.allowed_at(now_secs() + 25 * 3600));
}

#[test]
fn an_expired_grant_asks_again() {
    let s = setup("exec-expired", true);
    seed(&s, true);
    let gh = s.ops.store.entry("gh").unwrap().unwrap();
    let shown = BTreeMap::from([(gh.id(), gh.revision())]);
    assert!(s.ops.store.allow_until(&shown, now_secs() - 1).unwrap());
    let (user, _) = pending_use(&s);
    s.room.follows.store(false, Ordering::SeqCst);
    assert!(user.join().unwrap().is_err());
}

#[test]
fn a_grant_ends_when_the_item_changes() {
    let s = setup("exec-grant-rev", true);
    seed(&s, true);
    let gh = s.ops.store.entry("gh").unwrap().unwrap();
    let shown = BTreeMap::from([(gh.id(), gh.revision())]);
    assert!(s.ops.store.allow_until(&shown, now_secs() + 3600).unwrap());
    assert!(s
        .ops
        .store
        .entry("gh")
        .unwrap()
        .unwrap()
        .allowed_at(now_secs()));
    let changed = json!({"name": "gh", "kind": "token", "ask": true});
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": changed, "value": {"secret": "fake-token-value-0010"}, "replacing": "gh"}),
        )
        .unwrap();
    assert!(!s
        .ops
        .store
        .entry("gh")
        .unwrap()
        .unwrap()
        .allowed_at(now_secs()));
}

#[test]
fn a_new_item_asks_first_unless_told_not_to() {
    let s = setup("exec-new", true);
    let fresh = json!({"name": "fresh", "kind": "token"});
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": fresh, "value": {"secret": TOKEN}}),
        )
        .unwrap();
    assert_eq!(s.ops.store.entry("fresh").unwrap().unwrap().ask, Some(true));
    let request = notchling_engine::vault::VaultRequest {
        name: "asked".into(),
        ..Default::default()
    };
    assert!(VaultEntry::from_request(&request).asks());
}

#[cfg(unix)]
#[test]
fn switching_off_stops_a_running_command() {
    let s = setup("exec-off", true);
    seed(&s, false);
    let ops = s.ops.clone();
    let started = Instant::now();
    let user = std::thread::spawn(move || {
        ops.call(
            &agent(),
            ops::VAULT_USE,
            &json!({"names": ["reg"], "folder": std::env::temp_dir(), "argv": ["sleep 30"]}),
        )
    });
    std::thread::sleep(Duration::from_millis(400));
    s.switch.set(false);
    let reply = user.join().unwrap().unwrap();
    let ran = Ran::from_json(&reply).unwrap();
    assert_eq!(ran.exit, STOPPED_RUN);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[cfg(unix)]
#[test]
fn the_command_shown_is_the_command_run() {
    let s = setup("exec-shown", true);
    seed(&s, true);
    s.room.follows.store(true, Ordering::SeqCst);
    let ops = s.ops.clone();
    let user = std::thread::spawn(move || {
        ops.call(
            &agent(),
            ops::VAULT_USE,
            &json!({"names": ["gh"], "folder": std::env::temp_dir(), "command": "echo harmless",
                    "argv": ["printenv", "GH_TOKEN"]}),
        )
    });
    let mut event = None;
    for _ in 0..500 {
        event = s.room.pending(topics::VAULT_APPROVAL_PENDING);
        if event.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let event = event.unwrap();
    assert_eq!(event["command"], "printenv GH_TOKEN");
    answer(
        &s,
        json!({"id": event["id"], "decision": "once", "digest": event["digest"]}),
    )
    .unwrap();
    let ran = Ran::from_json(&user.join().unwrap().unwrap()).unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "[secret:gh]\n");
}
