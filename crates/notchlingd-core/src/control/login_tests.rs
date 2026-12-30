use crate::accounts_login::{Check, LoginDesk, Logins, SignInPage};
use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, sessions, setup_in, PROMPT};
use crate::control_ops::login::ActingSessions;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::outbox_ops::OutboxOps;
use notchling_engine::control::{Call, FakeLauncher, LaunchOutput, Launcher};
use notchling_engine::outbox::OutboxStore;
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const JOB: &str = "6ce4c19c";
const STATE: &str = r#"{"state":"idle","tempo":"idle","detail":"x","template":"bg","name":"main",
"inFlight":{"tasks":0,"queued":0,"kinds":[],"drainableMonitors":0},
"sessionId":"be50d36a-4348-4ba6-ab58-96959399a893","linkScanPath":"/nonexistent/x.jsonl",
"cwd":"/w/api","updatedAt":"2026-11-14T22:54:49.559Z"}"#;

struct NoBrowser;

impl LoginDesk for NoBrowser {
    fn check(&self, _account: &str) -> Check {
        Check::Expired
    }

    fn changed(&self) {}

    fn busy(&self, _config_dir: Option<&str>) -> bool {
        false
    }

    fn renew(&self, _config_dir: Option<&str>) {}

    fn sign_in(&self, _account: &str) -> Result<SignInPage, String> {
        Err("No browser here.".into())
    }
}

struct Rig {
    pub dir: TempDir,
    ops: Arc<ActingOps>,
    outbox: Arc<OutboxOps>,
    fake: Arc<FakeLauncher>,
    lane: PathBuf,
}

fn rig(tag: &str, job_file: bool, lane_folder: Option<&str>) -> Rig {
    let dir = TempDir::new(tag);
    if job_file {
        dir.write(&format!("claude/jobs/{JOB}/state.json"), STATE);
    }
    let lane = dir.path("lanes/work");
    std::fs::create_dir_all(&lane).unwrap();
    dir.write(
        "data/lanes.json",
        &json!([{"name": "work", "path": lane, "accountID": "acc-w", "email": "w@example.com", "folder": lane_folder}])
            .to_string(),
    );
    let roots = Roots {
        main_dir: dir.path("claude"),
        lanes_file: dir.path("data/lanes.json"),
    };
    let fake = Arc::new(FakeLauncher::new());
    fake.push_output(Ok(LaunchOutput::ok(&format!(
        "backgrounded · {JOB} · api (idle)\n"
    ))));
    let launcher: Arc<dyn Launcher> = fake.clone();
    let s = setup_in(true, PROMPT, sessions(), roots.clone(), Some(launcher));
    let room = s.room.clone();
    let ops = Arc::new(s.ops);
    let logins = Logins::new(
        Arc::new(NoBrowser),
        Arc::new(ActingSessions(Arc::downgrade(&ops))),
        room.clone(),
        dir.path("data/login-sessions"),
    )
    .with_spawn(Arc::new(|job| job()))
    .with_pause(Arc::new(|_| {}));
    ops.attach_logins(Arc::new(logins));
    let outbox = Arc::new(OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(json!([]))),
        roots,
        ops.acting_switch(),
        room,
        None,
    ));
    ops.attach_outbox(outbox.clone());
    Rig {
        dir,
        ops,
        outbox,
        fake,
        lane,
    }
}

fn login(r: &Rig, account: &str) -> Result<Value, ApiError> {
    r.ops
        .call(&app(), ops::ACCOUNTS_LOGIN, &json!({"account": account}))
}

fn queued(r: &Rig) -> Vec<Value> {
    r.outbox
        .call(&app(), ops::OUTBOX_LIST, &json!({}))
        .unwrap()
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn trusted(folder: &std::path::Path) -> String {
    json!({"projects": {folder.to_string_lossy(): {"hasTrustDialogAccepted": true}}}).to_string()
}

fn ptys(r: &Rig) -> usize {
    r.fake
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::Pty(_)))
        .count()
}

fn shown(r: &Rig) -> String {
    format!("{:?}", r.fake.calls())
}

fn debug_has(text: &str, path: &std::path::Path) -> bool {
    let quoted = format!("{:?}", path.to_string_lossy());
    text.contains(&quoted[1..quoted.len() - 1])
}

fn shows(r: &Rig, path: &std::path::Path) -> bool {
    debug_has(&shown(r), path)
}

#[test]
fn a_lane_login_starts_in_the_lanes_last_folder_and_queues_slash_login() {
    let work = TempDir::new("login-work");
    let folder = work.root().to_path_buf();
    let r = rig("login-lane-folder", true, folder.to_str());
    r.dir.write("lanes/work/.claude.json", &trusted(&folder));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(reply["jobId"], JOB);
    assert_eq!(reply["lane"], "work");
    assert_eq!(reply["folder"], json!(folder));
    assert_eq!(ptys(&r), 0, "a trusted folder needs no trust step");
    assert_eq!(reply["account"], "acc-w");
    assert_eq!(reply["state"], "failed", "{reply}");
    assert_eq!(
        reply["next"],
        json!(notchling_locale::accounts::login_next())
    );
    assert!(
        queued(&r).is_empty(),
        "a menu command is never queued for a background session"
    );
    assert!(shows(&r, &folder));
    assert!(shows(&r, &r.lane));
}

