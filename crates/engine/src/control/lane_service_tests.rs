use super::*;
use crate::control::run::is_daemon_auth;
use crate::sessions::testutil::TempDir;
use std::sync::Mutex;

const EAUTH_TEXT: &str =
    "Couldn't reach the background service (EAUTH: its control key is missing or doesn't match)";

struct Recording(Mutex<Vec<Supervisor>>, bool);

impl Recording {
    fn new(works: bool) -> Recording {
        Recording(Mutex::new(Vec::new()), works)
    }
    fn ended(&self) -> Vec<Supervisor> {
        self.0.lock().unwrap().clone()
    }
}

impl Supervisors for Recording {
    fn end(&self, supervisor: &Supervisor) -> bool {
        self.0.lock().unwrap().push(supervisor.clone());
        self.1
    }
}

fn lane_without_key(tmp: &TempDir) -> std::path::PathBuf {
    let lane = tmp.path("lanes/work");
    std::fs::create_dir_all(lane.join("daemon")).unwrap();
    std::fs::write(
        lane.join("daemon.status.json"),
        r#"{"supervisorPid":4242,"supervisorProcStart":"Mon Dec 14 20:13:31 2026","workers":{}}"#,
    )
    .unwrap();
    assert!(!lane.join("daemon").join("control.key").exists());
    lane
}

fn start_plan(lane: &str) -> Plan {
    plan_new_session(&NewSession {
        folder: "/w/api",
        config_dir: Some(lane),
        flags: &[],
        trust: false,
    })
    .unwrap()
}

#[test]
fn a_start_on_a_lane_whose_daemon_answers_eauth_is_a_daemon_auth_error() {
    let tmp = TempDir::new("lane-eauth");
    let lane = lane_without_key(&tmp);
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let error = execute(&start_plan(&lane.to_string_lossy()), &launcher, &|_| {}).unwrap_err();
    assert_eq!(error, ControlError::DaemonAuth(EAUTH_TEXT.into()));
}

#[test]
fn eauth_on_a_stop_is_a_daemon_auth_error_too() {
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let plan = plan_stop_service("/lanes/work");
    let error = execute(&plan, &launcher, &|_| {}).unwrap_err();
    assert!(matches!(error, ControlError::DaemonAuth(_)));
}

#[test]
fn another_failure_stays_a_plain_failure() {
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, "no such thing")));
    let error = execute(&start_plan("/lanes/work"), &launcher, &|_| {}).unwrap_err();
    assert_eq!(error, ControlError::Failed("no such thing".into()));
}

#[test]
fn restart_stops_only_the_daemon_of_that_lane() {
    let tmp = TempDir::new("lane-restart");
    let lane = lane_without_key(&tmp);
    let launcher = FakeLauncher::new();
    let supervisors = Recording::new(true);
    let done = restart_service(&lane, &launcher, &supervisors).unwrap();
    assert_eq!(done, Restarted::Stopped);
    let commands = launcher.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(
        commands[0].argv,
        ["claude", "daemon", "stop", "--any"].map(String::from)
    );
    assert_eq!(
        commands[0].env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some(lane.to_string_lossy().into_owned()))
    );
    assert!(supervisors.ended().is_empty());
}

#[test]
fn a_stop_that_cannot_reach_the_daemon_ends_the_supervisor_named_in_the_lane() {
    let tmp = TempDir::new("lane-restart-eauth");
    let lane = lane_without_key(&tmp);
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let supervisors = Recording::new(true);
    let done = restart_service(&lane, &launcher, &supervisors).unwrap();
    assert_eq!(done, Restarted::Ended);
    assert_eq!(
        supervisors.ended(),
        vec![Supervisor {
            pid: 4242,
            started: "Mon Dec 14 20:13:31 2026".into()
        }]
    );
}

#[test]
fn a_failed_stop_with_no_supervisor_to_end_is_the_stop_error() {
    let tmp = TempDir::new("lane-restart-none");
    let lane = tmp.path("lanes/idle");
    std::fs::create_dir_all(&lane).unwrap();
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, EAUTH_TEXT)));
    let supervisors = Recording::new(true);
    let error = restart_service(&lane, &launcher, &supervisors).unwrap_err();
    assert!(matches!(error, ControlError::DaemonAuth(_)));
    assert!(supervisors.ended().is_empty());
}

