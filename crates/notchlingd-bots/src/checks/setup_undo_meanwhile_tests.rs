use super::setup_queue_tests::{part, row};
use super::setup_undo_tests::{bench_by, has, parts_of, reason, Bench, FMT, HOOKED, LINT, WAIT};
use crate::checks_upgrades::{card_id, Started};
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, ErrorCode, Tier};
use notchling_work::checks::last_runs::LastRun;
use notchling_work::checks::upgrades::{job, JobState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Act = Box<dyn FnOnce() + Send>;

struct Meanwhile {
    begun: Sender<()>,
    act: Arc<Mutex<Option<Act>>>,
}

impl DelegateRunner for Meanwhile {
    fn run(&self, _: &[String]) -> (i32, String, String) {
        panic!("a job runs so that it can be stopped")
    }

    fn run_stoppable(&self, _: &[String], stop: Arc<AtomicBool>) -> (i32, String, String) {
        self.begun.send(()).unwrap();
        let (_held, never) = channel::<()>();
        let end = Instant::now() + WAIT;
        while !stop.load(Ordering::SeqCst) {
            assert!(Instant::now() < end, "nobody stopped the job");
            let tick = never.recv_timeout(Duration::from_millis(5));
            assert_eq!(tick, Err(RecvTimeoutError::Timeout));
        }
        if let Some(act) = self.act.lock().unwrap().take() {
            act();
        }
        (1, String::new(), "stopped\n".to_string())
    }
}

struct Running {
    b: Bench,
    act: Arc<Mutex<Option<Act>>>,
    starts: Receiver<()>,
}

impl Running {
    fn new(tag: &str, passes: bool) -> Running {
        let (begun, starts) = channel();
        let act = Arc::default();
        let runner = Meanwhile {
            begun,
            act: Arc::clone(&act),
        };
        let b = bench_by(tag, Arc::new(runner), true, passes);
        Running { b, act, starts }
    }

    fn set_up(tag: &str, passes: bool) -> Running {
        let run = Running::new(tag, passes);
        run.b.set_up(&["checks", &part(FMT)]);
        run.starts.recv_timeout(WAIT).expect("the job runs");
        run
    }

    fn undo_while(&self, act: impl FnOnce() + Send + 'static) -> Result<Value, ApiError> {
        let id = self.b.ask().expect("a card");
        *self.act.lock().unwrap() = Some(Box::new(act));
        let done = self.b.allow(&id);
        assert!(self.act.lock().unwrap().is_none(), "the job never stopped");
        done
    }
}

fn failed(result: Result<Value, ApiError>) -> Value {
    let error = result.unwrap_err();
    assert_eq!(reason(&error), "undo_failed", "{error:?}");
    error.data.expect("data")
}

#[test]
fn a_gate_turned_on_elsewhere_while_a_job_stops_keeps_the_hook() {
    let run = Running::set_up("meanwhile-other", true);
    let (checks, gate) = (run.b.r.checks.clone(), run.b.gate());
    let done = run.undo_while(move || {
        let settings = checks.gate.settings().unwrap();
        settings.put("another", gate).unwrap();
    });
    let done = done.expect("undone");
    assert_eq!(parts_of(&done["stays"]), ["hook needed"], "{done}");
    assert!(!has(&done["wentBack"], "hook"), "{done}");
    assert!(run.b.hooked() && !run.b.gate().on);
}

#[test]
fn a_hook_nobody_needs_any_more_is_left_for_the_next_undo() {
    let run = Running::set_up("meanwhile-off", true);
    let settings = run.b.r.checks.gate.settings().unwrap();
    settings.put("another", run.b.gate()).unwrap();
    assert!(has(&run.b.plan()["stays"], "hook needed"));
    let checks = run.b.r.checks.clone();
    let data = failed(run.undo_while(move || {
        let settings = checks.gate.settings().unwrap();
        settings.put("another", Default::default()).unwrap();
    }));
    assert_eq!(parts_of(&data["failed"]), ["hook"], "{data}");
    assert!(!has(&data["stays"], "hook needed"), "{data}");
    assert!(run.b.hooked());
    run.b.undo().expect("the rest");
    assert!(!run.b.hooked());
}

#[test]
fn a_gate_that_could_not_go_back_keeps_its_hook() {
    let run = Running::set_up("meanwhile-own", true);
    let (checks, path) = (run.b.r.checks.clone(), run.b.r.path());
    let data = failed(run.undo_while(move || {
        let args = json!({"path": path, "maxRetries": 5});
        checks.gate_set(&args).expect("the user's change");
    }));
    assert!(has(&data["failed"], "gate on"), "{data}");
    assert!(has(&data["failed"], "hook"), "{data}");
    assert!(run.b.gate().on && run.b.hooked());

    let done = run.b.undo().expect("the rest");
    assert!(has(&done["wentBack"], "hook"), "{done}");
    assert!(!run.b.gate().on && !run.b.hooked());
}

#[test]
fn a_hook_the_user_edits_while_a_job_stops_stays() {
    let run = Running::set_up("meanwhile-hook", true);
    let file = run.b.r.home.join(".claude/settings.json");
    let theirs = HOOKED.replace("--gate\"", "--gate\",\"timeout\":9");
    let (at, text) = (file.clone(), theirs.clone());
    let data = failed(run.undo_while(move || std::fs::write(at, text).unwrap()));
    assert_eq!(parts_of(&data["failed"]), ["hook"], "{data}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
}

pub(super) fn pass_all(checks: &crate::checks_ops::ChecksOps, path: &str) -> bool {
    let sets = checks.pending_sets(path).expect("a waiting gate");
    for (set, hash) in &sets {
        let run = LastRun {
            at: checks.now_iso(),
            hash: hash.clone(),
            verdict: "pass".to_string(),
            ms: 5,
            sandboxed: true,
            steps: Vec::new(),
        };
        assert_eq!(checks.sets.keep_run(path, set, run), None);
    }
    let (set, hash) = sets.first_key_value().expect("a set");
    checks.maybe_activate_pending_gate(path, set, hash)
}

#[test]
fn a_passing_run_turns_no_gate_on_while_its_setup_is_undone() {
    let run = Running::set_up("meanwhile-pass", false);
    let (checks, path) = (run.b.r.checks.clone(), run.b.r.path());
    assert!(!run.b.gate().on);
    let done = run.undo_while(move || {
        assert!(!pass_all(&checks, &path), "the gate turned on");
    });
    let done = done.expect("undone");
    assert!(has(&done["wentBack"], "gate on"), "{done}");
    assert!(!run.b.gate().on && !run.b.hooked());
    assert_eq!(run.b.r.checks.pending_sets(&run.b.r.path()), None);
}

#[test]
fn a_waiting_gate_that_is_gone_is_never_called_undone() {
    let run = Running::set_up("meanwhile-gone", false);
    let (checks, path) = (run.b.r.checks.clone(), run.b.r.path());
    let data = failed(run.undo_while(move || {
        checks.gate_set(&json!({"path": path, "on": true})).unwrap();
    }));
    assert_eq!(parts_of(&data["failed"]), ["gate on"], "{data}");
    assert!(run.b.gate().on);
}

#[test]
fn an_approval_given_again_while_a_job_stops_stays() {
    let run = Running::set_up("meanwhile-approval", true);
    let checks = run.b.r.checks.clone();
    let data = failed(run.undo_while(move || {
        let approvals = checks.sets.approvals_ref().unwrap();
        let mut again = approvals.all().remove(0);
        again.at = "2099-01-01T00:00:00Z".to_string();
        approvals.put(again).unwrap();
    }));
    let failed = parts_of(&data["failed"]);
    assert!(
        failed.len() == 1 && failed[0].starts_with("approval"),
        "{data}"
    );
    let left = run.b.r.checks.sets.approvals_ref().unwrap().all();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].at, "2099-01-01T00:00:00Z");
}

