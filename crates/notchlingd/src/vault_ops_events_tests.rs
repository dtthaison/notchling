use super::tests::{agent, app, ask, ended, pending_use, seed, setup, setup_with, until, Setup};
use super::*;
use crate::acting_ops_tests::FakeRoom as InboxRoom;
use crate::event_assert::{of, results, text};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_engine::inbox::ActionId as Action;
use notchling_events::envelope::{Actor, ActorTier};
use notchling_events::scope::Scope;
use notchling_events::{Device, Ref};

const TOKEN: &str = "fake-token-value-0001";

fn use_gh() -> Value {
    json!({"names": ["gh"], "folder": std::env::temp_dir(), "command": "FOO=1 /bin/echo \"$GH_URL\"", "argv": ["FOO=1 /bin/echo \"$GH_URL\""]})
}

fn phone_scope(device: &str) -> Scope {
    Scope {
        op_id: None,
        actor: Some(Actor {
            tier: ActorTier::Phone,
            via: None,
            exe: None,
            device: Some(Ref::<Device>::new(device)),
            session: None,
        }),
    }
}

fn inbox_setup(tag: &str) -> (TempDir, Setup, Arc<InboxOps>) {
    let tmp = TempDir::new(tag);
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(InboxRoom::default()));
    let s = setup_with(tag, true, Some(inbox.clone()), None);
    (tmp, s, inbox)
}

