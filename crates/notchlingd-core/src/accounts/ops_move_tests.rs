use super::*;
use crate::acting_ops::ActingOps;
use notchling_engine::accounts::http::{HttpRequest, HttpResponse};
use notchling_engine::control::{Command, LaunchError, PtyScript};
use notchling_engine::lanes::{service_for, take_turn, Turn};
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const CONVERSATION: &str = "5e55a0de-1111-4222-8333-444455556666";
const SECOND: &str = "07e50000-1111-4222-8333-444455556666";
const JOB: &str = "5e55a0de";
const SECOND_JOB: &str = "07e50000";
const NEW_JOB: &str = "backgrounded · 9f8e7d6c (idle)\n";

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    turn_free: bool,
    listed: bool,
    record: Option<String>,
}

type OnRun = Box<dyn Fn(&str) + Send>;

struct Watching {
    fake: Arc<FakeLauncher>,
    root: PathBuf,
    seen: Mutex<Vec<Seen>>,
    on_run: Mutex<Option<OnRun>>,
}

impl Launcher for Watching {
    fn run(&self, command: &Command, timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        let file = self.root.join("data/lanes.json");
        let lanes = std::fs::read_to_string(&file).unwrap();
        let record = self.root.join("home/.claude/jobs").join(JOB);
        let record: Option<Value> = std::fs::read(record.join("state.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        self.seen.lock().unwrap().push(Seen {
            turn_free: take_turn(&file, Duration::ZERO).is_some(),
            listed: lanes.contains(ID2),
            record: record.and_then(|r| r["updatedAt"].as_str().map(String::from)),
        });
        if let Some(then) = self.on_run.lock().unwrap().as_ref() {
            then(&command.argv.join(" "));
        }
        self.fake.run(command, timeout)
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        self.fake.run_pty(script)
    }
}

struct Moving {
    w: World,
    acting: Arc<ActingOps>,
    watching: Arc<Watching>,
    chain: Arc<MemoryKeychain>,
    fake: Arc<FakeLauncher>,
    lane: PathBuf,
    main: PathBuf,
}

impl Moving {
    fn new(tag: &str, listed: Value) -> Moving {
        let http = Arc::new(ScriptedHttp::new());
        for _ in 0..3 {
            http.answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
        }
        Moving::over(tag, listed, http)
    }