#[test]
fn a_stopped_job_whose_branch_cannot_be_read_is_named() {
    let run = Running::set_up("meanwhile-unread", true);
    let file = run.b.r.data.join("checks/upgrades.json");
    let data = failed(run.undo_while(move || std::fs::write(file, "not json").unwrap()));
    let job = format!("job {FMT} running");
    assert_eq!(parts_of(&data["failed"]), [job.as_str()], "{data}");
    assert!(!has(&data["wentBack"], &job), "{data}");
}

#[test]
fn jobs_of_an_undone_setup_start_again_one_beside_the_other() {
    let run = Running::new("meanwhile-again", true);
    let (r, path) = (&run.b.r, run.b.r.path());
    run.b.set_up(&[&part(FMT), &part(LINT)]);
    run.starts.recv_timeout(WAIT).expect("the first job runs");
    assert!(r
        .checks
        .upgrades
        .undo
        .stops
        .stop(&card_id(&path, FMT), WAIT));
    run.starts.recv_timeout(WAIT).expect("the second job runs");
    run.b.undo().expect("undone");
    assert_eq!(row(r, FMT).setup, row(r, LINT).setup);

    for id in [FMT, LINT] {
        let started = r.checks.start_job(&path, job(id).unwrap(), None);
        let runs = matches!(started, Ok(Started::Runs(_)));
        assert!(runs, "{id} waits for an undo that is over");
        run.starts.recv_timeout(WAIT).expect("it runs");
        assert_eq!(row(r, id).state, JobState::Running);
    }
    for id in [FMT, LINT] {
        assert!(r.checks.upgrades.undo.stops.stop(&card_id(&path, id), WAIT));
    }
    r.wait_builder();
}

#[test]
fn an_agent_cannot_apply_an_undo_without_a_card() {
    let b = super::setup_undo_tests::bench("undo-agent");
    b.set_up(&["checks"]);
    let plan = b.plan();
    let op = ops::CHECKS_SETUP_UNDO_APPLY;
    assert_eq!(b.r.asks.spec(op).map(|spec| spec.tier), Some(Tier::App));
    let bare = json!({"path": b.r.path(), "setup": plan["setup"], "plan": plan["plan"]});
    let mut null = bare.clone();
    null["consentId"] = Value::Null;
    for args in [bare, null] {
        let refused = b.r.asks.call(&agent_caller(), op, &args).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Forbidden);
        assert_eq!(reason(&refused), "needs_consent");
        b.untouched();
    }
}
