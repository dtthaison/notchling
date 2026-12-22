use super::*;
use crate::switches::restart::{Area, RestartNotice};
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::json;
use std::io;
use std::sync::Arc;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Script = Box<dyn Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync>;

struct Fake {
    calls: Calls,
    answer: Script,
}

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let result = (self.answer)(op, &args);
        lock(&self.calls).push((op.to_owned(), args));
        result
    }
}

struct Memory(Arc<Mutex<bool>>);

impl Choice for Memory {
    fn get(&self) -> bool {
        *lock(&self.0)
    }
    fn set(&self, on: bool) -> Result<(), String> {
        *lock(&self.0) = on;
        Ok(())
    }
}

fn fake(
    answer: impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> (Bridge, Calls, Arc<Mutex<bool>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let chosen = Arc::new(Mutex::new(false));
    let bridge = Bridge::over(Box::new(Fake {
        calls: calls.clone(),
        answer: Box::new(answer),
    }))
    .with_choice(Box::new(Memory(chosen.clone())));
    (bridge, calls, chosen)
}

fn ops_of(calls: &Calls) -> Vec<String> {
    lock(calls).iter().map(|(op, _)| op.clone()).collect()
}

fn gone() -> ClientError {
    ClientError::NotRunning(io::Error::from(io::ErrorKind::NotFound))
}

fn daemon(state: &'static str) -> impl Fn(&str, &Value) -> Result<Value, ClientError> {
    move |op, _| {
        Ok(match op {
            "bridge.status" | "bridge.set" => json!({"state": state, "port": 47821}),
            "bridge.devices" => json!({"devices": [
                {"id": "d1", "name": "Pixel", "platform": "android"},
                {"id": "d2", "name": "iPhone", "platform": "ios"}]}),
            "bridge.tunnel.status" => json!({"enabled": false}),
            "bridge.pair.begin" => json!({"code": "K7M4XQ2P", "payload": "{\"v\":1}",
                                          "expires_at": 1_800_000_300_000_i64}),
            _ => json!({}),
        })
    }
}

#[test]
fn nothing_is_known_until_the_daemon_answers() {
    let (bridge, calls, _) = fake(daemon("running"));
    assert_eq!(bridge.snapshot(), Snapshot::detached());
    assert!(calls.lock().map(|c| c.is_empty()).unwrap_or(false));
}

#[test]
fn refresh_reads_status_phones_and_tunnel() {
    let (bridge, calls, _) = fake(daemon("running"));
    bridge.refresh();
    let s = bridge.snapshot();
    assert!(s.attached);
    assert_eq!(s.state, BridgeState::On(Some(47821)));
    assert_eq!(s.devices.len(), 2);
    assert!(s.tunnel.is_some());
    assert_eq!(s.error, None);
    assert_eq!(
        ops_of(&calls),
        ["bridge.status", "bridge.devices", "bridge.tunnel.status"]
    );
}

#[test]
fn a_remembered_choice_never_turns_the_bridge_on_it_only_offers_the_notice() {
    let (bridge, calls, chosen) = fake(|op, _| match op {
        "bridge.status" => Ok(json!({"state": "off"})),
        "bridge.set" => Ok(json!({"state": "running", "port": 47821})),
        _ => Ok(json!({"devices": []})),
    });
    let notice = Arc::new(RestartNotice::default());
    let bridge = bridge.with_restart(notice.clone());
    bridge.refresh();
    assert_eq!(notice.state().offer(), []);
    *lock(&chosen) = true;
    bridge.refresh();
    bridge.refresh();
    assert_eq!(bridge.snapshot().state, BridgeState::Off);
    assert!(!ops_of(&calls).contains(&"bridge.set".to_owned()));
    assert_eq!(notice.state().offer(), [Area::Bridge]);
    assert_eq!(bridge.choose(true), Ok(()));
    assert_eq!(notice.state().offer(), []);
}

#[test]
fn off_reaches_the_daemon_even_when_the_choice_cant_be_kept() {
    let calls: Calls = Arc::default();
    let bridge = Bridge::over(Box::new(Fake {
        calls: calls.clone(),
        answer: Box::new(daemon("off")),
    }))
    .with_choice(Box::new(Broken));
    assert_eq!(bridge.choose(false), Ok(()));
    assert_eq!(ops_of(&calls), ["bridge.set"]);
}

struct Broken;

impl Choice for Broken {
    fn get(&self) -> bool {
        true
    }
    fn set(&self, _: bool) -> Result<(), String> {
        Err("settings file can't be read".into())
    }
}

#[test]
fn a_lost_daemon_detaches_and_forgets() {
    let up = Arc::new(Mutex::new(true));
    let flag = up.clone();
    let inner = daemon("running");
    let (bridge, _, _) = fake(move |op, args| {
        if *lock(&flag) {
            inner(op, args)
        } else {
            Err(gone())
        }
    });
    bridge.refresh();
    assert!(bridge.snapshot().attached);
    *lock(&up) = false;
    bridge.refresh();
    assert_eq!(bridge.snapshot(), Snapshot::detached());
}

#[test]
fn a_daemon_without_the_bridge_is_attached_with_a_reason() {
    let (bridge, _, _) = fake(|_, _| {
        Err(ClientError::Api(ApiError::new(
            ErrorCode::UnknownOp,
            "unknown op bridge.status",
        )))
    });
    bridge.refresh();
    let s = bridge.snapshot();
    assert!(s.attached, "a refusal is an answer");
    assert_eq!(s.state, BridgeState::Off);
    assert_eq!(s.error.as_deref(), Some("unknown op bridge.status"));
}

#[test]
fn choosing_keeps_the_choice_and_tells_the_daemon() {
    let (bridge, calls, chosen) = fake(daemon("running"));
    assert_eq!(bridge.choose(true), Ok(()));
    assert!(*lock(&chosen));
    assert!(bridge.snapshot().state.is_on());
    assert_eq!(
        lock(&calls).first().cloned(),
        Some(("bridge.set".to_owned(), json!({"on": true})))
    );
    let (bridge, _, chosen) = fake(daemon("off"));
    *lock(&chosen) = true;
    assert_eq!(bridge.choose(false), Ok(()));
    assert!(!*lock(&chosen));
    assert_eq!(bridge.snapshot().state, BridgeState::Off);
}

#[test]
fn turning_the_bridge_off_drops_the_code_on_show() {
    let (bridge, _, _) = fake(|op, a| match op {
        "bridge.set" => {
            Ok(json!({"state": if a["on"] == json!(true) { "running" } else { "off" }}))
        }
        other => daemon("running")(other, a),
    });
    bridge.refresh();
    assert_eq!(bridge.begin_pairing(), Ok(()));
    assert!(bridge.snapshot().pairing.is_some());
    assert_eq!(bridge.choose(false), Ok(()));
    assert_eq!(bridge.snapshot().pairing, None);
}

#[test]
fn a_refused_switch_says_why_and_keeps_the_state() {
    let (bridge, _, _) = fake(|op, _| match op {
        "bridge.set" => Err(ClientError::Api(ApiError::new(
            ErrorCode::Failed,
            "port 47821 is busy",
        ))),
        _ => Ok(json!({"state": "off"})),
    });
    bridge.refresh();
    assert_eq!(bridge.choose(true), Err("port 47821 is busy".to_owned()));
    let s = bridge.snapshot();
    assert_eq!(s.state, BridgeState::Off);
    assert_eq!(s.error.as_deref(), Some("port 47821 is busy"));
}

#[test]
fn pairing_and_revoking_are_refused_unsent_while_the_bridge_is_off() {
    let (bridge, calls, _) = fake(daemon("off"));
    assert_eq!(bridge.begin_pairing(), Err(DETACHED_MESSAGE.to_owned()));
    bridge.refresh();
    let before = lock(&calls).len();
    assert_eq!(bridge.begin_pairing(), Err(OFF_MESSAGE.to_owned()));
    assert_eq!(bridge.revoke("d1"), Err(OFF_MESSAGE.to_owned()));
    assert_eq!(lock(&calls).len(), before, "nothing reached the daemon");
}

#[test]
fn pairing_keeps_the_code_and_revoking_removes_the_phone() {
    let (bridge, calls, _) = fake(daemon("running"));
    bridge.refresh();
    assert_eq!(bridge.begin_pairing(), Ok(()));
    let pairing = bridge.snapshot().pairing;
    assert_eq!(pairing.as_ref().map(|p| p.code.as_str()), Some("K7M4XQ2P"));
    bridge.close_pairing();
    assert_eq!(bridge.snapshot().pairing, None);
    assert_eq!(bridge.revoke("d1"), Ok(()));
    let ids: Vec<String> = bridge
        .snapshot()
        .devices
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, ["d2"]);
    let revoke = lock(&calls)
        .iter()
        .find(|(op, _)| op == "bridge.revoke")
        .map(|(_, a)| a.clone());
    assert_eq!(revoke, Some(json!({"device": "d1"})));
}

