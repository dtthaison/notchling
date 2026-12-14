use super::*;
use std::fs::TryLockError;
use std::process::{Command, Stdio};

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!(
            "nl-seat-supervisor-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lock_file(dir: &std::path::Path) -> File {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("seat.lock"))
        .unwrap();
    file.try_lock().unwrap();
    file
}

fn free(dir: &std::path::Path) -> bool {
    let other = File::options()
        .read(true)
        .write(true)
        .open(dir.join("seat.lock"))
        .unwrap();
    match other.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(e)) => panic!("{e}"),
    }
}

fn wait_free(dir: &std::path::Path, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if free(dir) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn the_seat_stays_closed_while_the_run_lives_and_a_child_it_left_behind_never_holds_it() {
    let dir = Scratch::new("left");
    let seat = lock_file(dir.path());
    let mut leader = Command::new("/bin/sh")
        .args([
            "-c",
            "(n=0; while [ \"$n\" -lt 300 ]; do sleep 0.1; n=$((n + 1)); done) >/dev/null 2>&1 & \
             echo $! > left; while [ ! -e stop ]; do sleep 0.05; done",
        ])
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut supervisor = Supervisor::start(Path::new(SHELL), &seat).expect("the supervisor starts");
    assert!(supervisor.watch(leader.id()));
    drop(seat);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !free(dir.path()),
        "the supervisor holds the seat for the run"
    );
    std::fs::write(dir.path().join("stop"), b"").unwrap();
    let _ = leader.wait();
    let left: i32 = std::fs::read_to_string(dir.path().join("left"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let ended = wait_free(dir.path(), Duration::from_secs(10));
    // SAFETY: signal 0 only checks that the process exists.
    let still_running = unsafe { libc::kill(left, 0) } == 0;
    // SAFETY: the child the run left behind is ours to stop.
    unsafe { libc::kill(left, libc::SIGKILL) };
    supervisor.settle();
    assert!(
        still_running,
        "the child the run left behind was still running"
    );
    assert!(ended, "the seat came free when the run ended");
}

#[test]
fn settle_ends_a_supervisor_whose_run_is_already_gone() {
    let dir = Scratch::new("gone");
    let seat = lock_file(dir.path());
    let mut gone = Command::new("/bin/sleep")
        .arg("0")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let pid = gone.id();
    let _ = gone.wait();
    let mut supervisor = Supervisor::start(Path::new(SHELL), &seat).expect("the supervisor starts");
    assert!(supervisor.watch(pid));
    drop(seat);
    let started = Instant::now();
    supervisor.settle();
    assert!(started.elapsed() < SETTLE + Duration::from_secs(2));
    assert!(wait_free(dir.path(), Duration::from_secs(5)));
}

#[test]
fn a_supervisor_that_never_learns_its_run_ends_and_frees_the_seat() {
    let dir = Scratch::new("never");
    let seat = lock_file(dir.path());
    let supervisor = Supervisor::start(Path::new(SHELL), &seat).expect("the supervisor starts");
    drop(seat);
    let started = Instant::now();
    supervisor.settle();
    assert!(started.elapsed() < SETTLE + Duration::from_secs(2));
    assert!(wait_free(dir.path(), Duration::from_secs(5)));
}

#[test]
fn a_shell_that_cannot_start_is_an_error() {
    let dir = Scratch::new("noshell");
    let seat = lock_file(dir.path());
    assert!(Supervisor::start(&dir.path().join("no-shell"), &seat).is_err());
}
