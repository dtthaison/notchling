use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const START_TRIES_FOR: Duration = Duration::from_secs(1);
const START_TRIES_EVERY: Duration = Duration::from_millis(20);

pub fn lock_path_for(socket: &Path) -> PathBuf {
    socket.with_extension("lock")
}

#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    #[cfg(unix)]
    pub fn try_acquire(path: &Path) -> io::Result<Option<InstanceLock>> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        // SAFETY: the descriptor is open for the duration of the call.
        let got = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if got != 0 {
            let e = io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(code) if code == libc::EWOULDBLOCK => Ok(None),
                _ => Err(e),
            };
        }
        Ok(Some(InstanceLock {
            _file: file,
            path: path.to_path_buf(),
        }))
    }

    #[cfg(not(unix))]
    pub fn try_acquire(_path: &Path) -> io::Result<Option<InstanceLock>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the daemon lock on this system",
        ))
    }

    pub fn acquire_to_start(path: &Path) -> io::Result<Option<InstanceLock>> {
        let deadline = Instant::now() + START_TRIES_FOR;
        InstanceLock::acquire_while(path, || {
            let again = Instant::now() < deadline;
            if again {
                std::thread::sleep(START_TRIES_EVERY);
            }
            again
        })
    }

    fn acquire_while(
        path: &Path,
        mut again: impl FnMut() -> bool,
    ) -> io::Result<Option<InstanceLock>> {
        loop {
            let got = InstanceLock::try_acquire(path)?;
            if got.is_some() || !again() {
                return Ok(got);
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn the_lock_sits_beside_the_socket() {
        assert_eq!(
            lock_path_for(Path::new("/d/notchlingd.sock")),
            PathBuf::from("/d/notchlingd.lock")
        );
    }

    #[test]
    fn a_second_holder_is_refused_until_the_first_lets_go() {
        let dir = TempDir::new("lock");
        let path = dir.path().join("notchlingd.lock");
        let first = InstanceLock::try_acquire(&path).unwrap().unwrap();
        assert!(InstanceLock::try_acquire(&path).unwrap().is_none());
        drop(first);
        assert!(InstanceLock::try_acquire(&path).unwrap().is_some());
    }

    #[test]
    fn a_start_gets_a_lock_that_is_let_go_while_it_waits() {
        let dir = TempDir::new("lock-start");
        let path = dir.path().join("notchlingd.lock");
        let mut holder = InstanceLock::try_acquire(&path).unwrap();
        let mut tries = 0;
        let got = InstanceLock::acquire_while(&path, || {
            tries += 1;
            if tries == 2 {
                drop(holder.take());
            }
            tries < 10
        });
        assert!(got.unwrap().is_some());
        assert_eq!(tries, 2);
    }

    #[test]
    fn a_leftover_lock_file_does_not_block() {
        let dir = TempDir::new("lock-stale");
        let path = dir.path().join("notchlingd.lock");
        std::fs::write(&path, b"").unwrap();
        assert!(InstanceLock::try_acquire(&path).unwrap().is_some());
    }

    #[test]
    fn the_lock_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("lock-mode");
        let path = dir.path().join("notchlingd.lock");
        let _lock = InstanceLock::try_acquire(&path).unwrap().unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
