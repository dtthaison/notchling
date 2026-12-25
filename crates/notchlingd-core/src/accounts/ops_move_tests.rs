use super::*;
use notchling_engine::control::Command;
use serde_json::Value;
use std::path::Path;

const CONVERSATION: &str = "5e55a0de-1111-4222-8333-444455556666";
const SECOND: &str = "07e50000-1111-4222-8333-444455556666";
const JOB: &str = "5e55a0de";
const SECOND_JOB: &str = "07e50000";
const NEW_JOB: &str = "backgrounded · 9f8e7d6c (idle)\n";

struct Moving {
    w: World,
    chain: Arc<MemoryKeychain>,
    fake: Arc<FakeLauncher>,
    lane: PathBuf,
    main: PathBuf,
}

impl Moving {
    fn new(tag: &str, listed: Value) -> Moving {
        let chain = Arc::new(MemoryKeychain::new());
        let http = Arc::new(ScriptedHttp::new());
        let w = world(tag, true, chain.clone(), http.clone());
        std::fs::write(
            w.d.0.join("home/.claude.json"),
            "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\"}}",
        )
        .unwrap();
        chain.put(
            LIVE_SERVICE,
            "me",
            r#"{"claudeAiOauth":{"accessToken":"test-access-1"}}"#,
        );
        chain.put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
        for _ in 0..3 {
            http.answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
        }
        let main = w.d.0.join("home/.claude");
        let lane = w.d.0.join("home/.claude-lanes/b");
        std::fs::create_dir_all(main.join("projects/-tmp-demo")).unwrap();
        std::fs::create_dir_all(&lane).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(main.join("projects"), lane.join("projects")).unwrap();
        std::fs::create_dir_all(w.d.0.join("data")).unwrap();
        std::fs::write(
            w.d.0.join("data/lanes.json"),
            json!([{"name": "b", "path": lane, "accountID": ID2, "email": "two@example.com"}])
                .to_string(),
        )
        .unwrap();
        let fake = Arc::new(FakeLauncher::new());
        let launcher: Arc<dyn Launcher> = fake.clone();
        let roots = Roots {
            main_dir: main.clone(),
            lanes_file: w.d.0.join("data/lanes.json"),
        };
        let acting = setup_in(true, PROMPT, listed, roots, Some(launcher));
        w.ops.attach_acting(Arc::new(acting.ops));
        Moving {
            w,
            chain,
            fake,
            lane,
            main,
        }
    }

    fn job(&self, dir: &Path, id: &str, conversation: &str, state: &str, at: &str) {
        let folder = dir.join("jobs").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("state.json"),
            json!({"state": state, "name": "fix the build", "sessionId": conversation,
                "cwd": "/tmp/demo", "updatedAt": at, "respawnFlags": ["--model", "opus"]})
            .to_string(),
        )
        .unwrap();
    }

    fn talked(&self, conversation: &str) {
        let file = self
            .main
            .join("projects/-tmp-demo")
            .join(format!("{conversation}.jsonl"));
        std::fs::write(file, "{}\n").unwrap();
    }

    fn just_moved(&self) {
        self.talked(CONVERSATION);
        self.job(
            &self.main,
            JOB,
            CONVERSATION,
            "stopped",
            "2026-12-24T14:36:19Z",
        );
        self.job(
            &self.lane,
            JOB,
            CONVERSATION,
            "working",
            "2026-12-24T14:36:20Z",
        );
    }

    fn runs(&self, job: &str) {
        let folder = self.lane.join("sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let pid = std::process::id();
        std::fs::write(
            folder.join(format!("{pid}.json")),
            json!({"pid": pid, "sessionId": CONVERSATION, "jobId": job, "status": "idle"})
                .to_string(),
        )
        .unwrap();
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, notchling_local_api::ApiError> {
        self.w.ops.call(&app(), op, &args)
    }

    fn move_all(&self) -> Result<Value, notchling_local_api::ApiError> {
        self.call(ops::ACCOUNTS_MOVE_ALL, json!({"target": ID2}))
    }

    fn live_login(&self) -> String {
        self.chain.get(LIVE_SERVICE, "me").unwrap()
    }

    fn untouched(&self) {
        assert!(self.live_login().contains("test-access-1"), "no switch");
        assert!(self.lane.join("jobs").join(JOB).is_dir(), "the job stays");
        let lanes = std::fs::read_to_string(self.w.d.0.join("data/lanes.json")).unwrap();
        assert!(lanes.contains(ID2), "the lane stays: {lanes}");
    }
}

fn as_listed_before_the_move() -> Value {
    let mut row = crate::acting_ops_tests::row(
        CONVERSATION,
        json!({"job": JOB}),
        "completed",
        Some("/tmp/none/x.jsonl"),
    );
    row["label"] = json!("Stopped");
    row["configDir"] = Value::Null;
    json!([row])
}

fn as_listed_after_the_move() -> Value {
    json!([crate::acting_ops_tests::row(
        CONVERSATION,
        json!({"job": JOB}),
        "working",
        None
    )])
}

fn on(command: &Command) -> Option<String> {
    command.env.get("CLAUDE_CONFIG_DIR").cloned().flatten()
}

#[test]
fn a_session_just_moved_into_the_lane_goes_on_when_that_account_becomes_the_main_one() {
    for (tag, listed) in [
        ("moved-unlisted", as_listed_before_the_move()),
        ("moved-no-link", as_listed_after_the_move()),
        ("moved-hidden", json!([])),
    ] {
        let m = Moving::new(tag, listed);
        m.just_moved();
        m.fake.push_output(Ok(LaunchOutput::ok("")));
        m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
        let done = m.move_all().unwrap();
        assert_eq!(done["moved"], json!([CONVERSATION]), "{tag}: {done}");
        assert_eq!(done["errors"], json!({}), "{tag}: {done}");
        assert_eq!(done["closedLane"], "b", "{tag}: {done}");
        assert_eq!(done["switchedTo"], ID2, "{tag}: {done}");
        let commands = m.fake.commands();
        assert_eq!(commands.len(), 2, "{tag}: {commands:?}");
        assert_eq!(commands[0].argv, ["claude", "stop", JOB], "{tag}");
        assert_eq!(on(&commands[0]).as_deref(), m.lane.to_str(), "{tag}");
        assert!(
            commands[1]
                .argv
                .ends_with(&["--bg".into(), "--resume".into(), CONVERSATION.into()]),
            "{tag}: {:?}",
            commands[1].argv
        );
        assert_eq!(on(&commands[1]), None, "{tag}: on the main login");
        assert!(!m.lane.exists(), "{tag}: the lane's folder is gone");
    }
}

#[test]
fn a_session_with_no_conversation_yet_stops_move_all_before_anything_changes() {
    let m = Moving::new("moved-empty", as_listed_after_the_move());
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "working",
        "2026-12-24T14:36:20Z",
    );
    for dry in [true, false] {
        let e = m
            .call(
                ops::ACCOUNTS_MOVE_ALL,
                json!({"target": ID2, "dryRun": dry}),
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Failed);
        assert!(e.message.contains("Nothing was moved"), "{}", e.message);
    }
    assert!(m.fake.calls().is_empty(), "nothing stopped");
    m.untouched();
}

