use crate::account_ids::AccountIds;
use crate::event_assert::{of, text};
use crate::limits_sources::ProviderLimits;
use crate::providers_add_tests::{attempt_of, begin};
use crate::providers_ops_tests::{codex_login, Rig};
use crate::providers_record::{LastSwitched, Recorder, Unread};
use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::limits::sources::{LimitWhy, ProviderSource};
use notchling_engine::providers::{AccountError, AccountProvider, SwitchWhy};
use notchling_events::kinds::choices::{LimitWindow, Provider};
use notchling_events::MemorySink;
use notchling_local_api::ops;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;

struct Last(Option<String>);

impl LastSwitched for Last {
    fn last(&self, _provider: Provider) -> Result<Option<String>, Unread> {
        Ok(self.0.clone())
    }
}

struct Late {
    readable: Arc<AtomicBool>,
    last: String,
}

impl LastSwitched for Late {
    fn last(&self, _provider: Provider) -> Result<Option<String>, Unread> {
        if !self.readable.load(Ordering::SeqCst) {
            return Err(Unread);
        }
        Ok(Some(self.last.clone()))
    }
}

fn recording(rig: &Rig, last: Option<String>) -> (Arc<MemorySink>, Arc<Recorder>) {
    recording_from(rig, Arc::new(Last(last)))
}

fn recording_from(rig: &Rig, history: Arc<dyn LastSwitched>) -> (Arc<MemorySink>, Arc<Recorder>) {
    let sink = Arc::new(MemorySink::new());
    let recorder = Arc::new(Recorder::new(
        sink.clone(),
        history,
        AccountIds::in_dir(&rig.root.join("daemon")),
        rig.room.clone(),
    ));
    rig.ops.attach_recorder(recorder.clone());
    (sink, recorder)
}

fn opaque(rig: &Rig, provider: &str, raw: &str) -> String {
    AccountIds::in_dir(&rig.root.join("daemon"))
        .id(provider, raw)
        .unwrap()
}

fn moves(sink: &MemorySink) -> Vec<(Option<String>, String, String)> {
    of(sink, "account.switched")
        .iter()
        .map(|e| {
            (
                text(e, "from"),
                text(e, "to").unwrap(),
                text(e, "cause").unwrap(),
            )
        })
        .collect()
}

fn logins(sink: &MemorySink) -> Vec<(String, String, String)> {
    of(sink, "account.login")
        .iter()
        .map(|e| {
            (
                text(e, "provider").unwrap(),
                text(e, "account").unwrap(),
                text(e, "action").unwrap(),
            )
        })
        .collect()
}

fn no_address(sink: &MemorySink) {
    let said = format!("{:?}", sink.events());
    assert!(!said.contains('@'), "{said}");
}

fn list(rig: &Rig) {
    rig.call(ops::PROVIDERS_LIST, json!({})).unwrap();
}

fn signed_in(rig: &Rig, email: &str, user: &str, workspace: &str) {
    std::fs::write(rig.codex_auth(), codex_login(email, user, workspace)).unwrap();
    list(rig);
}

fn switch(rig: &Rig, id: &str) -> Result<serde_json::Value, notchling_local_api::ApiError> {
    rig.call(
        ops::PROVIDERS_SWITCH,
        json!({"provider": "codex", "id": id, "confirm": true}),
    )
}

fn codex_rig(tag: &str) -> Rig {
    Rig::new(tag, true, FakeProcs::new(), FakeApps::new())
}

