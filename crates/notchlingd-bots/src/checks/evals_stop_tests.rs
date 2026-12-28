use super::checks_evals_tests::{caller, rig, SUBJECT};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, OpSpec, Tier};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn stopping_a_running_eval_cancels_it_keeps_measurements_and_show_says_stopped() {
    let r = rig("stop-running", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_stop = Arc::new(AtomicBool::new(false));
    let (in_tx, in_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let go = std::sync::Mutex::new(go_rx);
    let in_tx = std::sync::Mutex::new(in_tx);
    let c = calls.clone();
    let s = seen_stop.clone();
    *r.brain.on_stop.lock().unwrap() = Some(Box::new(move |flag: Arc<AtomicBool>| {
        let n = c.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 2 {
            let _ = in_tx.lock().unwrap().send(());
            let until = std::time::Instant::now() + Duration::from_secs(5);
            while !flag.load(Ordering::SeqCst) && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            s.store(flag.load(Ordering::SeqCst), Ordering::SeqCst);
            let _ = go.lock().unwrap().recv_timeout(Duration::from_secs(2));
        }
    }));
    let eval = r.dir.join("project/.notchling/evals/stopme");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"t","subject":"{SUBJECT}","grade":{{"set":"fast"}},"trials":5}}"#),
    )
    .unwrap();
    assert_eq!(
        r.checks.spec(ops::CHECKS_EVALS_STOP),
        Some(OpSpec::AGENT_ACTS)
    );
    let started = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "stopme"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    in_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(r.checks.evals_running(), 1);
    let stopped = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["alreadyEnded"], false);
    assert_eq!(stopped["run"]["state"], "stopped");
    let _ = go_tx.send(());
    r.wait();
    assert!(seen_stop.load(Ordering::SeqCst));
    assert_eq!(r.checks.evals_running(), 0);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert_eq!(shown["run"]["state"], "stopped");
    assert!(shown["run"]["verdict"].is_null());
    assert_eq!(shown["run"]["trialRows"].as_array().unwrap().len(), 1);
    assert_eq!(shown["run"]["results"]["with"]["trials"], 1);
    assert_eq!(shown["run"]["cost"]["tokens"], 1000);
    let again = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(again["stopped"], false);
    assert_eq!(again["alreadyEnded"], true);
    assert_eq!(again["run"]["state"], "stopped");
}

#[test]
fn stopping_an_already_ended_or_unknown_eval() {
    let r = rig("stop-ended", true);
    let eval = r.dir.join("project/.notchling/evals/done");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"t","subject":"{SUBJECT}","grade":{{"set":"fast"}},"trials":5}}"#),
    )
    .unwrap();
    let started = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "done"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    let reply = r
        .checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_EVALS_STOP,
            &json!({"run": run}),
        )
        .unwrap();
    assert_eq!(reply["stopped"], false);
    assert_eq!(reply["alreadyEnded"], true);
    assert_eq!(reply["run"]["state"], "done");
    assert!(r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_STOP,
            json!({"run": "ev_missing"})
        )
        .is_err());
    assert!(r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({}))
        .is_err());
}
