use crate::HostError;
use notchling_platform::ours::Ours;
use notchling_platform::waiting::{For, Socket};
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileId {
    device: u64,
    inode: u64,
}

impl FileId {
    fn at(path: &Path) -> Option<FileId> {
        let found = path.symlink_metadata().ok()?;
        Some(FileId {
            device: found.dev(),
            inode: found.ino(),
        })
    }

    fn remove_from(self, path: &Path) {
        if FileId::at(path) == Some(self) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn nobody_answers(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ConnectionRefused | ErrorKind::NotFound
    )
}

pub(crate) fn make_way(path: &Path) -> Result<(), HostError> {
    let Some(file) = FileId::at(path) else {
        return Ok(());
    };
    let no_socket = path
        .metadata()
        .is_ok_and(|found| !found.file_type().is_socket());
    match UnixStream::connect(path) {
        Ok(_) => Err(HostError::AlreadyRunning),
        Err(error) if no_socket || nobody_answers(&error) => {
            file.remove_from(path);
            Ok(())
        }
        Err(error) => Err(HostError::socket(&error)),
    }
}

pub(crate) struct Bound {
    listener: Ours<UnixListener>,
    file: Option<FileId>,
}

impl Bound {
    pub(crate) fn new(listener: UnixListener, path: &Path) -> Bound {
        Bound {
            listener: Ours::new(listener),
            file: FileId::at(path),
        }
    }

    pub(crate) fn is_ours(&self) -> bool {
        self.listener.is_ours()
    }

    pub(crate) fn accept(&self) -> io::Result<UnixStream> {
        if !self.is_ours() {
            return Err(io::Error::from_raw_os_error(libc::ENOTSOCK));
        }
        self.listener.accept().map(|(stream, _)| stream)
    }

    pub(crate) fn remove_from(&self, path: &Path) {
        if let Some(file) = self.file.filter(|_| self.is_ours()) {
            file.remove_from(path);
        }
    }
}

impl Socket for Bound {
    fn number(&self) -> Option<i32> {
        self.listener.number()
    }

    fn far_end(&self) -> Option<SocketAddr> {
        self.listener.far_end()
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.listener.set_nonblocking(on)
    }

    fn set_timeout(&self, what: For, within: Duration) -> io::Result<()> {
        self.listener.set_timeout(what, within)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_platform::ours::is_lost;
    use std::os::fd::{AsRawFd, FromRawFd};

    #[test]
    fn a_listener_whose_number_went_to_another_accepts_nothing_and_claims_no_file() {
        let at = |name: &str| {
            let name = format!("nl-bound-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_file(&path);
            path
        };
        let (path, others) = (at("a"), at("b"));
        let bound = Bound::new(UnixListener::bind(&path).unwrap(), &path);
        let other = UnixListener::bind(&others).unwrap();
        let _client = UnixStream::connect(&others).unwrap();
        let number = bound.number().unwrap();
        assert_eq!(unsafe { libc::dup2(other.as_raw_fd(), number) }, number);
        assert!(is_lost(&bound.accept().unwrap_err()));
        bound.remove_from(&path);
        let left = path.symlink_metadata().is_ok();
        drop(bound);
        let kept = unsafe { UnixListener::from_raw_fd(number) };
        kept.set_nonblocking(true).unwrap();
        kept.accept().expect("the client is still in its queue");
        for path in [&path, &others] {
            let _ = std::fs::remove_file(path);
        }
        assert!(left, "a newer host may have the same inode");
    }

    #[test]
    fn only_a_refusal_or_a_path_with_nothing_there_says_nobody_answers() {
        let says = |code: i32| nobody_answers(&io::Error::from_raw_os_error(code));
        assert!(says(libc::ECONNREFUSED) && says(libc::ENOENT));
        for code in [
            libc::EMFILE,
            libc::ENFILE,
            libc::EACCES,
            libc::EAGAIN,
            libc::EINTR,
            libc::ETIMEDOUT,
        ] {
            assert!(!says(code), "error {code}");
        }
    }
}
