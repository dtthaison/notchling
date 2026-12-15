use super::*;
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
