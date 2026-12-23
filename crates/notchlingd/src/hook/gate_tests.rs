use crate::hook_gate::{decide, run_in, GateOptions};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-hk-gate-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sessions")).ok();
    dir
}

fn options(socket: &Path, claude_dir: &Path, wait_ms: u64) -> GateOptions {
    GateOptions {
        socket: socket.to_path_buf(),
        claude_dir: claude_dir.to_path_buf(),
        config_dir: None,
        ancestors: Vec::new(),
        wait: Duration::from_millis(wait_ms),
        slack: Duration::from_millis(300),
        connect_timeout: Duration::from_millis(300),
        check_server: true,
        read_only: false,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hook")
        .join(name);
    std::fs::read(path).unwrap_or_default()
}

fn stop_event() -> Vec<u8> {
    fixture("stop.json")
}

#[test]
fn the_fixtures_are_stop_events() {
    let first: serde_json::Value = serde_json::from_slice(&stop_event()).unwrap_or_default();
    assert!(crate::hook_gate::is_stop(&first));
    assert_eq!(first["stop_hook_active"], false);
    let again: serde_json::Value =
        serde_json::from_slice(&fixture("stop-after-block.json")).unwrap_or_default();
    assert!(crate::hook_gate::is_stop(&again));
    assert_eq!(again["stop_hook_active"], true);
}

#[test]
fn a_stop_after_a_block_passes_with_no_daemon() {
    let dir = scratch("again");
    let opts = options(&dir.join("missing.sock"), &dir, 10_000);
    assert_eq!(decide(&fixture("stop-after-block.json"), &opts), None);
}

#[cfg(unix)]
#[test]
fn a_stop_after_a_block_still_asks_the_daemon() {
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let dir = scratch("again-asks");
    let socket = dir.join("again.sock");
    let Ok(listener) = UnixListener::bind(&socket) else {
        return;
    };
    let accepted = Arc::new(AtomicBool::new(false));
    let seen = accepted.clone();
    let daemon = std::thread::spawn(move || {
        let held = listener.accept();
        seen.store(true, Ordering::SeqCst);
        drop(held);
    });
    let opts = options(&socket, &dir, 300);
    assert_eq!(decide(&fixture("stop-after-block.json"), &opts), None);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !accepted.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let asked = accepted.load(Ordering::SeqCst);
    if !asked {
        let _ = UnixStream::connect(&socket);
    }
    let _ = daemon.join();
    assert!(asked);
}

#[cfg(unix)]
#[test]
fn a_read_only_delegated_job_never_asks_the_daemon() {
    use std::os::unix::net::UnixListener;
    let dir = scratch("read-only");
    let socket = dir.join("read-only.sock");
    let Ok(listener) = UnixListener::bind(&socket) else {
        return;
    };
    let mut opts = options(&socket, &dir, 300);
    opts.read_only = true;
    assert_eq!(decide(&stop_event(), &opts), None);
    let _ = listener.set_nonblocking(true);
    assert!(listener.accept().is_err());
}

#[cfg(unix)]
#[test]
fn a_claude_p_job_on_another_account_never_asks_the_daemon() {
    use std::os::unix::net::UnixListener;
    let dir = scratch("lane-job");
    let socket = dir.join("lane-job.sock");
    let Ok(listener) = UnixListener::bind(&socket) else {
        return;
    };
    let lane = dir.join("lane");
    std::fs::create_dir_all(lane.join("sessions")).unwrap();
    std::fs::write(
        lane.join("sessions/5151.json"),
        json!({"pid": 5151, "entrypoint": "sdk-cli"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("sessions/4242.json"),
        json!({"pid": 4242, "entrypoint": "cli"}).to_string(),
    )
    .unwrap();
    let mut opts = options(&socket, &dir, 300);
    opts.config_dir = Some(lane);
    opts.ancestors = vec![5151, 4242];
    assert_eq!(decide(&stop_event(), &opts), None);
    let _ = listener.set_nonblocking(true);
    assert!(listener.accept().is_err());
}

#[test]
fn an_absolute_config_folder_is_looked_in_before_the_main_one() {
    use crate::hook::{config_dir, headless, session_dirs};
    assert_eq!(config_dir(None), None);
    assert_eq!(config_dir(Some("lane".into())), None);
    let dir = scratch("order");
    let lane = dir.join("lane");
    assert_eq!(config_dir(Some(lane.clone().into())), Some(lane.clone()));
    std::fs::create_dir_all(lane.join("sessions")).unwrap();
    for (home, entrypoint) in [(&lane, "cli"), (&dir, "sdk-cli")] {
        let file = json!({"pid": 5151, "entrypoint": entrypoint}).to_string();
        std::fs::write(home.join("sessions/5151.json"), file).unwrap();
    }
    assert!(!headless(&session_dirs(&dir, Some(&lane)), &[5151]));
    assert!(headless(&session_dirs(&dir, None), &[5151]));
}

#[test]
fn only_the_delegates_read_only_mark_skips_the_gate() {
    use crate::hook_gate::read_only_job;
    assert!(read_only_job(Some("1")));
    assert!(!read_only_job(Some("")));
    assert!(!read_only_job(Some("0")));
    assert!(!read_only_job(None));
}

#[test]
fn passes_at_once_with_no_daemon() {
    let dir = scratch("none");
    let started = Instant::now();
    let out = decide(
        &stop_event(),
        &options(&dir.join("missing.sock"), &dir, 10_000),
    );
    assert_eq!(out, None);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn passes_on_bad_input_or_another_event() {
    let dir = scratch("other");
    let opts = options(&dir.join("missing.sock"), &dir, 10_000);
    assert_eq!(decide(b"not json", &opts), None);
    let other = serde_json::to_vec(&json!({"hook_event_name": "PreToolUse"})).unwrap_or_default();
    assert_eq!(decide(&other, &opts), None);
}

#[test]
fn prints_nothing_when_stdin_cannot_be_read() {
    let dir = scratch("read");
    let opts = options(&dir.join("missing.sock"), &dir, 10_000);
    let mut printed = false;
    let code = run_in(&opts, |_| None, |_, _| printed = true);
    assert_eq!(code, 0);
    assert!(!printed);
}

#[cfg(unix)]
#[test]
fn a_daemon_that_accepts_and_never_answers_lets_the_hook_pass_by_its_deadline() {
    use std::os::unix::net::UnixListener;
    let dir = scratch("mute");
    let socket = dir.join("mute.sock");
    let Ok(listener) = UnixListener::bind(&socket) else {
        return;
    };
    let mute = std::thread::spawn(move || {
        let held = listener.accept();
        std::thread::sleep(Duration::from_secs(4));
        drop(held);
    });
    let opts = options(&socket, &dir, 300);
    let started = Instant::now();
    let mut printed = false;
    let code = run_in(&opts, |_| Some(stop_event()), |_, _| printed = true);
    assert_eq!(code, 0);
    assert!(!printed);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    let _ = mute.join();
}
