use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::{Child, ChildStdin};
use std::time::{Duration, Instant};

const WATCH: &str =
    r#"read -r leader || exit 0; while kill -0 "$leader" 2>/dev/null; do sleep 0.2; done"#;
const SETTLE: Duration = Duration::from_secs(3);

pub(crate) const SHELL: &str = "/bin/sh";

pub(crate) struct Supervisor {
    child: Child,
    leader: Option<ChildStdin>,
}

impl Supervisor {
    #[cfg(unix)]
    pub(crate) fn start(shell: &Path, seat: &File) -> std::io::Result<Supervisor> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let fd = seat.as_raw_fd();
        let mut command = Command::new(shell);
        command
            .args(["-c", WATCH, "notchling-seat"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir("/")
            .stdin(Stdio::piped())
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
        let mut child = command.spawn()?;
        let leader = child.stdin.take();
        Ok(Supervisor { child, leader })
    }

    #[cfg(not(unix))]
    pub(crate) fn start(_shell: &Path, _seat: &File) -> std::io::Result<Supervisor> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(crate) fn watch(&mut self, leader: u32) -> bool {
        let Some(mut pipe) = self.leader.take() else {
            return false;
        };
        pipe.write_all(format!("{leader}\n").as_bytes()).is_ok()
    }

    pub(crate) fn settle(mut self) {
        drop(self.leader.take());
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