#[test]
fn a_pairing_the_app_cannot_read_is_an_error() {
    let (bridge, _, _) = fake(|op, a| match op {
        "bridge.pair.begin" => Ok(json!({"code": "ABCD"})),
        other => daemon("running")(other, a),
    });
    bridge.refresh();
    assert!(bridge.begin_pairing().is_err());
    assert_eq!(bridge.snapshot().pairing, None);
    assert!(bridge.snapshot().error.is_some());
}

#[test]
fn a_bridge_that_goes_off_by_itself_drops_the_code() {
    let state = Arc::new(Mutex::new("running"));
    let seen = state.clone();
    let (bridge, _, _) = fake(move |op, a| match op {
        "bridge.status" => Ok(json!({"state": *lock(&seen)})),
        other => daemon("running")(other, a),
    });
    bridge.refresh();
    assert_eq!(bridge.begin_pairing(), Ok(()));
    *lock(&state) = "off";
    bridge.refresh();
    assert_eq!(bridge.snapshot().pairing, None);
}

#[test]
fn a_fixed_bridge_never_calls_and_refuses() {
    let bridge = Bridge::fixed(Snapshot::detached());
    bridge.refresh();
    assert_eq!(bridge.choose(true), Err(DETACHED_MESSAGE.to_owned()));
    assert_eq!(bridge.begin_pairing(), Err(DETACHED_MESSAGE.to_owned()));
    assert_eq!(bridge.revoke("d1"), Err(DETACHED_MESSAGE.to_owned()));
    assert_eq!(bridge.snapshot(), Snapshot::detached());
}
#[test]
fn a_restore_is_not_saved_as_a_new_choice() {
    let (bridge, _, chosen) = fake(daemon("running"));
    bridge.choose_as(true, true).unwrap();
    assert!(!*lock(&chosen));
    bridge.choose_as(true, false).unwrap();
    assert!(*lock(&chosen));
}