#[test]
fn a_change_noticed_at_a_sync_and_a_switch_by_hand_are_recorded_with_their_cause() {
    let rig = codex_rig("rechand");
    let (sink, _) = recording(&rig, None);
    signed_in(&rig, "a@example.com", "u1", "w1");
    assert!(moves(&sink).is_empty(), "the first sight is not a change");
    let (a, b) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
    );

    signed_in(&rig, "b@example.com", "u2", "w2");
    assert_eq!(
        moves(&sink),
        [(Some(a.clone()), b.clone(), "other".to_string())]
    );

    switch(&rig, "u1:w1").unwrap();
    list(&rig);
    assert_eq!(
        moves(&sink),
        [
            (Some(a.clone()), b.clone(), "other".to_string()),
            (Some(b), a, "user".to_string()),
        ]
    );
    let providers: Vec<_> = of(&sink, "account.switched")
        .iter()
        .filter_map(|e| text(e, "provider"))
        .collect();
    assert_eq!(providers, ["codex", "codex"]);
    no_address(&sink);
}

#[test]
fn a_history_that_could_not_be_read_is_read_again_before_anything_is_recorded() {
    let rig = codex_rig("recunread");
    let (a, b) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
    );
    let readable = Arc::new(AtomicBool::new(false));
    let (sink, _) = recording_from(
        &rig,
        Arc::new(Late {
            readable: readable.clone(),
            last: a.clone(),
        }),
    );
    signed_in(&rig, "b@example.com", "u2", "w2");
    assert!(moves(&sink).is_empty(), "{:?}", moves(&sink));

    readable.store(true, Ordering::SeqCst);
    list(&rig);
    assert_eq!(moves(&sink), [(Some(a), b, "other".to_string())]);
}

#[test]
fn a_switch_by_hand_is_recorded_though_the_history_cannot_be_read() {
    let rig = codex_rig("recunreadswitch");
    let a = opaque(&rig, "codex", "u1:w1");
    let readable = Arc::new(AtomicBool::new(false));
    let (sink, _) = recording_from(
        &rig,
        Arc::new(Late {
            readable: readable.clone(),
            last: a.clone(),
        }),
    );
    signed_in(&rig, "a@example.com", "u1", "w1");
    signed_in(&rig, "b@example.com", "u2", "w2");
    assert!(moves(&sink).is_empty(), "{:?}", moves(&sink));

    switch(&rig, "u1:w1").unwrap();
    readable.store(true, Ordering::SeqCst);
    list(&rig);
    assert_eq!(moves(&sink), [(None, a, "user".to_string())]);
}

fn results(sink: &MemorySink) -> Vec<String> {
    of(sink, "account.login")
        .iter()
        .map(|e| text(e, "result").unwrap())
        .collect()
}

#[test]
fn a_switch_that_failed_is_not_recorded() {
    let rig = codex_rig("recfail");
    let (sink, _) = recording(&rig, None);
    signed_in(&rig, "a@example.com", "u1", "w1");
    assert!(switch(&rig, "u9:w9").is_err());
    assert!(sink.events().is_empty(), "{:?}", sink.events());
}

#[test]
fn a_removal_that_failed_is_recorded_as_failed_for_every_tool() {
    let rig = codex_rig("recfailremove");
    let (sink, _) = recording(&rig, None);
    signed_in(&rig, "a@example.com", "u1", "w1");
    rig.keychain.fail_deletes(true);
    std::fs::create_dir_all(rig.root.join("state/desktop/uuid-a.cookies/held")).unwrap();
    let tools = [
        ("codex", "codex", "u1:w1"),
        ("antigravity", "agy", "email:a@example.com"),
        ("claudeDesktop", "claude_desktop", "uuid-a"),
    ];
    let mut expected = vec![];
    for (provider, tool, id) in tools {
        let args = json!({"provider": provider, "id": id});
        assert!(rig.call(ops::PROVIDERS_REMOVE, args).is_err(), "{provider}");
        expected.push((
            tool.to_string(),
            opaque(&rig, provider, id),
            "removed".to_string(),
        ));
    }
    assert_eq!(logins(&sink), expected);
    assert_eq!(results(&sink), ["failed", "failed", "failed"]);
    assert_eq!(sink.events().len(), 3, "{:?}", sink.events());
    no_address(&sink);
}