    fn over(tag: &str, listed: Value, http: Arc<dyn HttpClient>) -> Moving {
        let chain = Arc::new(MemoryKeychain::new());
        let w = world(tag, true, chain.clone(), http);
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
        let watching = Arc::new(Watching {
            fake: fake.clone(),
            root: w.d.0.clone(),
            seen: Mutex::default(),
            on_run: Mutex::default(),
        });
        let launcher: Arc<dyn Launcher> = watching.clone();
        let roots = Roots {
            main_dir: main.clone(),
            lanes_file: w.d.0.join("data/lanes.json"),
        };
        let acting = setup_in(true, PROMPT, listed, roots, Some(launcher));
        let acting = Arc::new(acting.ops);
        w.ops.attach_acting(acting.clone());
        Moving {
            w,
            acting,
            watching,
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
                "cwd": self.w.d.0.join("work"), "updatedAt": at, "respawnFlags": ["--model", "opus"]})
            .to_string(),
        )
        .unwrap();
    }

    fn on_run(&self, then: impl Fn(&str) + Send + 'static) {
        *self.watching.on_run.lock().unwrap() = Some(Box::new(then));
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
        self.session(json!({"sessionId": CONVERSATION, "jobId": job, "status": "idle"}));
    }

    fn session(&self, mut session: Value) {
        let folder = self.lane.join("sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let pid = std::process::id();
        session["pid"] = json!(pid);
        std::fs::write(folder.join(format!("{pid}.json")), session.to_string()).unwrap();
    }

    fn lane_login(&self) -> String {
        let service = service_for(self.lane.to_str().unwrap()).unwrap();
        let login = json!({"claudeAiOauth": {"accessToken": "test-access-9",
            "refreshToken": "test-refresh-9", "expiresAt": 1_900_000_000_000_i64}});
        self.chain.put(&service, "me", &login.to_string());
        service
    }

    fn hold(&self) -> Turn {
        take_turn(&self.w.d.0.join("data/lanes.json"), Duration::ZERO).unwrap()
    }

    fn ran(&self) -> Vec<(String, bool)> {
        let commands = self.fake.commands();
        commands
            .iter()
            .map(|c| (c.argv.join(" "), on(c).as_deref() == self.lane.to_str()))
            .collect()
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
    let nowhere = std::env::temp_dir().join("nl-none/x.jsonl");
    let mut row = crate::acting_ops_tests::row(
        CONVERSATION,
        json!({"job": JOB}),
        "completed",
        nowhere.to_str(),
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

fn stop(job: &str) -> (String, bool) {
    (format!("claude stop {job}"), true)
}

fn start(conversation: &str, in_the_lane: bool) -> (String, bool) {
    (format!("claude --bg --resume {conversation}"), in_the_lane)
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
        let seen = |listed, at: &str| Seen {
            turn_free: false,
            listed,
            record: Some(at.to_string()),
        };
        assert_eq!(
            *m.watching.seen.lock().unwrap(),
            [
                seen(true, "2026-12-24T14:36:19Z"),
                seen(false, "2026-12-24T14:36:20Z")
            ],
            "{tag}: the lane leaves the list only once the record is the main login's"
        );
    }
}

#[test]
fn a_stop_that_fails_for_a_session_that_is_not_running_does_not_hold_the_move() {
    let m = Moving::new("moved-dead", json!([]));
    m.just_moved();
    m.fake
        .push_output(Ok(LaunchOutput::failed(1, "no such job")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([CONVERSATION]), "{done}");
    assert_eq!(done["errors"], json!({}), "{done}");
    assert_eq!(m.ran(), [stop(JOB), start(CONVERSATION, false)]);
}

#[test]
fn an_idle_session_that_was_not_running_is_kept_and_not_started() {
    let m = Moving::new("moved-idle", json!([]));
    m.talked(CONVERSATION);
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "running",
        "2026-12-24T14:36:20Z",
    );
    let done = m.move_all().unwrap();
    assert_eq!(done["closedLane"], "b", "{done}");
    assert_eq!(done["errors"], json!({}), "{done}");
    assert_eq!(m.ran(), []);
    assert!(m.main.join("jobs").join(JOB).join("state.json").is_file());
}

#[test]
fn a_session_that_never_got_a_prompt_or_cannot_be_read_does_not_block() {
    for op in [ops::ACCOUNTS_MOVE_ALL, ops::LANES_REMOVE] {
        let m = Moving::new(&format!("moved-silent-{op}"), json!([]));
        m.job(
            &m.lane,
            JOB,
            CONVERSATION,
            "working",
            "2026-12-24T14:36:20Z",
        );
        let torn = m.lane.join("jobs/half");
        std::fs::create_dir_all(&torn).unwrap();
        std::fs::write(torn.join("state.json"), "not json yet").unwrap();
        m.call(op, json!({"target": ID2, "name": "b"})).unwrap();
        assert_eq!(m.ran(), [], "{op}");
        assert!(!m.lane.exists(), "{op}");
        assert!(m.main.join("jobs").join(JOB).join("state.json").is_file());
        let kept = std::fs::read_dir(m.w.d.0.join("home/.claude-lanes/.kept")).unwrap();
        let kept: Vec<PathBuf> = kept.map(|e| e.unwrap().path()).collect();
        assert_eq!(kept.len(), 1, "{op}: {kept:?}");
        assert!(kept[0].join("jobs/half/state.json").is_file(), "{op}");
    }
}

#[test]
fn a_move_that_is_still_running_makes_the_next_one_wait_then_say_so() {
    let m = Moving::new("moved-busy", as_listed_after_the_move());
    m.just_moved();
    let _held = m.hold();
    let to = json!({"id": CONVERSATION, "to_config_dir": m.main, "config_dir": m.main});
    for e in [
        m.move_all().unwrap_err(),
        m.call(ops::LANES_REMOVE, json!({"name": "b"})).unwrap_err(),
        m.acting.call(&app(), ops::SESSION_MOVE, &to).unwrap_err(),
        m.acting.resume_session(&to).unwrap_err(),
    ] {
        assert_eq!(e.data.as_ref().unwrap()["reason"], "moving", "{e:?}");
        assert!(e.message.contains("Try again"), "{}", e.message);
    }
    let dry = json!({"target": ID2, "dryRun": true});
    assert!(m.call(ops::ACCOUNTS_MOVE_ALL, dry).is_ok());
    assert_eq!(m.ran(), []);
    m.untouched();
}

#[test]
fn a_session_move_keeps_its_turn_until_it_ends() {
    let mut listed = as_listed_after_the_move();
    listed[0]["transcriptPath"] = json!(format!("{CONVERSATION}.jsonl"));
    let m = Moving::new("moved-turn", listed);
    m.just_moved();
    let work = m.w.d.0.join("work");
    let trust = json!({"projects": {work.to_str().unwrap(): {"hasTrustDialogAccepted": true}}});
    std::fs::write(m.w.d.0.join("home/.claude.json"), trust.to_string()).unwrap();
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let to = json!({"id": CONVERSATION, "to_config_dir": m.main});
    let _ = m.acting.call(&app(), ops::SESSION_MOVE, &to);
    let seen = m.watching.seen.lock().unwrap().clone();
    assert!(!seen.is_empty(), "the move ran");
    assert!(seen.iter().all(|s| !s.turn_free), "{seen:?}");
    drop(m.hold());
}

struct StartsASession {
    job: &'static str,
    file: OnceLock<PathBuf>,
}

impl StartsASession {
    fn of(job: &'static str) -> Arc<StartsASession> {
        Arc::new(StartsASession {
            job,
            file: OnceLock::new(),
        })
    }
}

impl HttpClient for StartsASession {
    fn send(&self, request: &HttpRequest) -> HttpResponse {
        let token = request.bearer.as_ref().map(|token| token.expose());
        let mut who = profile(ID1, "one@example.com");
        if token == Some("test-access-9") {
            who = profile(ID2, "two@example.com");
            let file = self.file.get().unwrap();
            let pid = std::process::id();
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let session = json!({"pid": pid, "sessionId": CONVERSATION, "jobId": self.job});
            std::fs::write(file, session.to_string()).unwrap();
        }
        HttpResponse {
            status: 200,
            body: who.into_bytes(),
        }
    }
}

#[test]
fn a_stopped_session_that_starts_again_before_the_lane_closes_holds_it() {
    const ANOTHER_JOB: &str = "9f8e7d6c";
    for (tag, job, name) in [
        ("moved-again", JOB, "fix the build"),
        ("moved-again-as", ANOTHER_JOB, ANOTHER_JOB),
    ] {
        let http = StartsASession::of(job);
        let m = Moving::over(tag, json!([]), http.clone());
        m.just_moved();
        let service = m.lane_login();
        let pid = std::process::id();
        let file = m.lane.join("sessions").join(format!("{pid}.json"));
        http.file.set(file.clone()).unwrap();
        m.fake.push_output(Ok(LaunchOutput::ok("")));
        let done = m.move_all().unwrap();
        assert!(file.is_file(), "{tag}: it started during the check");
        let told = done["notMoved"].as_str().unwrap();
        assert!(told.contains(name), "{tag}: {told}");
        assert!(!told.contains("started again"), "{tag}: {told}");
        assert_eq!(done["moved"], json!([]), "{tag}: {done}");
        assert_eq!(m.ran(), [stop(JOB)], "{tag}: never a second time");
        assert!(m.chain.get(&service, "me").is_some(), "{tag}");
        m.untouched();
    }
}

#[test]
fn a_job_parked_in_a_terminal_does_not_hold_the_move() {
    let m = Moving::new("moved-parked", json!([]));
    m.just_moved();
    m.session(json!({"sessionId": "term", "parkedJobId": JOB}));
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([CONVERSATION]), "{done}");
    assert_eq!(done["errors"], json!({}), "{done}");
    assert!(!m.lane.exists());
}

#[test]
fn an_account_that_cannot_become_the_main_one_ends_the_move_as_failed() {
    let m = Moving::new("moved-no-switch", json!([]));
    m.just_moved();
    m.chain.put(SAVED_SERVICE, ID2, "{}");
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["closedLane"], "b", "{done}");
    assert_eq!(done["switchedTo"], Value::Null, "{done}");
    assert_eq!(done["moved"], json!([]), "{done}");
    let told = done["notMoved"].as_str().unwrap();
    assert!(told.contains("couldn't be switched"), "{told}");
    assert!(told.contains("The b lane is closed"), "{told}");
    assert_eq!(done["errors"], json!({"accounts": told}), "{done}");
    assert_eq!(m.ran(), [stop(JOB), start(CONVERSATION, false)]);
    assert!(m.live_login().contains("test-access-1"), "no switch");
    assert!(!m.lane.exists());
}