struct Waiting(Mutex<std::sync::mpsc::Receiver<()>>);

impl Choice for Waiting {
    fn get(&self) -> bool {
        let _ = lock(&self.0).recv_timeout(std::time::Duration::from_secs(20));
        false
    }
    fn set(&self, _: bool) -> Result<(), String> {
        Ok(())
    }
}

fn seen_while_the_keychain_waits(seen: impl Fn() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < end {
        if seen() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

#[test]
fn the_bridge_shows_its_state_before_the_keychain_is_read() {
    let (release, wait) = std::sync::mpsc::channel();
    let bridge = Bridge::over(Box::new(Fake {
        calls: Arc::default(),
        answer: Box::new(daemon("running")),
    }))
    .with_choice(Box::new(Waiting(Mutex::new(wait))))
    .with_restart(Arc::default());
    std::thread::scope(|threads| {
        threads.spawn(|| bridge.refresh());
        let shown = seen_while_the_keychain_waits(|| bridge.snapshot().attached);
        drop(release);
        assert!(shown);
    });
}

#[test]
fn sessions_shows_its_state_before_the_keychain_is_read() {
    let (release, wait) = std::sync::mpsc::channel();
    let actions = crate::actions::Actions::over(Box::new(Fake {
        calls: Arc::default(),
        answer: Box::new(|_, _| Ok(json!({"acting": true}))),
    }))
    .with_choice(Box::new(Waiting(Mutex::new(wait))))
    .with_restart(Arc::default());
    std::thread::scope(|threads| {
        threads.spawn(|| actions.refresh());
        let shown =
            seen_while_the_keychain_waits(|| actions.acting(true) == crate::acting::Acting::On);
        drop(release);
        assert!(shown);
    });
}
