#![cfg(unix)]

use crate::client::{Client, ConnectOptions};
use crate::hub::Hub;
use crate::outgoing::{Lines, Outgoing};
use crate::own::Own;
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle};
use crate::testutil::TempDir;
use crate::tier::Allowlist;
use crate::transport::Stream;
use crate::wire::{ApiError, ClientKind, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const TOPIC: &str = "tools";
const SECRET: &str = "a***@e***.com";

struct Rows;

impl Handler for Rows {
    fn spec(&self, _op: &str) -> Option<OpSpec> {
        None
    }

    fn topics(&self) -> &[&str] {
        &[TOPIC]
    }

    fn call(&self, _caller: &Caller, _op: &str, _args: &Value) -> Result<Value, ApiError> {
        Ok(json!({}))
    }
}

struct Running {
    _dir: TempDir,
    socket: PathBuf,
    handle: ServerHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

fn start(allowlist: Allowlist) -> Running {
    let dir = TempDir::new("srv-tier");
    let socket = dir.path().join("run/notchlingd.sock");
    let config = ServerConfig {
        socket: socket.clone(),
        allowlist,
        events: None,
        version: "9.9.9".into(),
        limits: Limits::default(),
    };
    let server = Server::bind(config, Arc::new(Rows)).unwrap();
    let (handle, _thread) = server.spawn().unwrap();
    Running {
        _dir: dir,
        socket,
        handle,
    }
}

fn told(run: &Running) -> (Tier, Value) {
    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    let mut client = Client::connect_with(&run.socket, ClientKind::App, "0.1.0", &options).unwrap();
    client.subscribe(&[TOPIC]).unwrap();
    let sent = run.handle.publish_by_tier(
        TOPIC,
        "session.changed",
        &json!({"account": SECRET}),
        &json!({}),
    );
    assert_eq!(sent, 1);
    let event = client.next_event(WAIT).unwrap().expect("an event");
    assert_eq!(event.event, "session.changed");
    (client.tier(), event.data)
}

#[test]
fn only_the_real_app_is_told_what_the_app_is_told() {
    let app = start(Allowlist::new([std::env::current_exe().unwrap()]));
    assert_eq!(told(&app), (Tier::App, json!({"account": SECRET})));

    let posing = start(Allowlist::empty());
    assert_eq!(told(&posing), (Tier::Agent, json!({})));
}

fn follower(run: &Running, hub: &Hub, tier: Tier, topic: &str, reads_as_app: bool) -> Lines {
    let (out, lines) = Outgoing::new(4);
    let (stream, _) = Stream::pair().unwrap();
    let own = Own::new(stream, run.handle.shared.clone());
    let id = hub.add(tier, out, Arc::new(own));
    hub.subscribe(id, &[topic.to_owned()], None, reads_as_app);
    lines
}

fn read(lines: Lines) -> String {
    let mut text = String::new();
    lines
        .write_each(|line| {
            text.push_str(&String::from_utf8_lossy(line));
            Ok::<(), ()>(())
        })
        .unwrap();
    text
}

#[test]
fn an_event_by_tier_tells_the_app_and_agents_apart_on_one_topic() {
    let run = start(Allowlist::empty());
    let hub = Hub::default();
    let app = follower(&run, &hub, Tier::App, TOPIC, true);
    let agent = follower(&run, &hub, Tier::Agent, TOPIC, false);
    let taken_over = follower(&run, &hub, Tier::App, TOPIC, false);
    let never = follower(&run, &hub, Tier::Agent, TOPIC, true);
    let elsewhere = follower(&run, &hub, Tier::App, "sessions", true);

    let sent = hub.publish_by_tier(TOPIC, "e", &json!({"account": SECRET}), &json!({"n": 1}));
    drop(hub);

    assert_eq!(sent, 4);
    assert!(read(app).contains(SECRET));
    for lines in [agent, taken_over, never] {
        let text = read(lines);
        assert!(!text.contains(SECRET), "{text}");
        assert!(text.contains("\"n\":1"), "{text}");
    }
    assert_eq!(read(elsewhere), "");
}
