use super::*;
use crate::bots_ports::SessionStop;
use notchling_engine::bots::RunSession;

#[derive(Default)]
struct Stopped(Mutex<Vec<String>>);

impl SessionStop for Stopped {
    fn stop(&self, session: &RunSession) {
        self.0
            .lock()
            .expect("stopped")
            .push(session.session.clone());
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
fn reconcile_stops_the_sessions_of_the_runs_it_ends() {
    let r = rig(Recipes::new());
    let stopped = Arc::new(Stopped::default());
    r.dispatcher.bind_session_stop(stopped.clone());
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
    r.dispatcher.reconcile();
    let mut got = stopped.0.lock().expect("stopped").clone();
    got.sort();
    assert_eq!(got, vec!["s-1", "s-2", "s-3"]);
    let ended = r.store.get_run("orphan").expect("get").expect("run");
    assert_eq!(ended.outcome, Some(Outcome::Interrupted));
}
