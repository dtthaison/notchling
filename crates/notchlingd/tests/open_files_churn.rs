#![cfg(unix)]

use notchling_engine::inbox::{self, Change, Item, Store};
use notchling_local_api::descriptors;
use notchling_local_api::{
    Allowlist, ApiError, Caller, Client, ClientKind, ConnectOptions, Handler, Limits, OpSpec,
    Server, ServerConfig,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LIMIT: u64 = 128;
const HELD: usize = 20;
const ROUNDS: usize = 60;
const THREADS: usize = 4;

struct Saver(PathBuf);

impl Handler for Saver {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == "test.save").then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, _: &str, args: &Value) -> Result<Value, ApiError> {
        let n = args.get("n").and_then(Value::as_u64).unwrap_or(0);
        let item = Item {
            id: format!("churn-{n}"),
            title: "churn".into(),
            created_ms: 1,
            ..Default::default()
        };
        inbox::save_to(&Store::Node(self.0.clone()), &Change::Raised(item))
            .map_err(ApiError::internal)?;
        Ok(json!(n))
    }

    fn known_ops(&self) -> &[&'static str] {
        &["test.save"]
    }
}

fn connect(socket: &Path) -> Client {
    let options = ConnectOptions {
        check_server: false,
        timeout: Duration::from_secs(5),
    };
    Client::connect_with(socket, ClientKind::Cli, "0.1.0", &options).unwrap()
}

#[test]
fn the_inbox_keeps_saving_while_clients_come_and_go_under_a_low_open_file_limit() {
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(descriptors::set_soft_limit(LIMIT));
    let folder = std::env::temp_dir().join(format!("nl-churn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let data = folder.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let socket = folder.join("s.sock");
    let server = Server::bind(
        ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "9.9.9".into(),
            limits: Limits::default(),
        },
        Arc::new(Saver(data.clone())),
    )
    .unwrap();
    let (handle, thread) = server.spawn().unwrap();

    let mut held: Vec<Client> = (0..HELD).map(|_| connect(&socket)).collect();
    for (n, client) in held.iter_mut().enumerate() {
        client.call("test.save", json!({"n": n})).unwrap();
    }
    let workers: Vec<_> = (0..THREADS)
        .map(|w| {
            let socket = socket.clone();
            std::thread::spawn(move || {
                let mut failed = Vec::new();
                for round in 0..ROUNDS {
                    if Instant::now() > deadline {
                        failed.push("past the deadline".to_string());
                        break;
                    }
                    let n = 1000 + w * ROUNDS + round;
                    let options = ConnectOptions {
                        check_server: false,
                        timeout: Duration::from_secs(5),
                    };
                    let called = Client::connect_with(&socket, ClientKind::Hook, "0.1.0", &options)
                        .and_then(|mut c| c.call("test.save", json!({"n": n})));
                    if let Err(e) = called {
                        failed.push(format!("{n}: {e}"));
                    }
                }
                failed
            })
        })
        .collect();
    let failed: Vec<String> = workers
        .into_iter()
        .flat_map(|w| w.join().unwrap())
        .collect();
    for (n, client) in held.iter_mut().enumerate() {
        client.call("test.save", json!({"n": 500 + n})).unwrap();
    }
    let open = descriptors::open_count().unwrap_or(0);
    drop(held);
    handle.shutdown();
    let _ = thread.join();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(
        failed.is_empty(),
        "{} calls failed: {failed:?}",
        failed.len()
    );
    assert!(open < LIMIT, "{open} files open");
}
