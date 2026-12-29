use super::*;
use crate::tools::acp::fake::Responder;

fn holding_load(load: Arc<Mutex<Option<Value>>>) -> FakeSpawner {
    let responder: Responder = Arc::new(move |m, p| match m["method"].as_str() {
        Some("initialize") => ok(p, m, json!({"protocolVersion": 1})),
        Some("session/load") => *load.lock().unwrap() = Some(m.clone()),
        _ => {}
    });
    FakeSpawner::with_responder(responder)
}

fn wait_for_load(load: &Arc<Mutex<Option<Value>>>) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(request) = load.lock().unwrap().clone() {
            return request;
        }
        assert!(Instant::now() < end, "session/load never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn dispatch_returns_only_once_the_prompt_is_written() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let runner = rig.runner.clone();
    let sending =
        std::thread::spawn(move || runner.dispatch("x", "hello", "/work", Duration::from_secs(10)));
    let request = wait_for_load(&load);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!sending.is_finished(), "still waiting on the load");
    let process = rig.spawner.spawned().remove(0);
    assert!(process.requests("session/prompt").is_empty());
    ok(&process, &request, json!({}));
    assert_eq!(sending.join().unwrap(), Ok(()));
    assert_eq!(process.requests("session/prompt").len(), 1);
}

#[test]
fn dispatch_reports_a_failed_load() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let runner = rig.runner.clone();
    let sending =
        std::thread::spawn(move || runner.dispatch("x", "hello", "/work", Duration::from_secs(10)));
    let request = wait_for_load(&load);
    let process = rig.spawner.spawned().remove(0);
    process.push(&json!({"jsonrpc": "2.0", "id": request["id"],
                         "error": {"code": -1, "message": "no such conversation"}}));
    assert_eq!(
        sending.join().unwrap(),
        Err(RunError::Start("no such conversation".into()))
    );
    assert!(process.requests("session/prompt").is_empty());
    assert!(!rig.runner.is_working("x"));
}

#[test]
fn dispatch_timed_out_is_cancelled_and_never_goes_out() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let got = rig
        .runner
        .dispatch("x", "hello", "/work", Duration::from_millis(100));
    assert_eq!(
        got,
        Err(RunError::Start("Antigravity took too long to load.".into()))
    );
    assert!(!rig.runner.is_working("x"));
    let request = wait_for_load(&load);
    let process = rig.spawner.spawned().remove(0);
    ok(&process, &request, json!({}));
    std::thread::sleep(Duration::from_millis(200));
    assert!(process.requests("session/prompt").is_empty());
    assert!(!rig.runner.is_working("x"));
}

#[test]
fn closing_lets_go_of_a_message_that_waits_for_its_session_to_load() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let runner = rig.runner.clone();
    let began = Instant::now();
    let sending =
        std::thread::spawn(move || runner.dispatch("x", "hello", "/work", Duration::from_secs(60)));
    wait_for_load(&load);
    rig.runner.stop_waiting();
    assert!(matches!(sending.join().unwrap(), Err(RunError::Start(_))));
    assert!(began.elapsed() < Duration::from_secs(10));
    let process = rig.spawner.spawned().remove(0);
    assert!(process.requests("session/prompt").is_empty());
}

#[test]
fn a_stop_takes_back_a_message_that_waits_for_its_session_to_load() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let runner = rig.runner.clone();
    let sending =
        std::thread::spawn(move || runner.dispatch("x", "hello", "/work", Duration::from_secs(60)));
    let request = wait_for_load(&load);
    rig.runner.cancel("x");
    assert_eq!(sending.join().unwrap(), Err(RunError::TakenBack));
    assert!(!rig.runner.is_working("x"));
    rig.events
        .wait("the end", |c| *c == Change::TurnEnded(None));
    let process = rig.spawner.spawned().remove(0);
    ok(&process, &request, json!({}));
    rig.events.wait("the load", |c| *c == Change::Loaded);
    assert!(process.requests("session/prompt").is_empty());
    assert!(process.requests("session/cancel").is_empty());
    assert_eq!(rig.runner.prompt("x", "second", "/work"), Ok(()));
    let prompts = process.requests("session/prompt");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "second");
}

#[test]
fn dispatch_cancelled_leaves_the_session_free_for_the_next_prompt() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let got = rig
        .runner
        .dispatch("x", "first", "/work", Duration::from_millis(100));
    assert!(got.is_err());
    let again = rig.runner.prompt("x", "second", "/work");
    assert_eq!(again, Ok(()));
    let request = wait_for_load(&load);
    let process = rig.spawner.spawned().remove(0);
    ok(&process, &request, json!({}));
    let end = Instant::now() + Duration::from_secs(10);
    while process.requests("session/prompt").is_empty() {
        assert!(Instant::now() < end, "second prompt never went out");
        std::thread::sleep(Duration::from_millis(5));
    }
    let prompts = process.requests("session/prompt");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "second");
}

#[test]
fn dispatch_after_starting_went_off_sends_nothing() {
    let rig = rig();
    loaded(&rig);
    let on = Arc::new(AtomicBool::new(false));
    let flag = on.clone();
    rig.runner
        .set_may_start(Arc::new(move || flag.load(Ordering::SeqCst)));
    let got = rig
        .runner
        .dispatch(SESSION, "hello", "/work", Duration::from_secs(10));
    assert_eq!(got, Err(RunError::NotAllowed));
    assert!(rig.spawner.spawned()[0]
        .requests("session/prompt")
        .is_empty());
    assert!(!rig.runner.is_working(SESSION));
}

#[test]
fn dispatch_timeout_does_not_clear_a_replaced_session() {
    let load = Arc::new(Mutex::new(None));
    let rig = rig_with(holding_load(load.clone()), Some("/fake/agy"));
    let runner = rig.runner.clone();
    let sending = std::thread::spawn(move || {
        runner.dispatch("x", "first", "/work", Duration::from_millis(600))
    });
    wait_for_load(&load);
    let replacement = rig.runner.inner.launch("/work", None).unwrap();
    replacement.lock().working = true;
    rig.runner
        .inner
        .lock_live()
        .insert("x".to_string(), replacement);
    assert!(rig.runner.is_working("x"));
    let got = sending.join().unwrap();
    assert_eq!(
        got,
        Err(RunError::Start("Antigravity took too long to load.".into()))
    );
    assert!(
        rig.runner.is_working("x"),
        "the replacement's turn is still its own"
    );
}
