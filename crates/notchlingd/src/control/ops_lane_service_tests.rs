use crate::acting_ops_tests::{app, sessions, setup_in, Setup, PROMPT};
use notchling_engine::control::{FakeLauncher, LaunchOutput, Launcher, Supervisor, Supervisors};
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const EAUTH_TEXT: &str = "Couldn't reach the background service (EAUTH: its control key is missing or doesn't match - retry, and restart the Claude Code daemon if this persists)";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct FakeSupervisors(Mutex<Vec<Supervisor>>);

impl Supervisors for FakeSupervisors {
    fn end(&self, supervisor: &Supervisor) -> bool {
        self.0.lock().unwrap().push(supervisor.clone());
        true
    }
}

struct Rig {
    _dir: Dir,
    s: Setup,
    fake: Arc<FakeLauncher>,
    supervisors: Arc<FakeSupervisors>,
    lane: PathBuf,
}

fn rig(tag: &str, on: bool) -> Rig {
    let dir = std::env::temp_dir().join(format!("nl-lane-svc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lane = dir.join("lanes").join("work");
    std::fs::create_dir_all(lane.join("daemon")).unwrap();
    std::fs::write(
        lane.join("daemon.status.json"),
        r#"{"supervisorPid":4242,"supervisorProcStart":"Mon Dec 14 20:13:31 2026"}"#,
    )
    .unwrap();
    assert!(!lane.join("daemon").join("control.key").exists());
    std::fs::write(
        dir.join("lanes.json"),
        json!([{"name": "work", "path": lane, "accountID": "acc-w", "email": "w@example.com"}])
            .to_string(),
    )
    .unwrap();
    let roots = Roots {
        main_dir: dir.join("claude"),
        lanes_file: dir.join("lanes.json"),
    };
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake.clone();
    let mut s = setup_in(on, PROMPT, sessions(), roots, Some(launcher));
    let supervisors = Arc::new(FakeSupervisors::default());
    s.ops = s.ops.with_supervisors(supervisors.clone());
    Rig {
        _dir: Dir(dir),
        s,
        fake,
        supervisors,
        lane,
    }
}

fn call(r: &Rig, op: &str, args: Value) -> Result<Value, ApiError> {
    r.s.ops.call(&app(), op, &args)
}

#[test]
fn a_new_session_on_a_lane_whose_daemon_answers_eauth_names_the_lane_and_the_reason() {
    let r = rig("eauth", true);
    r.fake.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let e = call(
        &r,
        ops::SESSION_NEW,
        json!({"folder": "/w/api", "config_dir": r.lane}),
    )
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(e.message, notchling_locale::chat::lane_service_lost());
    assert!(!e.message.contains("EAUTH"));
    let data = e.data.unwrap();
    assert_eq!(data["reason"], "daemon_auth");
    assert_eq!(data["lane"], "work");
}

#[test]
fn eauth_on_the_main_login_keeps_claude_codes_own_words() {
    let r = rig("eauth-main", true);
    r.fake.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let e = call(&r, ops::SESSION_NEW, json!({"folder": "/w/api"})).unwrap_err();
    assert!(e.message.contains("EAUTH"));
    assert_eq!(e.data, None);
}

#[test]
fn restart_service_stops_only_the_daemon_of_that_lane() {
    let r = rig("restart", true);
    let done = call(&r, ops::LANES_RESTART_SERVICE, json!({"name": "work"})).unwrap();
    assert_eq!(done, json!({"restarted": true, "lane": "work"}));
    let commands = r.fake.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(
        commands[0].argv,
        ["claude", "daemon", "stop", "--any"].map(String::from)
    );
    assert_eq!(
        commands[0].env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some(
            std::fs::canonicalize(&r.lane)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        ))
    );
    assert!(r.supervisors.0.lock().unwrap().is_empty());
    assert!(r.lane.join("daemon").is_dir());
}

#[test]
fn restart_service_ends_the_named_supervisor_when_the_stop_cannot_reach_the_daemon() {
    let r = rig("restart-eauth", true);
    r.fake.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let done = call(&r, ops::LANES_RESTART_SERVICE, json!({"name": "work"})).unwrap();
    assert_eq!(done["restarted"], true);
    assert_eq!(
        *r.supervisors.0.lock().unwrap(),
        [Supervisor {
            pid: 4242,
            started: "Mon Dec 14 20:13:31 2026".into()
        }]
    );
}

#[test]
fn restart_service_refuses_an_unknown_lane_and_runs_nothing_while_acting_is_off() {
    let r = rig("restart-refused", true);
    let e = call(&r, ops::LANES_RESTART_SERVICE, json!({"name": "nope"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(r.fake.calls().is_empty());
    let off = rig("restart-off", false);
    let e = call(&off, ops::LANES_RESTART_SERVICE, json!({"name": "work"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(off.fake.calls().is_empty());
    assert!(off.supervisors.0.lock().unwrap().is_empty());
}

fn lanes_file(r: &Rig, lanes: Value) {
    std::fs::write(r._dir.0.join("lanes.json"), lanes.to_string()).unwrap();
}

fn lane_entry(name: &str, path: &str) -> Value {
    json!({"name": name, "path": path, "accountID": "acc-w", "email": "w@example.com"})
}

fn refused(r: &Rig) -> ApiError {
    let e = call(r, ops::LANES_RESTART_SERVICE, json!({"name": "work"})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(r.fake.calls().is_empty());
    assert!(r.supervisors.0.lock().unwrap().is_empty());
    e
}

#[cfg(unix)]
#[test]
fn a_lane_folder_that_is_the_main_folder_through_a_symlink_is_refused() {
    let r = rig("symlink-main", true);
    let main = r._dir.0.join("claude");
    std::fs::create_dir_all(&main).unwrap();
    let link = r._dir.0.join("lanes").join("alias");
    std::os::unix::fs::symlink(&main, &link).unwrap();
    lanes_file(&r, json!([lane_entry("work", &link.to_string_lossy())]));
    refused(&r);
}

#[test]
fn a_lane_folder_with_dot_dot_that_reaches_the_main_folder_is_refused() {
    let r = rig("dotdot-main", true);
    let main = r._dir.0.join("claude");
    std::fs::create_dir_all(&main).unwrap();
    let sneaky = r
        ._dir
        .0
        .join("lanes")
        .join("work")
        .join("..")
        .join("..")
        .join("claude");
    lanes_file(&r, json!([lane_entry("work", &sneaky.to_string_lossy())]));
    refused(&r);
}

#[test]
fn a_relative_lane_path_is_refused() {
    let r = rig("relative", true);
    lanes_file(&r, json!([lane_entry("work", "lanes/work")]));
    refused(&r);
}

#[cfg(unix)]
#[test]
fn two_lanes_on_one_folder_are_refused() {
    let r = rig("twice", true);
    let lane = r.lane.to_string_lossy().into_owned();
    let alias = r._dir.0.join("alias");
    std::os::unix::fs::symlink(&r.lane, &alias).unwrap();
    lanes_file(
        &r,
        json!([
            lane_entry("work", &lane),
            lane_entry("twin", &alias.to_string_lossy())
        ]),
    );
    let e = refused(&r);
    assert_eq!(e.data.unwrap()["reason"], "lane_folder_shared");
}

#[cfg(unix)]
#[test]
fn a_symlinked_lane_folder_restarts_through_its_real_path() {
    let r = rig("symlink-ok", true);
    let alias = r._dir.0.join("alias");
    std::os::unix::fs::symlink(&r.lane, &alias).unwrap();
    lanes_file(&r, json!([lane_entry("work", &alias.to_string_lossy())]));
    call(&r, ops::LANES_RESTART_SERVICE, json!({"name": "work"})).unwrap();
    let real = std::fs::canonicalize(&r.lane).unwrap();
    assert_eq!(
        r.fake.commands()[0].env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some(real.to_string_lossy().into_owned()))
    );
}

#[test]
fn a_login_request_for_a_lane_account_starts_its_session_in_that_lanes_folder() {
    let r = rig("login-lane", true);
    let _ = call(&r, ops::ACCOUNTS_LOGIN, json!({"account": "acc-w"}));
    let commands = r.fake.commands();
    assert!(!commands.is_empty());
    assert_eq!(
        commands[0].env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some(r.lane.to_string_lossy().into_owned()))
    );
}

#[test]
fn a_login_request_for_the_main_account_leaves_the_config_folder_alone() {
    let r = rig("login-main", true);
    let _ = call(&r, ops::ACCOUNTS_LOGIN, json!({"account": "acc-main"}));
    let commands = r.fake.commands();
    assert!(!commands.is_empty());
    assert!(commands[0]
        .env
        .get("CLAUDE_CONFIG_DIR")
        .is_none_or(Option::is_none));
}
