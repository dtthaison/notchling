use super::checks_evals_tests::{caller, rig, rig_with, SUBJECT};
use crate::checks_evals::card_id;
use crate::checks_mistakes_build::{Pick, Picker};
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State as CardState};
use notchling_local_api::{ops, OpSpec, Tier};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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

struct BlockingPicker {
    calls: AtomicUsize,
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Picker for BlockingPicker {
    fn picks(&self, _role: &str) -> Vec<Pick> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 4 {
            if let Some(tx) = self.entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.release.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
        [
            ("agy", "gemini-4-carbon", "high"),
            ("claude", "opus", "high"),
        ]
        .iter()
        .map(|(t, m, e)| (t.to_string(), m.to_string(), e.to_string()))
        .collect()
    }
}

#[test]
fn stopping_while_picking_the_effort_does_not_run_any_trial() {
    let (in_tx, in_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let picker = Arc::new(BlockingPicker {
        calls: AtomicUsize::new(0),
        entered: Mutex::new(Some(in_tx)),
        release: Mutex::new(Some(go_rx)),
    });
    let seen_calls = picker.clone();
    let r = rig_with("stop-during-pick", true, "trials", picker, None);
    let eval = r.dir.join("project/.notchling/evals/pickstop");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"t","subject":"{SUBJECT}","grade":{{"set":"fast"}},"trials":5}}"#),
    )
    .unwrap();
    let checks = r.checks.clone();
    let project = r.project();
    let starter = std::thread::spawn(move || {
        checks.call(
            &caller(Tier::App),
            ops::CHECKS_EVALS_RUN,
            &json!({"path": project, "eval": "pickstop"}),
        )
    });
    if in_rx.recv_timeout(Duration::from_secs(5)).is_err() {
        panic!(
            "picker did not reach 4 calls (got {}); starter={:?}",
            seen_calls.calls.load(Ordering::SeqCst),
            starter.join().unwrap()
        );
    }
    let listed = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    let run = listed["runs"][0]["run"].as_str().unwrap().to_string();
    assert_eq!(listed["runs"][0]["state"], "running");
    let stopped = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["run"]["state"], "stopped");
    let _ = go_tx.send(());
    starter.join().unwrap().unwrap();
    r.wait();
    assert!(
        r.brain.seen.lock().unwrap().is_empty(),
        "trials ran after stop during pool pick"
    );
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert_eq!(shown["run"]["state"], "stopped");
    let again = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(again["stopped"], false);
    assert_eq!(again["alreadyEnded"], true);
    assert_eq!(again["run"]["state"], "stopped");
}

#[test]
fn stopping_an_asked_eval_closes_its_card_and_blocks_not_now() {
    let r = rig("stop-asked", true);
    let started = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    let card = card_id(&run);
    assert!(r
        .inbox
        .items()
        .iter()
        .any(|i| i.id == card && i.state == CardState::Open));
    let stopped = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["run"]["state"], "stopped");
    assert!(
        !r.inbox
            .items()
            .iter()
            .any(|i| i.id == card && i.state == CardState::Open),
        "asked eval card stayed open after stop"
    );
    let _ = r.inbox.decide(&card, ActionId::Choice2, "mac");
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert_eq!(shown["run"]["state"], "stopped");
}

struct BlockingGrader {
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    saw_cancel: Arc<AtomicBool>,
}

impl crate::checks_evals::Grader for BlockingGrader {
    fn ready(&self, _project: &std::path::Path, _set: &str) -> Result<(), String> {
        Ok(())
    }

    fn grade(
        &self,
        _project: &std::path::Path,
        _worktree: &std::path::Path,
        _set: &str,
    ) -> Result<notchling_work::checks::runner::RunResult, String> {
        if let Some(tx) = self.entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        std::thread::sleep(Duration::from_millis(200));
        Err("grader was not cancelled".to_string())
    }

    fn grade_until(
        &self,
        _project: &std::path::Path,
        _worktree: &std::path::Path,
        _set: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<notchling_work::checks::runner::RunResult, String> {
        if let Some(tx) = self.entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while !cancel() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.saw_cancel.store(cancel(), Ordering::SeqCst);
        if cancel() {
            Err("cancelled".to_string())
        } else {
            Err("grader timed out".to_string())
        }
    }
}

#[test]
fn stopping_during_grading_cancels_the_grader_and_drops_the_trial() {
    let (in_tx, in_rx) = std::sync::mpsc::channel::<()>();
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let grader = Arc::new(BlockingGrader {
        entered: Mutex::new(Some(in_tx)),
        saw_cancel: saw_cancel.clone(),
    });
    let r = rig_with(
        "stop-during-grade",
        true,
        "trials",
        Arc::new(BlockingPicker {
            calls: AtomicUsize::new(10),
            entered: Mutex::new(None),
            release: Mutex::new(None),
        }),
        Some(grader),
    );
    let eval = r.dir.join("project/.notchling/evals/gradestop");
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
            json!({"path": r.project(), "eval": "gradestop"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    in_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let stopped = r
        .call(Tier::Agent, ops::CHECKS_EVALS_STOP, json!({"run": run}))
        .unwrap();
    assert_eq!(stopped["stopped"], true);
    r.wait();
    assert!(
        saw_cancel.load(Ordering::SeqCst),
        "grader was not invoked with cancel"
    );
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert_eq!(shown["run"]["state"], "stopped");
    assert!(shown["run"]["trialRows"].as_array().unwrap().is_empty());
}

#[test]
fn stopping_a_run_that_finishes_during_stop_reports_what_really_happened() {
    let r = rig("stop-race-done", true);
    let started = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    let store = r.checks.evals_store().unwrap();
    let reply = r
        .checks
        .stop_run(&run, || {
            store
                .update(&run, |row| {
                    row.finish();
                    Ok(())
                })
                .unwrap();
        })
        .unwrap();
    assert_eq!(reply["run"]["state"], "done");
    assert_eq!(reply["stopped"], false);
    assert_eq!(reply["alreadyEnded"], true);
}
