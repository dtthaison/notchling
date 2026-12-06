use std::sync::{Arc, Mutex};

use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use crate::accounts::store::{Accounts, Snapshot};
use crate::actions::Transport;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Script = Box<dyn Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync>;

struct Fake {
    calls: Calls,
    answer: Script,
}

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.calls
            .lock()
            .unwrap()
            .push((op.to_owned(), args.clone()));
        (self.answer)(op, &args)
    }
}

fn fake(
    answer: impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> (Accounts, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let store = Accounts::over(Box::new(Fake {
        calls: calls.clone(),
        answer: Box::new(answer),
    }));
    (store, calls)
}

fn ops(calls: &Calls) -> Vec<String> {
    calls.lock().unwrap().iter().map(|c| c.0.clone()).collect()
}

fn row(name: &str) -> Value {
    json!({"name": name, "preset": "custom", "url": "https://x.example.com/v1",
        "host": "x.example.com", "keyless": true, "entry": null, "owned": false,
        "models": [], "probe": null, "updated": 1})
}

fn refused() -> ClientError {
    ClientError::Api(ApiError::new(ErrorCode::Failed, "The Vault is off."))
}

#[test]
fn the_list_is_read_into_the_snapshot_and_a_failed_read_keeps_the_old_one() {
    let fail = Arc::new(Mutex::new(false));
    let flag = fail.clone();
    let (store, _) = fake(move |op, _| match op {
        "agent.endpoints" if *flag.lock().unwrap() => Err(refused()),
        "agent.endpoints" => Ok(json!({"endpoints": [row("b"), row("a")]})),
        _ => Err(refused()),
    });
    store.refresh_endpoints();
    let names: Vec<String> = store
        .snapshot()
        .endpoints
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["a", "b"]);
    *fail.lock().unwrap() = true;
    store.refresh_endpoints();
    assert_eq!(store.snapshot().endpoints.len(), 2);
    assert_eq!(store.snapshot().error, None);
}

#[test]
fn a_test_asks_for_the_name_and_then_reads_the_list_again() {
    let (store, calls) = fake(|op, _| match op {
        "agent.endpoint.test" => Ok(json!({"name": "a", "probe": {"ok": true, "reachable": true}})),
        "agent.endpoints" => Ok(json!({"endpoints": [row("a")]})),
        _ => Err(refused()),
    });
    assert_eq!(store.test_endpoint("a"), Ok(()));
    assert_eq!(ops(&calls), ["agent.endpoint.test", "agent.endpoints"]);
    assert_eq!(calls.lock().unwrap()[0].1, json!({"name": "a"}));
    assert_eq!(store.snapshot().endpoints.len(), 1);
}

#[test]
fn a_save_sends_the_key_once_and_the_snapshot_never_holds_it() {
    let (store, calls) = fake(|op, args| match op {
        "agent.endpoint.save" => Ok(json!({
            "saved": true,
            "created": true,
            "endpoint": row(args["name"].as_str().unwrap()),
            "probe": {"ok": true, "reachable": true, "tools": "native", "context": 8192},
            "models": []
        })),
        "agent.endpoints" => Ok(json!({"endpoints": [row("lab")]})),
        _ => Err(refused()),
    });
    let saved = store
        .save_endpoint(json!({"name": "lab", "preset": "custom", "url": "https://x.example.com/v1", "key": "sk-secret-1"}))
        .expect("saved");
    assert!(saved.created);
    assert!(saved.endpoint.probe.as_ref().is_some_and(|p| p.ok));
    let seen = calls.lock().unwrap().clone();
    assert_eq!(seen[0].0, "agent.endpoint.save");
    assert_eq!(seen[0].1["key"], "sk-secret-1");
    assert!(seen[1..]
        .iter()
        .all(|c| !c.1.to_string().contains("sk-secret-1")));
    assert!(!format!("{:?}", store.snapshot()).contains("sk-secret-1"));
}

#[test]
fn a_refused_save_gives_the_daemons_words_and_still_reads_the_list() {
    let (store, calls) = fake(|op, _| match op {
        "agent.endpoints" => Ok(json!({"endpoints": []})),
        _ => Err(refused()),
    });
    let result = store.save_endpoint(json!({"name": "lab"}));
    assert_eq!(result.unwrap_err(), "The Vault is off.");
    assert_eq!(ops(&calls), ["agent.endpoint.save", "agent.endpoints"]);
    assert_eq!(store.snapshot().error, None);
}

#[test]
fn a_save_reply_without_an_endpoint_is_an_error() {
    let (store, _) = fake(|op, _| match op {
        "agent.endpoint.save" => Ok(json!({"saved": true})),
        _ => Ok(json!({"endpoints": []})),
    });
    assert!(store.save_endpoint(json!({"name": "lab"})).is_err());
}

#[test]
fn a_remove_sends_the_name_and_reads_the_list_again() {
    let (store, calls) = fake(|op, _| match op {
        "agent.endpoint.remove" => Ok(json!({"removed": true, "name": "a", "entryRemoved": true})),
        "agent.endpoints" => Ok(json!({"endpoints": []})),
        _ => Err(refused()),
    });
    store.refresh_endpoints();
    assert_eq!(store.remove_endpoint("a"), Ok(()));
    assert_eq!(calls.lock().unwrap()[1].1, json!({"name": "a"}));
    assert!(store.snapshot().endpoints.is_empty());
}

#[test]
fn nothing_is_sent_without_a_daemon() {
    let store = Accounts::fixed(Snapshot::default());
    assert!(store.test_endpoint("a").is_err());
    assert!(store.save_endpoint(json!({"name": "a"})).is_err());
    assert!(store.remove_endpoint("a").is_err());
}

#[test]
fn a_call_holding_a_key_never_prints_it() {
    let call = crate::accounts::wire::Call::agent_endpoint_save(
        serde_json::json!({"name": "lab", "key": "sk-printed"}),
    );
    let shown = format!("{call:?}");
    assert!(!shown.contains("sk-printed"));
    assert!(shown.contains("lab"));
}
