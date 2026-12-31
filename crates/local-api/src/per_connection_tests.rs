use super::*;

#[test]
fn nothing_is_kept_outside_a_connection() {
    keep(7_u32);
    assert_eq!(kept::<u32>(), None);
}

#[test]
fn what_one_connection_kept_ends_with_it() {
    let first = open();
    keep(7_u32);
    keep("seven".to_string());
    assert_eq!(kept::<u32>(), Some(7));
    assert_eq!(kept::<String>().as_deref(), Some("seven"));
    keep(8_u32);
    assert_eq!(kept::<u32>(), Some(8));
    drop(first);
    assert_eq!(kept::<u32>(), None);
    let _second = open();
    assert_eq!(kept::<u32>(), None);
}

#[cfg(unix)]
mod over_a_socket {
    use super::*;
    use crate::client::{Client, ConnectOptions};
    use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig};
    use crate::testutil::TempDir;
    use crate::tier::Allowlist;
    use crate::wire::{ApiError, ClientKind};
    use serde_json::{json, Map, Value};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[derive(Default)]
    struct Looks(AtomicU64);

    #[derive(Clone)]
    struct Look(u64);

    impl Handler for Looks {
        fn spec(&self, _: &str) -> Option<OpSpec> {
            Some(OpSpec::AGENT_READ)
        }

        fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
            Ok(json!(kept::<Look>().map(|look| look.0)))
        }

        fn may_call(&self, _: &Caller, _: &str) -> Result<(), ApiError> {
            if kept::<Look>().is_none() {
                keep(Look(self.0.fetch_add(1, Ordering::SeqCst) + 1));
            }
            Ok(())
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
            &[]
        }
    }

    #[test]
    fn a_hundred_calls_on_one_connection_look_once_and_the_next_one_looks_again() {
        let dir = TempDir::new("per-connection");
        let socket = dir.path().join("run/notchlingd.sock");
        let config = ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "9.9.9".into(),
            limits: Limits::default(),
        };
        let looks = Arc::new(Looks::default());
        let server = Server::bind(config, looks.clone()).unwrap();
        let (handle, thread) = server.spawn().unwrap();
        let options = ConnectOptions {
            check_server: false,
            ..ConnectOptions::default()
        };
        let mut answers = Vec::new();
        for _ in 0..2 {
            let mut client =
                Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options).unwrap();
            for _ in 0..100 {
                answers.push(client.call("open.op", json!({})).unwrap());
            }
        }
        handle.shutdown();
        let _ = thread.join();
        assert_eq!(looks.0.load(Ordering::SeqCst), 2);
        assert!(answers[..100].iter().all(|a| *a == json!(1)));
        assert!(answers[100..].iter().all(|a| *a == json!(2)));
    }
}
