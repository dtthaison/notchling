use crate::acting_ops_tests::FakeRoom;
use crate::providers_ops::ProvidersOps;
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::providers::{
    AccountError, AccountProvider, AddProgress, AddStarted, Capabilities, ProviderId,
    ProviderRegistry, ProviderState, RefreshDone, RefreshFailure,
};
use notchling_local_api::{ops, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

struct Reader {
    id: &'static str,
    capable: bool,
    check: Mutex<Result<(), &'static str>>,
    outcome: Mutex<Result<(), &'static str>>,
    gate: Option<Arc<Gate>>,
    reads: Mutex<Vec<String>>,
    stops: std::sync::atomic::AtomicUsize,
}

impl Reader {
    fn new(id: &'static str, capable: bool) -> Arc<Reader> {
        Arc::new(Reader {
            id,
            capable,
            check: Mutex::new(Ok(())),
            outcome: Mutex::new(Ok(())),
            gate: None,
            reads: Mutex::new(vec![]),
            stops: std::sync::atomic::AtomicUsize::new(0),
        })
    }
}

impl AccountProvider for Reader {
    fn id(&self) -> ProviderId {
        self.id.into()
    }
    fn title(&self) -> &'static str {
        "Reader"
    }
    fn capabilities(&self) -> Capabilities {
        if self.capable {
            Capabilities::USAGE.with(Capabilities::REFRESH_INACTIVE)
        } else {
            Capabilities::USAGE
        }
    }
    fn state(&self) -> ProviderState {
        ProviderState::default()
    }
    fn sync(&self, _force: bool) {}
    fn refresh_check(&self, _id: &str) -> Result<(), &'static str> {
        *self.check.lock().unwrap()
    }
    fn refresh_inactive(&self, id: &str) -> Result<RefreshDone, RefreshFailure> {
        self.reads.lock().unwrap().push(id.to_string());
        if let Some(gate) = &self.gate {
            let mut open = gate.open.lock().unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !*open && Instant::now() < deadline {
                open = gate
                    .changed
                    .wait_timeout(open, Duration::from_millis(20))
                    .unwrap()
                    .0;
            }
        }
        match *self.outcome.lock().unwrap() {
            Ok(()) => Ok(RefreshDone {
                fetched: 12.0,
                source: "cli",
                trace: json!({"form": "usage", "identity_ok": true}),
            }),
            Err(code) => Err(RefreshFailure {
                code,
                trace: json!({"exit": 1}),
            }),
        }
    }
    fn stop_refresh(&self) {
        self.stops.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn logged_as(&self) -> Option<notchling_events::kinds::choices::Provider> {
        None
    }

    fn switch_for(
        &self,
        _id: &str,
        _why: &notchling_engine::providers::SwitchWhy,
    ) -> Result<(), AccountError> {
        Ok(())
    }
    fn begin_add(&self) -> Result<AddStarted, AccountError> {
        Ok(AddStarted::default())
    }
    fn poll_add(&self) -> AddProgress {
        AddProgress::Idle
    }
    fn cancel_add(&self) {}
    fn remove(&self, _id: &str) -> Result<(), AccountError> {
        Ok(())
    }
    fn switch_failure_title(&self) -> &'static str {
        "Couldn't switch Reader"
    }
}

fn rig(readers: Vec<Arc<Reader>>, on: bool) -> (ProvidersOps, Arc<FakeRoom>) {
    let mut registry = ProviderRegistry::new();
    for reader in readers {
        registry.register(reader);
    }
    let room = Arc::new(FakeRoom::default());
    let ops = ProvidersOps::new(
        SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, on),
        registry,
        room.clone(),
    );
    (ops, room)
}

fn args(provider: &str) -> Value {
    json!({"provider": provider, "id": "acct-2"})
}

fn wait_event(room: &FakeRoom) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(found) = room.named("providers.changed").into_iter().next() {
            return found;
        }
        assert!(Instant::now() < deadline, "no providers.changed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_op_is_app_tier_and_listed() {
    let (ops, _) = rig(vec![Reader::new("reader", true)], true);
    assert_eq!(ops.spec(ops::PROVIDERS_REFRESH), Some(OpSpec::APP));
}

#[test]
fn a_refresh_reads_once_and_publishes_one_redacted_event() {
    let reader = Reader::new("reader", true);
    let (ops, room) = rig(vec![reader.clone()], true);
    let reply = ops.call(ops::PROVIDERS_REFRESH, &args("reader")).unwrap();
    assert_eq!(reply["state"], "refreshed");
    assert_eq!(reply["source"], "cli");
    assert_eq!(reply["id"], "acct-2");
    assert_eq!(*reader.reads.lock().unwrap(), vec!["acct-2".to_string()]);
    let events = room.named("providers.changed");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["reason"], "usage");
    assert_eq!(events[0]["refresh"], "done");
    assert_eq!(events[0]["id"], "acct-2");
    assert_eq!(events[0]["provider"], "reader");
    assert!(events[0]["trace"]["identity_ok"].as_bool().unwrap());
}