#[test]
fn with_no_lane_closed_a_failed_switch_puts_the_sessions_back() {
    const NO_LANE: &str = "a3a3:0303";
    let m = Moving::new("moved-no-switch-back", json!([]));
    m.just_moved();
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m
        .call(ops::ACCOUNTS_MOVE_ALL, json!({"target": NO_LANE}))
        .unwrap();
    let told = done["notMoved"].as_str().unwrap();
    assert!(told.starts_with("Nothing was moved"), "{told}");
    assert!(told.contains("were started again"), "{told}");
    assert_eq!(done["moved"], json!([]), "{done}");
    assert_eq!(done["errors"], json!({"accounts": told}), "{done}");
    assert_eq!(m.ran(), [stop(JOB), start(CONVERSATION, true)]);
    m.untouched();
}

#[test]
fn claude_code_in_a_terminal_keeps_its_lane() {
    let m = Moving::new("moved-terminal", json!([]));
    let service = m.lane_login();
    m.session(json!({"sessionId": "term"}));
    let e = m.call(ops::LANES_REMOVE, json!({"name": "b"})).unwrap_err();
    assert_eq!(e.message, notchling_locale::accounts::lane_in_use());
    assert!(m.chain.get(&service, "me").is_some(), "its login stays");
    assert!(m.lane.join("sessions").is_dir());
    let lanes = m.call(ops::LANES_LIST, json!({})).unwrap();
    assert_eq!(lanes["lanes"][0]["name"], "b");
}