#[test]
fn a_session_that_will_not_stop_keeps_the_lane_and_the_others_go_back() {
    let m = Moving::new("moved-stuck", json!([]));
    m.just_moved();
    m.runs(JOB);
    m.talked(SECOND);
    m.job(
        &m.lane,
        SECOND_JOB,
        SECOND,
        "working",
        "2026-12-24T14:36:21Z",
    );
    let refused = LaunchOutput::failed(1, "no");
    let dry = m
        .call(
            ops::ACCOUNTS_MOVE_ALL,
            json!({"target": ID2, "dryRun": true}),
        )
        .unwrap();
    let order = dry["plan"]["jobs"].as_array().unwrap();
    assert_eq!(order.len(), 2, "{dry}");
    for id in order {
        m.fake.push_output(Ok(if id == CONVERSATION {
            refused.clone()
        } else {
            LaunchOutput::ok("")
        }));
    }
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([]), "{done}");
    assert_eq!(done["closedLane"], Value::Null, "{done}");
    assert_eq!(done["switchedTo"], Value::Null, "{done}");
    assert!(done["errors"][CONVERSATION].is_string(), "{done}");
    assert!(done["errors"]["accounts"].is_string(), "{done}");
    let commands = m.fake.commands();
    let back = commands.last().unwrap();
    assert!(back.argv.contains(&SECOND.to_string()), "{:?}", back.argv);
    assert_eq!(on(back).as_deref(), m.lane.to_str(), "back in its lane");
    m.untouched();
}

#[test]
fn a_lane_that_cannot_close_gets_its_stopped_session_back() {
    let m = Moving::new("moved-unclosed", json!([]));
    m.just_moved();
    let service = notchling_engine::lanes::service_for(m.lane.to_str().unwrap()).unwrap();
    let login = json!({"claudeAiOauth": {"accessToken": "test-access-9",
        "refreshToken": "test-refresh-9", "expiresAt": 1_900_000_000_000_i64}});
    m.chain.put(&service, "me", &login.to_string());
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([]), "{done}");
    assert!(done["errors"]["accounts"].is_string(), "{done}");
    let commands = m.fake.commands();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert_eq!(on(&commands[1]).as_deref(), m.lane.to_str());
    assert!(commands[1].argv.contains(&CONVERSATION.to_string()));
    assert!(m.chain.get(&service, "me").is_some(), "its login stays");
    m.untouched();
}

#[test]
fn a_session_that_cannot_start_on_the_main_login_leaves_its_record_there() {
    let m = Moving::new("moved-lost", json!([]));
    m.talked(CONVERSATION);
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "working",
        "2026-12-24T14:36:20Z",
    );
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::failed(1, "no")));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([]), "{done}");
    assert!(done["errors"][CONVERSATION].is_string(), "{done}");
    let record = m.main.join("jobs").join(JOB).join("state.json");
    let kept: Value = serde_json::from_slice(&std::fs::read(record).unwrap()).unwrap();
    assert_eq!(kept["sessionId"], CONVERSATION);
}

#[test]
fn an_ended_session_in_the_lane_is_not_started_but_its_record_stays() {
    let m = Moving::new("moved-ended", json!([]));
    m.talked(CONVERSATION);
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "stopped",
        "2026-12-24T14:36:20Z",
    );
    let done = m.move_all().unwrap();
    assert_eq!(done["closedLane"], "b", "{done}");
    assert!(m.fake.calls().is_empty(), "nothing is started");
    assert!(m.main.join("jobs").join(JOB).join("state.json").is_file());
}

#[test]
fn a_lane_that_holds_a_session_is_not_removed() {
    let m = Moving::new("moved-remove", json!([]));
    m.just_moved();
    let e = m.call(ops::LANES_REMOVE, json!({"name": "b"})).unwrap_err();
    assert!(e.message.contains("fix the build"), "{}", e.message);
    m.untouched();
}
