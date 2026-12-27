use super::*;
use notchling_engine::contract::session_start::{self, Start, StartError, StartHost};
use notchling_engine::contract::Tool;

impl StartHost for Setup {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError> {
        self.ops
            .call(op, args)
            .map_err(|e| StartError::Host(serde_json::to_value(e).expect("error")))
    }
}

#[test]
fn the_contracts_start_runs_this_op_and_gets_the_sessions_row_id() {
    let s = setup("startcontract", true);
    s.spawner.push(FakeRun::ok(&[STARTED, DONE]));
    let start = Start {
        folder: s.work(),
        message: Some("build it".to_string()),
        ..Start::default()
    };
    let starter = session_start::of(Tool::Codex);
    starter.check(&start, &s).expect("checked");
    assert!(s.spawner.specs().is_empty(), "a check starts nothing");
    let began = starter.start(&start, &s).expect("started");
    assert_eq!(began.session, Some(format!("codex:{NEW_SESSION}")));
    s.idle();
    assert_eq!(s.spawner.specs().len(), 1);
}

#[test]
fn a_check_reads_the_request_and_starts_nothing() {
    let s = setup("startcheck", true);
    let ask = |folder: String| json!({"draft_folder": folder, "text": "build it", "check": true});
    let said = s.call(ops::CODEX_SEND, ask(s.work())).expect("checked");
    assert_eq!(said, json!({"checked": true, "network": true}));
    for folder in ["/", "/no/such/folder", "relative"] {
        let e = s
            .call(ops::CODEX_SEND, ask(folder.to_string()))
            .expect_err(folder);
        assert_eq!(e.code, ErrorCode::BadRequest, "{folder}");
    }
    assert!(s.spawner.specs().is_empty(), "no codex was started");
}

#[test]
fn a_check_says_when_the_network_is_switched_off() {
    let s = setup("startoffline", true);
    notchling_engine::settings::Settings::open(&s.dir.0.join("data/settings.json"))
        .expect("settings")
        .set("codexNetwork", json!(false))
        .expect("set");
    let ask = json!({"draft_folder": s.work(), "text": "build it", "check": true});
    let said = s.call(ops::CODEX_SEND, ask).expect("checked");
    assert_eq!(said, json!({"checked": true, "network": false}));
}

#[test]
fn a_check_without_codex_says_it_is_not_installed() {
    let s = setup("startmissing", true);
    let without = CodexOps::new(
        s.acting.clone(),
        s.ops.setup.clone(),
        s.spawner.clone(),
        s.launcher.clone(),
        s.room.clone(),
    )
    .with_resolver(Box::new(|| None));
    let ask = json!({"draft_folder": s.work(), "text": "build it", "check": true});
    let e = without
        .call(ops::CODEX_SEND, &ask)
        .expect_err("not installed");
    assert_eq!(e.data.expect("a reason")["reason"], "not_installed");
    assert!(s.spawner.specs().is_empty());
}

#[test]
fn a_waited_start_answers_with_the_id_of_a_session_slow_to_be_named() {
    let s = setup("startwait", true);
    s.ops.set_reply_wait(Duration::from_millis(50));
    s.ops.runs().set_announce_wait(Duration::from_secs(5));
    s.spawner.push(FakeRun::gated(&[STARTED, DONE]));
    let ops = s.ops.clone();
    let ask = json!({"draft_folder": s.work(), "text": "build it", "effort": "high", "wait": true});
    let started = std::thread::spawn(move || ops.call(ops::CODEX_SEND, &ask));
    let until = Instant::now() + Duration::from_secs(5);
    while s.spawner.processes().is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(150));
    assert!(!started.is_finished(), "it waits for the name");
    s.spawner.processes()[0].release();
    let said = started.join().expect("joined").expect("started");
    assert_eq!(said["id"], format!("codex:{NEW_SESSION}"));
    s.idle();
    let specs = s.spawner.specs();
    assert_eq!(specs.len(), 1, "one codex for one request");
    assert!(specs[0].args.iter().any(|a| a.contains("high")));
    assert_eq!(specs[0].args.last().map(String::as_str), Some("build it"));
}
