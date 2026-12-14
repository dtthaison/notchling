use std::fs::File;
use std::process::Child;
use std::time::{Duration, Instant};

const WATCH: &str = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done"#;
const SETTLE: Duration = Duration::from_secs(3);

pub(crate) struct Supervisor {
    child: Child,
}

impl Supervisor {
    #[cfg(unix)]
    pub(crate) fn start(seat: &File, leader: u32) -> Option<Supervisor> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let fd = seat.as_raw_fd();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", WATCH, "notchling-seat", &leader.to_string()])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // SAFETY: only fcntl runs between fork and exec, and it is async-signal-safe.
        unsafe {
            command.pre_exec(move || {
                let flags = libc::fcntl(fd, libc::F_GETFD);
                if flags < 0 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command.spawn().ok().map(|child| Supervisor { child })
    }

    #[cfg(not(unix))]
    pub(crate) fn start(_seat: &File, _leader: u32) -> Option<Supervisor> {
        None
    }

    pub(crate) fn settle(mut self) {
        let deadline = Instant::now() + SETTLE;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Ok(Some(_)) | Err(_) => return,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(all(test, unix))]
#[path = "seat_supervisor_tests.rs"]
mod tests;
