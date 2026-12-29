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