#[test]
fn a_switch_is_recorded_with_its_own_account_not_the_one_in_use_when_it_ends() {
    let rig = codex_rig("recorder-order");
    let sink = Arc::new(MemorySink::new());
    let recorder = Recorder::new(
        sink.clone(),
        Arc::new(Last(None)),
        AccountIds::in_dir(&rig.root.join("daemon")),
        rig.room.clone(),
    );
    let store = codex_store(&rig);
    for (email, user, workspace) in [
        ("a@example.com", "u1", "w1"),
        ("b@example.com", "u2", "w2"),
        ("c@example.com", "u3", "w3"),
    ] {
        std::fs::write(rig.codex_auth(), codex_login(email, user, workspace)).unwrap();
        store.sync(false);
    }
    std::thread::scope(|scope| {
        let (switched, limit_switched) = channel();
        let (hand, hand_switched) = channel::<()>();
        let (recorder, store) = (&recorder, &store);
        let limit = scope.spawn(move || {
            recorder.switch(store, "u1:w1", SwitchWhy::limit(None, None), || {
                store.switch_to("u1:w1")?;
                switched.send(()).unwrap();
                hand_switched.recv().unwrap();
                Ok(())
            })
        });
        limit_switched.recv().unwrap();
        recorder
            .switch(store, "u2:w2", SwitchWhy::USER, || {
                store.switch_to("u2:w2")?;
                hand.send(()).unwrap();
                limit.join().unwrap()
            })
            .unwrap();
    });
    let (a, b, c) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
        opaque(&rig, "codex", "u3:w3"),
    );
    assert_eq!(
        moves(&sink),
        [
            (Some(c), a.clone(), "limit_auto".to_string()),
            (Some(a), b, "user".to_string()),
        ]
    );
}

#[test]
fn a_sign_in_cancelled_during_a_switch_records_no_move_of_its_own() {
    let rig = codex_rig("recorder-cancelled");
    let sink = Arc::new(MemorySink::new());
    let recorder = Recorder::new(
        sink.clone(),
        Arc::new(Last(None)),
        AccountIds::in_dir(&rig.root.join("daemon")),
        rig.room.clone(),
    );
    let store = codex_store(&rig);
    for (email, user, workspace) in [("a@example.com", "u1", "w1"), ("b@example.com", "u2", "w2")] {
        std::fs::write(rig.codex_auth(), codex_login(email, user, workspace)).unwrap();
        store.sync(false);
    }
    recorder.noticed(&store);
    let (a, b) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
    );

    recorder
        .switch(&store, "u1:w1", SwitchWhy::limit(None, None), || {
            store.switch_to("u1:w1")?;
            drop(recorder.moving(&store));
            Ok(())
        })
        .unwrap();
    let limit = (Some(b), a, "limit_auto".to_string());
    assert_eq!(moves(&sink), std::slice::from_ref(&limit));

    let failed = recorder.switch(&store, "u2:w2", SwitchWhy::limit(None, None), || {
        store.switch_to("u2:w2")?;
        drop(recorder.moving(&store));
        store.switch_to("u1:w1")?;
        Err(AccountError::new("rolled back"))
    });
    assert!(failed.is_err());
    assert_eq!(moves(&sink), [limit]);
}

fn codex_store(rig: &Rig) -> CodexStore {
    CodexStore::new(
        CodexDeps {
            keychain: rig.keychain.clone(),
            http: rig.http.clone(),
            procs: rig.procs.clone(),
            apps: rig.apps.clone(),
            clock: Arc::new(|| 1_000_000.0),
        },
        CodexPaths {
            home: rig.root.join("codex"),
            state_dir: rig.root.join("state"),
            data_dir: rig.root.clone(),
        },
    )
}

#[test]
fn a_restart_records_only_a_change_made_while_it_was_not_running() {
    let rig = codex_rig("recrestart");
    let a = opaque(&rig, "codex", "u1:w1");
    let (sink, _) = recording(&rig, Some(a.clone()));
    signed_in(&rig, "a@example.com", "u1", "w1");
    assert!(moves(&sink).is_empty());

    let rig = codex_rig("recrestartmoved");
    let (before, after) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
    );
    let (sink, _) = recording(&rig, Some(before.clone()));
    signed_in(&rig, "b@example.com", "u2", "w2");
    assert_eq!(moves(&sink), [(Some(before), after, "other".to_string())]);
}

