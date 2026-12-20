use super::*;
use crate::bots_ports::SessionStop;
use notchling_engine::bots::RunSession;
use std::sync::mpsc::{channel, Receiver, Sender};

struct Stopped {
    called: Sender<String>,
    release: Mutex<Receiver<()>>,
}

impl SessionStop for Stopped {
    fn stop(&self, session: &RunSession) {
        self.called.send(session.session.clone()).unwrap();
        let _ = self.release.lock().unwrap().recv_timeout(WAIT);
    }
}

fn open_run(r: &Rig, id: &str) {
    let run = Run {
        id: id.to_string(),
        item: Some("w1".to_string()),
        trigger: None,
        machine: "local".to_string(),
        tool: "claude".to_string(),
        model: String::new(),
        idem_key: format!("k-{id}"),
        started: 1,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&run).expect("start");
}

#[test]
fn rereview_reconcile_ends_orphan_runs_without_waiting_for_session_stops() {
    let r = rig(Recipes::new());
    let (called, stopping) = channel();
    let (release, waiting) = channel();
    r.dispatcher.bind_session_stop(Arc::new(Stopped {
        called,
        release: Mutex::new(waiting),
    }));
    r.store.insert_item(&item("w1")).expect("item");
    open_run(&r, "orphan");
    open_run(&r, "other");
    for (run, session) in [("orphan", "s-1"), ("orphan", "s-2"), ("other", "s-3")] {
        r.store
            .record_run_session(&RunSession {
                run: run.to_string(),
                session: session.to_string(),
                tool: "claude".to_string(),
                pid: Some(7),
                bound: 5,
            })
            .expect("record");
    }
    let (returned, done) = channel();
    let dispatcher = r.dispatcher.clone();
    let reconcile = std::thread::spawn(move || {
        dispatcher.reconcile();
        returned.send(()).unwrap();
    });
    let first = stopping.recv_timeout(WAIT).unwrap();
    let returned_without_waiting = done.recv_timeout(Duration::from_secs(1));
    drop(release);
    let mut got = vec![
        first,
        stopping.recv_timeout(WAIT).unwrap(),
        stopping.recv_timeout(WAIT).unwrap(),
    ];
    reconcile.join().unwrap();
    assert!(returned_without_waiting.is_ok());
    got.sort();
    assert_eq!(got, vec!["s-1", "s-2", "s-3"]);
    let ended = r.store.get_run("orphan").expect("get").expect("run");
    assert_eq!(ended.outcome, Some(Outcome::Interrupted));
}
