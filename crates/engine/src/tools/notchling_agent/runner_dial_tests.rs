use super::tests::{responder, rig, until, Rig};
use super::*;
use crate::tools::acp::fake::FakeSpawner;
use crate::tools::acp::{Spawned, Spawner};
use crate::tools::notchling_agent::live::Dial;
use std::sync::Mutex;

struct Terminal {
    spawner: FakeSpawner,
    open: Vec<String>,
    asked: Mutex<Vec<String>>,
}

impl Dial for Terminal {
    fn dial(&self, id: &str) -> Option<Spawned> {
        self.asked.lock().unwrap().push(id.to_string());
        if !self.open.iter().any(|open| open == id) {
            return None;
        }
        self.spawner.spawn("socket", &[], "/").ok()
    }
}

fn dialing(open: &[&str]) -> (Rig, Arc<Terminal>) {
    let dial = Arc::new(Terminal {
        spawner: FakeSpawner::with_responder(responder()),
        open: open.iter().map(|s| s.to_string()).collect(),
        asked: Mutex::new(Vec::new()),
    });
    let Rig {
        runner,
        events,
        spawner,
        clock,
    } = rig();
    let runner = runner.with_dial(dial.clone());
    (
        Rig {
            runner,
            events,
            spawner,
            clock,
        },
        dial,
    )
}

#[test]
fn a_session_held_by_a_terminal_is_attached_over_its_socket_not_spawned() {
    let (rig, dial) = dialing(&["held"]);
    rig.runner.open("held", "/work").unwrap();
    let host = dial.spawner.spawned().pop().unwrap();
    until("the session to load", || {
        !host.requests("session/load").is_empty()
    });
    assert_eq!(*dial.asked.lock().unwrap(), ["held"]);
    assert!(rig.spawner.calls().is_empty());
    assert!(rig.runner.is_open("held"));
}

#[test]
fn a_session_nobody_holds_is_spawned_as_before() {
    let (rig, dial) = dialing(&[]);
    rig.runner.open("free", "/work").unwrap();
    let host = rig.spawner.spawned().pop().unwrap();
    until("the session to load", || {
        !host.requests("session/load").is_empty()
    });
    assert_eq!(*dial.asked.lock().unwrap(), ["free"]);
    assert_eq!(rig.spawner.calls().len(), 1);
    assert!(dial.spawner.spawned().is_empty());
}

#[test]
fn a_new_session_never_dials() {
    let (rig, dial) = dialing(&["s0"]);
    let id = rig.runner.start("/work", &super::tests::pick()).unwrap();
    assert_eq!(id, "s0");
    assert!(dial.asked.lock().unwrap().is_empty());
    assert_eq!(rig.spawner.calls().len(), 1);
}