#[test]
fn secret_not_released_when_commit_fails() {
    let s = setup("ev-commit-fails", true);
    seed(&s, false);
    s.sink.fail_commits(true);
    let e = s.ops.call(&agent(), ops::VAULT_USE, &use_gh()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(e.message, "the audit log can't be written");
    assert!(!e.message.contains(TOKEN));
    assert!(of(&s.sink, "vault.secret_used").is_empty());
}

#[test]
fn a_use_commits_before_the_values_leave() {
    let s = setup("ev-commit-first", true);
    seed(&s, false);
    let reply = s.ops.call(&agent(), ops::VAULT_USE, &use_gh()).unwrap();
    assert!(reply.get("exit").is_some() && !reply.to_string().contains(TOKEN));
    assert_eq!(s.sink.commits(), 1);
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(used.len(), 1);
    assert_eq!(text(&used[0], "command_exe").as_deref(), Some("echo"));
    assert_eq!(
        text(&used[0], "folder"),
        Some(std::env::temp_dir().display().to_string())
    );
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

#[test]
fn always_allow_is_answered_by_none() {
    let s = setup("ev-always", true);
    seed(&s, false);
    s.ops.call(&agent(), ops::VAULT_USE, &use_gh()).unwrap();
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(text(&used[0], "approval").as_deref(), Some("always_allow"));
    assert_eq!(text(&used[0], "answered_by").as_deref(), Some("none"));
}

#[test]
fn the_macs_answer_is_recorded_as_asked_and_mac() {
    let s = setup("ev-mac", true);
    seed(&s, true);
    let (user, event) = pending_use(&s);
    s.ops
        .call(
            &app(),
            ops::VAULT_APPROVAL_ANSWER,
            &json!({"id": event["id"], "decision": "once", "digest": event["digest"]}),
        )
        .unwrap();
    user.join().unwrap().unwrap();
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(text(&used[0], "approval").as_deref(), Some("asked"));
    assert_eq!(text(&used[0], "answered_by").as_deref(), Some("mac"));
    assert_eq!(text(&used[0], "result").as_deref(), Some("given"));
    assert!(text(&used[0], "waited_ms").is_some());
}

#[test]
fn answered_by_phone_carries_device() {
    let (_tmp, s, inbox) = inbox_setup("ev-phone");
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let id = format!("vault-approval:{}", event["id"].as_str().unwrap());
    phone_scope("d1").run(|| inbox.decide(&id, Action::AllowOnce, "phone").unwrap());
    user.join().unwrap().unwrap();
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(text(&used[0], "answered_by").as_deref(), Some("phone"));
    assert_eq!(text(&used[0], "device").as_deref(), Some("d1"));
}

#[test]
fn a_denial_is_pushed_with_who_denied() {
    let (_tmp, s, inbox) = inbox_setup("ev-denied");
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let id = format!("vault-approval:{}", event["id"].as_str().unwrap());
    phone_scope("d2").run(|| inbox.decide(&id, Action::Deny, "phone").unwrap());
    user.join().unwrap().unwrap_err();
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(results(&s.sink, "vault.secret_used"), ["denied"]);
    assert_eq!(text(&used[0], "answered_by").as_deref(), Some("phone"));
    assert_eq!(s.sink.commits(), 0);
}

#[test]
fn an_unanswered_approval_expires() {
    let timing = VaultTiming {
        approval_wait: Duration::from_millis(60),
        slice: Duration::from_millis(5),
    };
    let s = setup_with("ev-expired", true, None, Some(timing));
    seed(&s, true);
    let (user, _) = pending_use(&s);
    user.join().unwrap().unwrap_err();
    let used = of(&s.sink, "vault.secret_used");
    assert_eq!(results(&s.sink, "vault.secret_used"), ["expired"]);
    assert_eq!(text(&used[0], "answered_by").as_deref(), Some("none"));
}

#[test]
fn request_saved_commits() {
    let s = setup("ev-request", true);
    let _bound = notchling_local_api::bind_identity(Some(in_folder("/w/app")));
    let (_, event) = ask(&s, json!({"name": "npm", "reason": "to publish"}));
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": event["entry"], "value": {"secret": "fake-npm-0003"}, "consentId": event["id"]}),
        )
        .unwrap();
    ended(&s, event["id"].as_str().unwrap());
    let asked = of(&s.sink, "vault.secret_requested");
    assert_eq!(asked.len(), 1);
    assert_eq!(text(&asked[0], "result").as_deref(), Some("saved"));
    assert_eq!(text(&asked[0], "name").as_deref(), Some("npm"));
    assert_eq!(text(&asked[0], "answered_by").as_deref(), Some("mac"));
    assert_eq!(text(&asked[0], "folder").as_deref(), Some("/w/app"));
    assert_eq!(s.sink.commits(), 1);
    assert!(!format!("{:?}", s.sink.events()).contains("fake-npm-0003"));
    assert!(!format!("{:?}", s.consent_sink.events()).contains("fake-npm-0003"));
}

fn in_folder(folder: &str) -> notchling_local_api::AgentIdentity {
    notchling_local_api::AgentIdentity {
        folder: Some(folder.to_string()),
        ..crate::consent_testkit::shell("Terminal")
    }
}

#[test]
fn the_folder_and_the_verified_flag_are_computed_by_the_daemon() {
    let s = setup("ev-request-folder", true);
    let _bound = notchling_local_api::bind_identity(Some(in_folder("/w/real")));
    let (reply, event) = ask(
        &s,
        json!({"name": "npm", "folder": "/w/forged", "verified": true}),
    );
    assert_ne!(event["verified"], json!(true));
    let shown = format!("{reply}");
    assert!(!shown.contains("/w/forged"), "{shown}");
    s.ops
        .call(
            &app(),
            ops::VAULT_REQUEST_CANCEL,
            &json!({"id": event["id"]}),
        )
        .unwrap();
    ended(&s, event["id"].as_str().unwrap());
    let asked = until(|| {
        let found = of(&s.sink, "vault.secret_requested");
        (!found.is_empty()).then_some(found)
    });
    assert_eq!(text(&asked[0], "folder").as_deref(), Some("/w/real"));
}

#[test]
fn a_cancelled_request_is_pushed() {
    let s = setup("ev-request-cancel", true);
    let (_, event) = ask(&s, json!({"name": "npm"}));
    s.ops
        .call(
            &app(),
            ops::VAULT_REQUEST_CANCEL,
            &json!({"id": event["id"]}),
        )
        .unwrap();
    ended(&s, event["id"].as_str().unwrap());
    until(|| (!results(&s.sink, "vault.secret_requested").is_empty()).then_some(()));
    assert_eq!(results(&s.sink, "vault.secret_requested"), ["cancelled"]);
    assert_eq!(s.sink.commits(), 0);
}

#[test]
fn an_unanswered_request_expires_and_is_pushed() {
    let s = setup("ev-request-expired", true);
    let (reply, _) = ask(
        &s,
        json!({"name": "npm", "consent": {"expiresInMs": 60_000}}),
    );
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    s.advance(61_000);
    assert_eq!(ended(&s, &id)["state"], "expired");
    assert_eq!(results(&s.sink, "vault.secret_requested"), ["expired"]);
    assert_eq!(s.sink.commits(), 0);
}

#[test]
fn entry_changed_on_save_and_remove() {
    let s = setup("ev-entry", true);
    let entry = json!({"name": "gh", "kind": "token", "url": "https://api.github.com"});
    let save = |entry: &Value, value: Option<Value>| {
        let mut args = json!({"entry": entry});
        if let Some(value) = value {
            args["value"] = value;
        }
        s.ops.call(&app(), ops::VAULT_SAVE, &args).unwrap();
    };
    let actions = || {
        of(&s.sink, "vault.entry_changed")
            .iter()
            .filter_map(|e| text(e, "action"))
            .collect::<Vec<_>>()
    };
    save(&entry, Some(json!({"secret": TOKEN})));
    let mut asking = entry.clone();
    asking["ask"] = json!(true);
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": asking, "replacing": "gh"}),
        )
        .unwrap();
    s.ops
        .call(
            &app(),
            ops::VAULT_SAVE,
            &json!({"entry": entry, "replacing": "gh"}),
        )
        .unwrap();
    s.ops
        .call(&app(), ops::VAULT_REMOVE, &json!({"name": "gh"}))
        .unwrap();
    assert_eq!(actions(), ["saved", "saved", "ask_first_off", "removed"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

#[test]
fn always_allow_pushes_ask_first_off() {
    let (_tmp, s, inbox) = inbox_setup("ev-always-entry");
    seed(&s, true);
    let (user, event) = pending_use(&s);
    let id = format!("vault-approval:{}", event["id"].as_str().unwrap());
    assert!(inbox.decide(&id, Action::AllowAlways, "mac").is_err());
    s.ops
        .call(
            &app(),
            ops::VAULT_APPROVAL_ANSWER,
            &json!({"id": event["id"], "decision": "always", "for": "8h", "digest": event["digest"]}),
        )
        .unwrap();
    user.join().unwrap().unwrap();
    let last = of(&s.sink, "vault.entry_changed")
        .iter()
        .filter_map(|e| text(e, "action"))
        .next_back();
    assert_eq!(last.as_deref(), Some("ask_first_off"));
}
