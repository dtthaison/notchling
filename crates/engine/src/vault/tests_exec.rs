#![cfg(unix)]

use super::exec::{run, Ran, Run, MAX_OUTPUT, STOPPED_RUN};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const FAKE: &str = "fake-value-for-tests-only";

fn secrets() -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let env = BTreeMap::from([("DEMO_TOKEN".to_string(), FAKE.to_string())]);
    let hide = super::hide_forms(FAKE, "[secret:demo]");
    (env, hide)
}

fn shell(line: &str) -> Run {
    Run {
        argv: vec![line.to_string()],
        cwd: None,
        env: BTreeMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]),
    }
}

fn on() -> bool {
    true
}

#[test]
fn the_secret_reaches_the_child_and_its_output_is_masked() {
    let (env, hide) = secrets();
    let ran = run(
        &shell("echo \"$DEMO_TOKEN\"; echo \"x$DEMO_TOKEN\" >&2; exit 3"),
        &env,
        &hide,
        Duration::from_secs(20),
        &on,
    );
    assert_eq!(ran.exit, 3);
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(!out.contains(FAKE) && !err.contains(FAKE));
    assert!(out.contains("[secret:demo]"), "{out}");
    assert!(err.contains("[secret:demo]"), "{err}");
    let json = ran.to_json().to_string();
    assert!(!json.contains(FAKE));
}

#[test]
fn the_child_gets_only_the_given_environment() {
    std::env::set_var("NOTCHLING_EXEC_TEST_DAEMON_ONLY", "daemon");
    let (env, hide) = secrets();
    let mut request = shell("echo \"[$NOTCHLING_EXEC_TEST_DAEMON_ONLY][$FROM_CALLER]\"");
    request
        .env
        .insert("FROM_CALLER".to_string(), "caller".to_string());
    let ran = run(&request, &env, &hide, Duration::from_secs(20), &on);
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "[][caller]\n");
}

#[test]
fn it_runs_in_the_given_folder() {
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let (env, hide) = secrets();
    let mut request = shell("pwd -P");
    request.cwd = Some(dir.clone());
    let ran = run(&request, &env, &hide, Duration::from_secs(20), &on);
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).trim(),
        dir.display().to_string()
    );
}

#[test]
fn switch_off_stops_the_command_and_its_children() {
    let (env, hide) = secrets();
    let flag = AtomicBool::new(true);
    let started = Instant::now();
    let still = || {
        if started.elapsed() > Duration::from_millis(300) {
            flag.store(false, Ordering::SeqCst);
        }
        flag.load(Ordering::SeqCst)
    };
    let ran = run(
        &shell("sleep 30 & sleep 30"),
        &env,
        &hide,
        Duration::from_secs(20),
        &still,
    );
    assert_eq!(ran.exit, STOPPED_RUN);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_deadline_stops_the_command() {
    let (env, hide) = secrets();
    let started = Instant::now();
    let ran = run(
        &shell("sleep 30"),
        &env,
        &hide,
        Duration::from_millis(200),
        &on,
    );
    assert_eq!(ran.exit, STOPPED_RUN);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_background_child_does_not_hold_the_run_open() {
    let (env, hide) = secrets();
    let started = Instant::now();
    let ran = run(
        &shell("sleep 30 & echo done"),
        &env,
        &hide,
        Duration::from_secs(20),
        &on,
    );
    assert_eq!(ran.exit, 0);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn long_output_is_cut_and_said_so() {
    let (env, hide) = secrets();
    let ran = run(
        &shell("head -c 400000 /dev/zero"),
        &env,
        &hide,
        Duration::from_secs(20),
        &on,
    );
    assert!(ran.cut);
    assert_eq!(ran.stdout.len(), MAX_OUTPUT);
}

#[test]
fn a_missing_program_is_127() {
    let (env, hide) = secrets();
    let request = Run {
        argv: vec![
            "/nonexistent/notchling-test-program".to_string(),
            "a".to_string(),
        ],
        cwd: None,
        env: BTreeMap::new(),
    };
    let ran = run(&request, &env, &hide, Duration::from_secs(20), &on);
    assert_eq!(ran.exit, 127);
}

#[test]
fn the_result_survives_the_wire() {
    let ran = Ran {
        exit: 7,
        stdout: vec![0, 159, 146, 150, b'a'],
        stderr: b"err".to_vec(),
        cut: true,
    };
    assert_eq!(Ran::from_json(&ran.to_json()), Some(ran));
}

#[test]
fn nothing_starts_once_the_switch_is_off() {
    let (env, hide) = secrets();
    let dir = std::env::temp_dir().join(format!("nl-exec-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("ran");
    let line = format!("touch {}", marker.display());
    let ran = run(&shell(&line), &env, &hide, Duration::from_secs(20), &|| {
        false
    });
    assert_eq!(ran.exit, STOPPED_RUN);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!marker.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_switch_off_as_the_command_ends_is_still_a_stop() {
    let (env, hide) = secrets();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let still = || calls.fetch_add(1, Ordering::SeqCst) == 0;
    let ran = run(
        &shell("echo \"$DEMO_TOKEN\""),
        &env,
        &hide,
        Duration::from_secs(20),
        &still,
    );
    assert_eq!(ran.exit, STOPPED_RUN);
}

#[test]
fn a_command_stopped_by_the_switch_after_it_printed_gives_nothing_back() {
    let (env, hide) = secrets();
    let dir = std::env::temp_dir().join(format!("nl-exec-printed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("printed");
    let line = format!("printf printed; touch {}; sleep 10", marker.display());
    let begun = Instant::now();
    let still = || !marker.exists();
    let ran = run(&shell(&line), &env, &hide, Duration::from_secs(20), &still);
    assert_eq!(ran.exit, STOPPED_RUN);
    assert!(
        ran.stdout.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&ran.stdout)
    );
    assert!(begun.elapsed() < Duration::from_secs(8));
    let _ = std::fs::remove_dir_all(&dir);
}

fn stopped_once_ready(tag: &str, line: &str) -> (PathBuf, Duration) {
    let (env, hide) = secrets();
    let dir = std::env::temp_dir().join(format!("nl-exec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ready = dir.join("ready");
    let still = || !ready.exists();
    let mut request = shell(line);
    request.cwd = Some(dir.clone());
    let limit = Duration::from_secs(60);
    let begun = Instant::now();
    let ran = run(&request, &env, &hide, limit, &still);
    assert_eq!(ran.exit, STOPPED_RUN);
    assert!(ready.exists(), "the command never got ready");
    (dir, begun.elapsed())
}

const TIDIES: &str =
    "trap 'sleep 0.3; touch tidied; exit 0' TERM; touch ready; while :; do sleep 0.1; done";

#[test]
fn a_stopped_command_may_end_what_it_started_first() {
    let (dir, _) = stopped_once_ready("tidy", TIDIES);
    assert!(dir.join("tidied").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_under_a_shell_that_ends_at_once_still_gets_its_time() {
    let line = format!("sh -c \"{TIDIES}\" & wait");
    let (dir, _) = stopped_once_ready("under", &line);
    assert!(dir.join("tidied").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_that_wont_end_is_killed_soon_after() {
    let line = "trap '' TERM; touch ready; while :; do sleep 0.1; done";
    let (dir, took) = stopped_once_ready("wont", line);
    assert!(took < Duration::from_secs(30), "{took:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