#[test]
fn a_supervisor_that_does_not_end_leaves_the_stop_error() {
    let tmp = TempDir::new("lane-restart-stuck");
    let lane = lane_without_key(&tmp);
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(1, "stuck")));
    let supervisors = Recording::new(false);
    let error = restart_service(&lane, &launcher, &supervisors).unwrap_err();
    assert_eq!(error, ControlError::Failed("stuck".into()));
}

#[test]
fn the_status_file_names_the_supervisor() {
    let tmp = TempDir::new("lane-status");
    let lane = lane_without_key(&tmp);
    assert_eq!(read_supervisor(&lane).unwrap().pid, 4242);
    std::fs::write(lane.join("daemon.status.json"), r#"{"supervisorPid":1}"#).unwrap();
    assert_eq!(read_supervisor(&lane), None);
    std::fs::write(lane.join("daemon.status.json"), "not json").unwrap();
    assert_eq!(read_supervisor(&lane), None);
}

fn supervisor() -> Supervisor {
    Supervisor {
        pid: 4242,
        started: "Mon Dec 14 20:13:31 2026".into(),
    }
}

#[test]
fn ending_waits_until_the_supervisor_is_gone() {
    let polls = std::cell::Cell::new(0);
    let termed = std::cell::Cell::new(0);
    let paused = std::cell::Cell::new(0);
    let started = || {
        polls.set(polls.get() + 1);
        (polls.get() <= 4).then(|| "Mon Dec 14 20:13:31 2026".to_string())
    };
    let term = || {
        termed.set(termed.get() + 1);
        true
    };
    let pause = |_| paused.set(paused.get() + 1);
    assert!(end_and_wait(&supervisor(), &started, &term, &pause, 5_000));
    assert_eq!(termed.get(), 1);
    assert!(paused.get() >= 2);
}

#[test]
fn a_supervisor_that_ignores_term_is_not_reported_as_ended() {
    let paused = std::cell::Cell::new(0u64);
    let started = || Some("Mon Dec 14 20:13:31 2026".to_string());
    let pause = |ms| paused.set(paused.get() + ms);
    assert!(!end_and_wait(
        &supervisor(),
        &started,
        &|| true,
        &pause,
        1_000
    ));
    assert!(paused.get() >= 1_000);
}

#[test]
fn a_reused_pid_with_another_start_time_is_gone_and_is_never_signalled() {
    let termed = std::cell::Cell::new(false);
    let started = || Some("Tue Dec 15 09:00:00 2026".to_string());
    let term = || {
        termed.set(true);
        true
    };
    assert!(!end_and_wait(
        &supervisor(),
        &started,
        &term,
        &|_| {},
        1_000
    ));
    assert!(!termed.get());
}

#[test]
fn a_pid_that_changes_its_start_time_while_ending_counts_as_gone() {
    let polls = std::cell::Cell::new(0);
    let started = || {
        polls.set(polls.get() + 1);
        Some(if polls.get() <= 2 {
            "Mon Dec 14 20:13:31 2026".to_string()
        } else {
            "Tue Dec 15 09:00:00 2026".to_string()
        })
    };
    assert!(end_and_wait(
        &supervisor(),
        &started,
        &|| true,
        &|_| {},
        5_000
    ));
}

#[test]
fn a_failed_signal_or_an_unknown_start_ends_nothing() {
    let started = || Some("Mon Dec 14 20:13:31 2026".to_string());
    assert!(!end_and_wait(
        &supervisor(),
        &started,
        &|| false,
        &|_| {},
        1_000
    ));
    let unknown = Supervisor {
        pid: 4242,
        started: String::new(),
    };
    assert!(!end_and_wait(&unknown, &started, &|| true, &|_| {}, 1_000));
}

#[test]
fn only_the_daemons_control_key_error_is_a_daemon_auth_error() {
    assert!(is_daemon_auth(EAUTH_TEXT));
    for other in [
        "REAUTH required for the MCP server",
        "PREAUTH failed in /work/REAUTH-fix",
        "npm ERR! code EAUTH",
        "EAUTH: the proxy needs a login",
        "DEAUTH_ERROR control key",
        "the control key is fine",
    ] {
        assert!(!is_daemon_auth(other), "{other}");
    }
}

#[test]
fn an_unrelated_eauth_keeps_its_own_text() {
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::failed(
        1,
        "REAUTH needed for /work/REAUTH-fix",
    )));
    let error = execute(&start_plan("/lanes/work"), &launcher, &|_| {}).unwrap_err();
    assert_eq!(
        error,
        ControlError::Failed("REAUTH needed for /work/REAUTH-fix".into())
    );
}