#[test]
fn an_add_and_a_removal_are_recorded_without_the_address_in_an_antigravity_id() {
    let rig = Rig::new("recaddagy", true, FakeProcs::new(), FakeApps::new());
    let (sink, _) = recording(&rig, None);
    let token = rig.root.join("gemini/jetski-standalone-oauth-token");
    std::fs::create_dir_all(token.parent().unwrap()).unwrap();
    let sign_in = |email: &str| {
        let login = json!({"auth_method": "keyring", "id_token_email": email,
            "token": {"access_token": "t", "refresh_token": "r"}});
        std::fs::write(&token, login.to_string()).unwrap();
    };
    sign_in("a@example.com");
    let attempt = attempt_of(&begin(&rig.ops, "antigravity").unwrap());
    sign_in("b@example.com");
    rig.wait_for(|e| e["reason"] == "add" && e["state"] == "done" && e["attempt"] == attempt);
    let (a, b) = (
        opaque(&rig, "antigravity", "email:a@example.com"),
        opaque(&rig, "antigravity", "email:b@example.com"),
    );
    let added = ("agy".to_string(), b.clone(), "added".to_string());
    assert_eq!(logins(&sink), std::slice::from_ref(&added));
    assert_eq!(moves(&sink), [(Some(a), b.clone(), "user".to_string())]);

    rig.call(
        ops::PROVIDERS_REMOVE,
        json!({"provider": "antigravity", "id": "email:a@example.com"}),
    )
    .unwrap();
    let removed = (
        "agy".to_string(),
        opaque(&rig, "antigravity", "email:a@example.com"),
        "removed".to_string(),
    );
    assert_eq!(logins(&sink), [added, removed]);
    no_address(&sink);
}

#[test]
fn a_switch_at_a_limit_is_recorded_as_one_and_announced_once() {
    let rig = codex_rig("reclimit");
    let (sink, recorder) = recording(&rig, None);
    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: rig.keychain.clone(),
            http: rig.http.clone(),
            procs: rig.procs.clone(),
            apps: rig.apps.clone(),
            clock: Arc::new(|| 1_000_000.0),
        },
        CodexPaths {
            home: rig.root.join("codex"),
            state_dir: rig.root.join("state"),
            data_dir: rig.root.clone(),
        },
    ));
    let limits = ProviderLimits::new(rig.flag.clone(), store).recording(recorder);
    std::fs::write(rig.codex_auth(), codex_login("a@example.com", "u1", "w1")).unwrap();
    limits.sync_usage();
    std::fs::write(rig.codex_auth(), codex_login("b@example.com", "u2", "w2")).unwrap();
    limits.sync_usage();
    let (a, b) = (
        opaque(&rig, "codex", "u1:w1"),
        opaque(&rig, "codex", "u2:w2"),
    );
    assert_eq!(
        moves(&sink),
        [(Some(a.clone()), b.clone(), "other".to_string())]
    );
    assert!(rig.events().is_empty());

    let why = LimitWhy {
        window: Some(LimitWindow::FiveHour),
        used_pct: Some(99.4),
    };
    limits.switch_for_limit("u1:w1", &why).unwrap();
    limits.sync_usage();
    assert_eq!(moves(&sink)[1..], [(Some(b), a, "limit_auto".to_string())]);
    let switched = of(&sink, "account.switched").pop().unwrap();
    assert_eq!(text(&switched, "window").as_deref(), Some("five_hour"));
    assert_eq!(text(&switched, "used_pct").as_deref(), Some("99"));
    assert_eq!(
        rig.events(),
        [json!({
            "provider": "codex", "reason": "switch", "id": "u1:w1",
            "state": "done", "cause": "limit_auto",
        })]
    );
    no_address(&sink);
}