#[cfg(unix)]
#[test]
fn a_removed_lane_whose_folder_stays_is_told_and_leaves_the_list() {
    use std::os::unix::fs::PermissionsExt;
    let m = Moving::new("moved-folder-stays", json!([]));
    let locked = m.lane.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("file"), "").unwrap();
    let mode = |mode| {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o500);
    if std::fs::write(locked.join("probe"), "").is_ok() {
        return;
    }
    let done = m.call(ops::LANES_REMOVE, json!({"name": "b"}));
    mode(0o700);
    let told = done.unwrap_err().message;
    assert!(told.contains("stays on disk"), "{told}");
    assert!(told.contains(m.lane.to_str().unwrap()), "{told}");
    let changed =
        m.w.room
            .named(notchling_local_api::topics::ACCOUNTS_CHANGED);
    assert_eq!(changed.last().unwrap()["lanes"], json!([]));
}

#[test]
fn a_session_that_starts_while_the_lane_login_is_checked_keeps_the_lane() {
    let http = StartsASession::of(JOB);
    let m = Moving::over("moved-late", json!([]), http.clone());
    m.talked(CONVERSATION);
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "stopped",
        "2026-12-24T14:36:20Z",
    );
    let service = m.lane_login();
    let pid = std::process::id();
    let file = m.lane.join("sessions").join(format!("{pid}.json"));
    http.file.set(file.clone()).unwrap();
    let e = m.call(ops::LANES_REMOVE, json!({"name": "b"})).unwrap_err();
    assert!(file.is_file(), "it started during the check");
    assert!(e.message.contains("fix the build"), "{}", e.message);
    assert!(m.chain.get(&service, "me").is_some(), "its login stays");
    m.untouched();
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
    m.runs(JOB);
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
    let told = done["notMoved"].as_str().unwrap();
    assert_eq!(done["errors"]["accounts"], told, "{done}");
    assert!(told.contains("didn't stop: fix the build"), "{told}");
    assert!(told.contains("were started again"), "{told}");
    let mut whole: Vec<_> = order
        .iter()
        .map(|id| stop(if id == CONVERSATION { JOB } else { SECOND_JOB }))
        .collect();
    whole.push(start(SECOND, true));
    assert_eq!(m.ran(), whole);
    m.untouched();
}