#[test]
fn a_failure_is_an_error_with_a_reason_and_an_event() {
    let reader = Reader::new("reader", true);
    *reader.outcome.lock().unwrap() = Err("sign_in");
    let (ops, room) = rig(vec![reader], true);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("reader"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Failed);
    assert_eq!(error.data.as_ref().unwrap()["reason"], "sign_in");
    assert_eq!(error.data.as_ref().unwrap()["trace"]["exit"], 1);
    let event = wait_event(&room);
    assert_eq!(event["refresh"], "failed");
    assert_eq!(event["error"], "sign_in");
}

#[test]
fn a_refusal_comes_before_any_read() {
    let reader = Reader::new("reader", true);
    *reader.check.lock().unwrap() = Err("active");
    let (ops, room) = rig(vec![reader.clone()], true);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("reader"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Failed);
    assert_eq!(error.data.as_ref().unwrap()["reason"], "active");
    assert!(reader.reads.lock().unwrap().is_empty());
    assert!(room.named("providers.changed").is_empty());
}

#[test]
fn a_tool_that_cannot_refresh_is_a_bad_request() {
    let (ops, _) = rig(vec![Reader::new("plain", false)], true);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("plain"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BadRequest);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("nothing"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BadRequest);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &json!({"provider": "plain"}))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BadRequest);
}

#[test]
fn with_accounts_off_nothing_is_read() {
    let reader = Reader::new("reader", true);
    let (ops, room) = rig(vec![reader.clone()], false);
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("reader"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, ACCOUNTS_OFF);
    assert!(reader.reads.lock().unwrap().is_empty());
    assert!(room.named("providers.changed").is_empty());
}

#[test]
fn a_slow_read_answers_refreshing_and_ends_with_an_event() {
    let gate = Arc::new(Gate {
        open: Mutex::new(false),
        changed: Condvar::new(),
    });
    let reader = Arc::new(Reader {
        gate: Some(gate.clone()),
        ..Arc::try_unwrap(Reader::new("reader", true)).ok().unwrap()
    });
    let (ops, room) = rig(vec![reader], true);
    ops.set_reply_wait(Duration::from_millis(30));
    let reply = ops.call(ops::PROVIDERS_REFRESH, &args("reader")).unwrap();
    assert_eq!(reply["state"], "refreshing");
    assert!(room.named("providers.changed").is_empty());
    *gate.open.lock().unwrap() = true;
    gate.changed.notify_all();
    let event = wait_event(&room);
    assert_eq!(event["refresh"], "done");
}

#[test]
fn the_check_helper_answers_for_the_account_cards() {
    let reader = Reader::new("reader", true);
    let (ops, _) = rig(vec![reader.clone(), Reader::new("plain", false)], true);
    assert_eq!(ops.refresh_check("reader", "a"), Ok(()));
    *reader.check.lock().unwrap() = Err("cooldown");
    assert_eq!(ops.refresh_check("reader", "a"), Err("cooldown"));
    assert_eq!(ops.refresh_check("plain", "a"), Err("unsupported"));
    assert_eq!(ops.refresh_check("none", "a"), Err("unsupported"));
}

#[test]
fn an_email_id_is_masked_in_the_reply_and_the_event() {
    let reader = Reader::new("reader", true);
    let (ops, room) = rig(vec![reader.clone()], true);
    let raw = "email:person@example.com";
    let reply = ops
        .call(
            ops::PROVIDERS_REFRESH,
            &json!({"provider": "reader", "id": raw}),
        )
        .unwrap();
    assert_eq!(reply["id"], "email:p***@e***.com");
    assert_eq!(*reader.reads.lock().unwrap(), vec![raw.to_string()]);
    let events = room.named("providers.changed");
    assert_eq!(events[0]["id"], "email:p***@e***.com");
    assert!(!Value::Array(events).to_string().contains("person@example"));
}

#[test]
fn a_failed_refresh_event_masks_an_email_id_too() {
    let reader = Reader::new("reader", true);
    *reader.outcome.lock().unwrap() = Err("sign_in");
    let (ops, room) = rig(vec![reader], true);
    let _ = ops.call(
        ops::PROVIDERS_REFRESH,
        &json!({"provider": "reader", "id": "email:person@example.com"}),
    );
    let event = wait_event(&room);
    assert_eq!(event["id"], "email:p***@e***.com");
}

#[test]
fn closing_stops_every_providers_refresh_even_with_accounts_off() {
    let one = Reader::new("one", true);
    let two = Reader::new("two", true);
    let (ops, _) = rig(vec![one.clone(), two.clone()], false);
    ops.close();
    assert_eq!(one.stops.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(two.stops.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn nothing_is_read_once_closing_has_begun() {
    let reader = Reader::new("reader", true);
    let (ops, room) = rig(vec![reader.clone()], true);
    ops.close();
    let error = ops
        .call(ops::PROVIDERS_REFRESH, &args("reader"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::BadRequest);
    assert!(reader.reads.lock().unwrap().is_empty());
    assert!(room.named("providers.changed").is_empty());
}
