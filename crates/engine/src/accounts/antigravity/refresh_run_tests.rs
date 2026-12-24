use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn script(tag: &str, body: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("nl-run-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("agy");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    (dir, path)
}

fn job(dir: &Path, program: PathBuf, limit: Duration) -> AgyJob {
    AgyJob {
        program,
        args: vec!["one".to_string()],
        env: vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("ONLY".to_string(), "this".to_string()),
        ],
        cwd: dir.to_path_buf(),
        limit,
    }
}

#[test]
fn output_and_exit_are_collected() {
    let (dir, path) = script("ok", "echo \"out $1 $ONLY\"; echo err >&2; exit 3");
    let out = SystemAgy.run(
        &job(&dir, path, Duration::from_secs(60)),
        &AtomicBool::new(false),
    );
    assert_eq!(out.exit, Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "out one this\n");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "err\n");
    assert!(!out.timed_out && !out.cancelled && !out.over_cap && !out.not_started);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_environment_is_cleared() {
    let (dir, path) = script("env", "echo \"[$HOME][$USER]\"");
    let out = SystemAgy.run(
        &job(&dir, path, Duration::from_secs(20)),
        &AtomicBool::new(false),
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "[][]\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_program_is_not_started() {
    let dir = std::env::temp_dir();
    let out = SystemAgy.run(
        &job(
            &dir,
            PathBuf::from("/nonexistent/agy"),
            Duration::from_secs(5),
        ),
        &AtomicBool::new(false),
    );
    assert!(out.not_started);
}

#[test]
fn the_deadline_kills_the_child_and_what_it_forked() {
    let (dir, path) = script("timeout", "sleep 90 &\necho $! > child.pid\nsleep 90");
    let forked = || -> Option<i32> {
        let written = fs::read_to_string(dir.join("child.pid")).ok()?;
        written.trim().parse().ok()
    };
    for limit in [3, 15, 60].map(Duration::from_secs) {
        let started = Instant::now();
        let out = SystemAgy.run(&job(&dir, path.clone(), limit), &AtomicBool::new(false));
        assert!(out.timed_out);
        assert!(started.elapsed() < limit + Duration::from_secs(10));
        if forked().is_some() {
            break;
        }
    }
    let pid = forked().expect("the script started within a minute");
    let mut gone = false;
    for _ in 0..80 {
        if unsafe { libc::kill(pid, 0) } != 0 {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone, "the forked sleep was killed with its group");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancel_stops_the_run() {
    let (dir, path) = script("cancel", "sleep 30");
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let runner =
        std::thread::spawn(move || SystemAgy.run(&job(&dir, path, Duration::from_secs(20)), &flag));
    std::thread::sleep(Duration::from_millis(150));
    cancel.store(true, Ordering::SeqCst);
    let out = runner.join().unwrap();
    assert!(out.cancelled && !out.timed_out);
}

#[test]
fn output_over_the_cap_is_flagged_and_kept_short() {
    let (dir, path) = script("cap", "head -c 1200000 /dev/zero | tr '\\0' 'x'");
    let out = SystemAgy.run(
        &job(&dir, path, Duration::from_secs(10)),
        &AtomicBool::new(false),
    );
    assert!(out.over_cap);
    assert_eq!(out.stdout.len(), CAP);
    assert_eq!(out.exit, Some(0));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn processes_left_in_the_group_are_killed_when_the_leader_exits() {
    let (dir, path) = script(
        "straggler",
        "sleep 60 >/dev/null 2>&1 &\necho $! > straggler.pid\nexit 0",
    );
    let out = SystemAgy.run(
        &job(&dir, path, Duration::from_secs(10)),
        &AtomicBool::new(false),
    );
    assert_eq!(out.exit, Some(0));
    let pid: i32 = fs::read_to_string(dir.join("straggler.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut alive = true;
    while alive && Instant::now() < deadline {
        alive = unsafe { libc::kill(pid, 0) } == 0;
        if alive {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(!alive);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn finished_is_false_while_running_and_true_after_exit() {
    let mut running = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    assert_eq!(finished(running.id() as i32), Some(false));
    running.kill().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while finished(running.id() as i32) != Some(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(finished(running.id() as i32), Some(true));
    let _ = running.wait();
}
