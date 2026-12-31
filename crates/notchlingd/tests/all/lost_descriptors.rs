#![cfg(target_os = "macos")]

use notchling_local_api::{Client, ClientKind, ConnectOptions};
use notchling_notchlingd::daemon::{run, DaemonError, DaemonOptions};
use notchling_notchlingd::layout::Layout;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHILD: &str = "NL_LOST_DESCRIPTORS_CHILD";
const TEST: &str =
    "lost_descriptors::a_daemon_that_loses_its_connections_ends_itself_three_times_at_most";
pub const LONG: Duration = Duration::from_secs(20);

pub struct Root(pub PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn in_its_own_process() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.is_some_and(|s| s.success()), "{status:?}");
}

fn accepted_at(fd: i32, socket: &Path) -> bool {
    let mut own: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let got = unsafe { libc::getsockname(fd, std::ptr::addr_of_mut!(own).cast(), &mut len) };
    let path = own.sun_path.iter().take_while(|c| **c != 0);
    let want = socket.as_os_str().as_bytes().iter().copied();
    if got != 0 || !path.map(|c| c.to_ne_bytes()[0]).eq(want) {
        return false;
    }
    let mut peer: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    unsafe { libc::getpeername(fd, std::ptr::addr_of_mut!(peer).cast(), &mut len) == 0 }
}

fn close_all_accepted(socket: &Path) {
    for fd in 3..512 {
        if accepted_at(fd, socket) {
            unsafe { libc::close(fd) };
        }
    }
}

fn client(socket: &Path) -> Option<Client> {
    let options = ConnectOptions {
        check_server: false,
        timeout: Duration::from_secs(2),
    };
    Client::connect_with(socket, ClientKind::Cli, "0.1.0", &options).ok()
}

pub fn answered(socket: &Path) -> bool {
    client(socket).is_some_and(|mut c| c.status().is_ok())
}

pub fn within(wait: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn a_daemon_that_loses_its_connections_ends_itself_three_times_at_most() {
    if std::env::var_os(CHILD).is_none() {
        return in_its_own_process();
    }
    let name = format!("nl-lost-{}", std::process::id());
    let root = Root(std::env::temp_dir().join(name));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(root.0.join("s")).unwrap();
    let socket = root.0.join("s/notchlingd.sock");
    let layout = Layout::resolve(Some(&socket), Some(root.0.as_os_str()), || None).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (ended, end) = mpsc::channel();
    let start = || {
        let (layout, ended, stop) = (layout.clone(), ended.clone(), stop.clone());
        std::thread::spawn(move || {
            let asked = move || stop.load(Ordering::SeqCst);
            let _ = ended.send(run(layout, DaemonOptions::default(), &asked));
        })
    };

    for turn in 1..=3 {
        let daemon = start();
        assert!(within(LONG, || answered(&socket)), "daemon {turn} serves");
        let harmed = Instant::now();
        let mut result = None;
        while result.is_none() && harmed.elapsed() < LONG {
            let greeted = client(&socket);
            close_all_accepted(&socket);
            result = end.recv_timeout(Duration::from_millis(100)).ok();
            drop(greeted);
        }
        assert!(
            matches!(result, Some(Err(DaemonError::ServedNobody))),
            "{turn}: {result:?}"
        );
        assert!(harmed.elapsed() < Duration::from_secs(10), "within seconds");
        daemon.join().unwrap();
        assert!(!socket.exists(), "a client sees that no daemon runs");
    }

    let fourth = start();
    assert!(within(LONG, || answered(&socket)));
    for _ in 0..6 {
        let greeted = client(&socket);
        close_all_accepted(&socket);
        assert!(end.recv_timeout(Duration::from_millis(200)).is_err());
        drop(greeted);
    }
    assert!(within(LONG, || answered(&socket)), "it goes on serving");
    stop.store(true, Ordering::SeqCst);
    assert!(end.recv_timeout(LONG).unwrap().is_ok());
    fourth.join().unwrap();
}
