#![cfg(unix)]

use crate::client::{Client, ClientError, ConnectOptions};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig};
use crate::testutil::TempDir;
use crate::tier::Allowlist;
use crate::wire::{ops, ApiError, ClientKind, ErrorCode};
use serde_json::{json, Map, Value};
use std::sync::Arc;

struct Guarded;

impl Handler for Guarded {
    fn spec(&self, _: &str) -> Option<OpSpec> {
        Some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
        Ok(json!("the text"))
    }

    fn may_call(&self, caller: &Caller, op: &str) -> Result<(), ApiError> {
        assert_eq!(caller.pid, Some(std::process::id()));
        match op {
            "open.op" => Ok(()),
            _ => Err(ApiError::new(ErrorCode::Forbidden, "no").with_reason("not_listed")),
        }
    }

    fn call_with_extras(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> (Result<Value, ApiError>, Map<String, Value>) {
        (self.call(caller, op, args), Map::new())
    }

    fn topics(&self) -> &[&str] {
        &["sessions"]
    }
}

#[test]
fn an_op_the_handler_does_not_open_to_a_caller_is_refused_at_the_door() {
    let dir = TempDir::new("may-call");
    let socket = dir.path().join("run/notchlingd.sock");
    let config = ServerConfig {
        socket: socket.clone(),
        allowlist: Allowlist::empty(),
        events: None,
        version: "9.9.9".into(),
        limits: Limits::default(),
    };
    let server = Server::bind(config, Arc::new(Guarded)).unwrap();
    let (handle, thread) = server.spawn().unwrap();
    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    let mut client = Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options).unwrap();
    let mut refused = Vec::new();
    for (op, args) in [
        (ops::SESSIONS_LIST, json!({})),
        (ops::SEARCH_QUERY, json!({"query": "mail"})),
        (ops::DAEMON_STATUS, json!({})),
        (ops::EVENTS_SUBSCRIBE, json!({"topics": ["sessions"]})),
    ] {
        match client.call(op, args) {
            Err(ClientError::Api(e)) if e.code == ErrorCode::Forbidden => refused.push(op),
            other => panic!("{op}: {}", other.is_ok()),
        }
    }
    let opened = client.call("open.op", json!({}));
    drop(client);
    handle.shutdown();
    let _ = thread.join();
    assert_eq!(refused.len(), 4);
    assert_eq!(opened.unwrap(), json!("the text"));
}
