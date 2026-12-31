#![cfg(target_os = "macos")]

use notchling_local_api::{descriptors, Client, ClientKind, ConnectOptions, Limits};
use notchling_notchlingd::daemon::{run, DaemonError, DaemonOptions};
use notchling_notchlingd::layout::Layout;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TRIES: usize = 40;
const CHILD: &str = "NL_SERVES_NOBODY_CHILD";
const TEST: &str = "serves_nobody::a_daemon_that_serves_nobody_ends_itself_and_the_next_one_serves";

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ahead() -> OwnedFd {
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    assert!(fd >= 0);
    unsafe { OwnedFd::from_raw_fd(fd) }
}

fn dial(fd: &OwnedFd, socket: &Path) -> bool {
    let mut to: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    to.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (at, from) in to.sun_path.iter_mut().zip(socket.as_os_str().as_bytes()) {
        *at = *from as libc::c_char;
    }
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    unsafe { libc::connect(fd.as_raw_fd(), std::ptr::addr_of!(to).cast(), size) == 0 }
}

fn client(socket: &Path) -> Option<Client> {
    let options = ConnectOptions {
        check_server: false,
        timeout: Duration::from_secs(5),
    };
    Client::connect_with(socket, ClientKind::Cli, "0.1.0", &options).ok()
}

fn served_within(socket: &Path, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if client(socket).is_some_and(|mut c| c.status().is_ok()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn in_its_own_process() {
    let out = Command::new("/usr/bin/perl")
        .args(["-e", "alarm shift; exec @ARGV", "90"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_daemon_that_serves_nobody_ends_itself_and_the_next_one_serves() {
    if std::env::var_os(CHILD).is_none() {
        return in_its_own_process();
    }
    let root = Root(
        notchling_platform::files::short_temp().join(format!("nl-nobody-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(root.0.join("s")).unwrap();
    let socket = root.0.join("s/notchlingd.sock");
    let layout = Layout::resolve(Some(&socket), Some(root.0.as_os_str()), || None).unwrap();
    let (ended, end) = mpsc::channel();
    let daemon = {
        let layout = layout.clone();
        move || {
            let options = DaemonOptions {
                limits: Limits {
                    serves_nobody_after: Duration::from_secs(1),
                    ..Limits::default()
                },
                ..DaemonOptions::default()
            };
            let _ = ended.send(run(layout, options, &|| false));
        }
    };
    let first = std::thread::spawn(daemon.clone());
    assert!(served_within(&socket, Duration::from_secs(20)));
    let mut held = client(&socket).unwrap();
    assert!(held.status().is_ok());

    let sockets: Vec<OwnedFd> = (0..TRIES).map(|_| ahead()).collect();
    let before = descriptors::soft_limit().unwrap();
    assert!(descriptors::set_soft_limit(3));
    let mut result = None;
    for fd in &sockets {
        if !dial(fd, &socket) {
            break;
        }
        if let Ok(got) = end.recv_timeout(Duration::from_millis(200)) {
            result = Some(got);
            break;
        }
    }
    let result = result.or_else(|| end.recv_timeout(Duration::from_secs(20)).ok());
    assert!(descriptors::set_soft_limit(before));
    assert!(
        matches!(result, Some(Err(DaemonError::ServedNobody))),
        "{result:?}"
    );
    first.join().unwrap();
    assert!(!socket.exists(), "a client sees that no daemon runs");

    std::thread::spawn(daemon);
    assert!(served_within(&socket, Duration::from_secs(20)));
}
