use super::plan::valid_session_id;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

const LOCKS: &str = "thread-writer-locks";

fn open(path: PathBuf) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    options.open(path)
}

pub struct WriterLock {
    file: File,
    left_with_child: bool,
}

impl Drop for WriterLock {
    fn drop(&mut self) {
        if !self.left_with_child {
            let _ = self.file.unlock();
        }
    }
}

impl WriterLock {
    #[cfg(unix)]
    pub fn as_raw_fd(&self) -> i32 {
        use std::os::fd::AsRawFd;
        self.file.as_raw_fd()
    }

    pub fn leave_with_child(mut self) {
        self.left_with_child = true;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockError {
    Taken,
    Io,
}

pub fn lock(codex_home: &Path, session: &str) -> Result<Option<WriterLock>, LockError> {
    if !valid_session_id(session) {
        return Ok(None);
    }
    let dir = codex_home.join(LOCKS);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => {}
        Ok(_) => return Err(LockError::Io),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(LockError::Io),
    }
    let path = dir.join(format!("{session}.lock"));
    let mut options = File::options();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|_| LockError::Io)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(WriterLock {
            file,
            left_with_child: false,
        })),
        Err(TryLockError::WouldBlock) => Err(LockError::Taken),
        Err(TryLockError::Error(_)) => Err(LockError::Io),
    }
}

pub fn locked(codex_home: &Path, session: &str) -> bool {
    if !valid_session_id(session) {
        return false;
    }
    let path = codex_home.join(LOCKS).join(format!("{session}.lock"));
    open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

pub fn locked_in_any<'a>(homes: impl IntoIterator<Item = &'a Path>, session: &str) -> bool {
    homes.into_iter().any(|home| locked(home, session))
}

pub fn left_behind(rollout: &Path, session: &str) -> bool {
    let Some(home) = rollout.ancestors().nth(5) else {
        return false;
    };
    home.join(LOCKS).is_dir() && !locked(home, session)
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;