#[test]
fn a_session_that_was_not_running_is_not_started_when_the_others_go_back() {
    let m = Moving::new("moved-stuck-dead", json!([]));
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
    for _ in 0..2 {
        m.fake.push_output(Ok(LaunchOutput::failed(1, "no")));
    }
    let done = m.move_all().unwrap();
    let told = done["notMoved"].as_str().unwrap();
    assert!(!told.contains("started again"), "{told}");
    let mut ran = m.ran();
    ran.sort();
    assert_eq!(ran, [stop(SECOND_JOB), stop(JOB)]);
    m.untouched();
}

#[test]
fn a_session_that_cannot_start_again_in_its_lane_is_named() {
    let m = Moving::new("moved-unclosed-lost", json!([]));
    m.just_moved();
    m.lane_login();
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::failed(1, "no")));
    let done = m.move_all().unwrap();
    let told = done["notMoved"].as_str().unwrap();
    assert!(told.contains("started again: fix the build"), "{told}");
    assert!(!told.contains("were started again"), "{told}");
    assert!(done["errors"][CONVERSATION].is_string(), "{done}");
}

#[test]
fn a_lane_that_cannot_close_gets_its_stopped_session_back() {
    let m = Moving::new("moved-unclosed", json!([]));
    m.just_moved();
    let service = m.lane_login();
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([]), "{done}");
    let told = done["notMoved"].as_str().unwrap();
    assert!(told.contains("couldn't be closed"), "{told}");
    assert!(told.contains("were started again"), "{told}");
    let detail = done["errors"]["accounts"].as_str().unwrap();
    assert!(detail.starts_with(told) && detail != told, "{detail}");
    assert_eq!(m.ran(), [stop(JOB), start(CONVERSATION, true)]);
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

#[path = "ops_move_exit_tests.rs"]
mod exit_tests;

#[test]
fn a_restart_holds_up_only_the_moves_that_touch_its_job_or_its_lane() {
    let m = Moving::new("moved-starting", as_listed_after_the_move());
    m.just_moved();
    for (job, lane) in [(JOB, None), ("other000", m.lane.to_str())] {
        let _claim = m.hold().claim(job, lane).unwrap();
        let e = m.move_all().unwrap_err();
        assert_eq!(e.data.unwrap()["reason"], "moving", "{job}");
    }
    let claim = m.hold().claim(JOB, m.lane.to_str()).unwrap();
    let e = m.call(ops::LANES_REMOVE, json!({"name": "b"})).unwrap_err();
    assert_eq!(e.data.unwrap()["reason"], "moving");
    assert_eq!(m.ran(), []);
    m.untouched();
    drop(claim);
    let _elsewhere = m.hold().claim("other000", Some("/lanes/c")).unwrap();
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([CONVERSATION]), "{done}");
}
