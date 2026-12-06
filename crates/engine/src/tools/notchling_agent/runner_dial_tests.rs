use super::tests::{responder, rig, until, Rig};
use super::*;
use crate::tools::acp::fake::FakeSpawner;
use crate::tools::acp::Spawner;
use crate::tools::notchling_agent::live::{Dial, Dialed};
use std::sync::Mutex;

struct Terminal {
    spawner: FakeSpawner,
    open: Vec<String>,
    asked: Mutex<Vec<String>>,
}

impl Dial for Terminal {
    fn dial(&self, id: &str) -> Dialed {
        self.asked.lock().unwrap().push(id.to_string());
        if id.starts_with("busy") {
            return Dialed::Busy;
        }
        if !self.open.iter().any(|open| open == id) {
            return Dialed::Absent;
        }
        match self.spawner.spawn("socket", &[], "/") {
            Ok(spawned) => Dialed::Attached(spawned),
            Err(_) => Dialed::Absent,
        }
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

#[test]
fn a_session_whose_terminal_already_has_a_chat_is_refused_and_never_spawned() {
    let (rig, dial) = dialing(&[]);
    let refused = rig.runner.open("busy-1", "/work");
    assert_eq!(
        refused.err(),
        Some(RunError::Start(
            "The session busy-1 is open somewhere else.".into()
        ))
    );
    assert_eq!(*dial.asked.lock().unwrap(), ["busy-1"]);
    assert!(rig.spawner.calls().is_empty());
    assert!(dial.spawner.spawned().is_empty());
    assert!(!rig.runner.is_open("busy-1"));
}