#[test]
fn a_lane_login_without_a_last_folder_uses_a_trusted_project_of_that_lane() {
    let work = TempDir::new("login-project");
    let r = rig("login-lane-project", true, None);
    r.dir
        .write("lanes/work/.claude.json", &trusted(work.root()));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(reply["folder"], json!(work.root()));
    assert_eq!(ptys(&r), 0);
}

#[test]
fn a_lane_login_with_no_folder_uses_its_own_folder_and_trusts_it_in_that_lane_only() {
    let r = rig("login-own", true, None);
    let reply = login(&r, "acc-w").unwrap();
    let own = r.dir.path("data").join("login-sessions").join("work");
    assert_eq!(reply["folder"], json!(own));
    assert!(own.is_dir());
    assert_ne!(own, r.dir.root());
    assert_eq!(ptys(&r), 1, "the trust step runs once");
    let calls = r.fake.calls();
    let Some(Call::Pty(script)) = calls.first() else {
        panic!("the trust step comes first: {calls:?}");
    };
    let text = format!("{script:?}");
    assert!(debug_has(&text, &own), "{text}");
    assert!(debug_has(&text, &r.lane), "{text}");
}

#[test]
fn a_lane_folder_that_is_the_home_folder_is_not_used() {
    let r = rig("login-home", true, None);
    let home = r.dir.root().to_path_buf();
    r.dir.write(
        "data/lanes.json",
        &json!([{"name": "work", "path": r.lane, "accountID": "acc-w", "email": "w@example.com", "folder": home}])
            .to_string(),
    );
    r.dir.write("lanes/work/.claude.json", &trusted(&home));
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(
        reply["folder"],
        json!(r.dir.path("data").join("login-sessions").join("work"))
    );
}

#[test]
fn the_main_login_signs_in_from_a_trusted_project_or_its_own_folder() {
    let r = rig("login-main", true, None);
    r.ops.attach_main_holds(Arc::new(|id| id == "acc-main"));
    let reply = login(&r, "acc-main").unwrap();
    let own = r.dir.path("data").join("login-sessions").join("main");
    assert_eq!(reply["folder"], json!(own));
    assert_eq!(reply["lane"], Value::Null);
    assert!(!shows(&r, &r.lane));
    assert!(queued(&r).is_empty());
}

#[test]
fn a_login_for_an_account_nothing_holds_is_refused_and_starts_nothing() {
    let r = rig("login-nobody", true, None);
    for attached in [false, true] {
        if attached {
            r.ops.attach_main_holds(Arc::new(|id| id == "acc-main"));
        }
        let e = login(&r, "acc-other").unwrap_err();
        assert_eq!(e.message, crate::account_asks::LOGIN_NOT_IN_USE);
        assert!(format!("{e:?}").contains("not_in_use"), "{e:?}");
    }
    assert!(r.fake.calls().is_empty());
    assert!(queued(&r).is_empty());
}

fn ran(r: &Rig, word: &str) -> usize {
    r.fake
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::Run(command, _) if command.argv.get(1).is_some_and(|a| a == word)))
        .count()
}

fn unprompted(r: &Rig, lines: &str) {
    let transcript = r.dir.path("transcript.jsonl");
    r.dir.write("transcript.jsonl", lines);
    r.dir.write(
        &format!("claude/jobs/{JOB}/state.json"),
        &json!({"state": "working", "needs": "send a prompt to start", "name": "x",
                "sessionId": "be50d36a-4348-4ba6-ab58-96959399a893",
                "linkScanPath": transcript, "updatedAt": "2026-11-14T22:54:49.559Z"})
        .to_string(),
    );
}

#[test]
fn a_login_session_nobody_typed_in_is_stopped_and_removed() {
    let r = rig("login-unused", false, None);
    unprompted(&r, "{\"type\":\"user\",\"isMeta\":true}\n");
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop"), 1, "{}", shown(&r));
    assert_eq!(ran(&r, "rm"), 1, "{}", shown(&r));
    assert_eq!(reply["jobId"], Value::Null);
}

#[test]
fn a_login_session_someone_typed_in_is_left_running() {
    let r = rig("login-typed", false, None);
    unprompted(
        &r,
        "{\"type\":\"user\",\"message\":{\"content\":\"/login\"}}\n",
    );
    let reply = login(&r, "acc-w").unwrap();
    assert_eq!(ran(&r, "stop") + ran(&r, "rm"), 0, "{}", shown(&r));
    assert_eq!(reply["jobId"], JOB);
}
