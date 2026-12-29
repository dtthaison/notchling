use super::list::find_rollout;
use notchling_platform::files::ensure_private_dir;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Missing,
    Symlink,
    Conflict,
    Io,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBack {
    Clean,
    Updated,
    Conflict,
    Deferred,
    Io,
}

#[derive(Clone, Debug)]
pub struct StagedSession {
    pub shared_file: PathBuf,
    pub lane_file: PathBuf,
    pub base_len: u64,
    pub base_hash: [u8; 32],
}

fn open_read_no_follow(path: &Path) -> Result<File, StageError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StageError::Missing
        } else {
            StageError::Io
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(StageError::Symlink);
    }
    if !meta.is_file() {
        return Err(StageError::Io);
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            StageError::Missing
        } else {
            StageError::Io
        }
    })
}

fn file_stamp(path: &Path) -> Result<(u64, [u8; 32]), StageError> {
    let mut file = open_read_no_follow(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| StageError::Io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok((total, digest))
}

fn check_no_symlink_components(base: &Path, rel: &Path) -> Result<(), StageError> {
    let mut cur = base.to_path_buf();
    for component in rel.components() {
        let Component::Normal(part) = component else {
            return Err(StageError::Io);
        };
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(StageError::Io),
        }
    }
    Ok(())
}

fn ensure_subdirs_no_follow(base: &Path, rel: &Path) -> Result<(), StageError> {
    let Some(parent) = rel.parent() else {
        return Ok(());
    };
    let mut cur = base.to_path_buf();
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Err(StageError::Io);
        };
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(StageError::Io),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ensure_private_dir(&cur).map_err(|_| StageError::Io)?;
            }
            Err(_) => return Err(StageError::Io),
        }
    }
    Ok(())
}

fn temp_beside(dst: &Path) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dst.with_file_name(format!(
        ".{name}.nl-{}-{seq}-{nanos}.tmp",
        std::process::id()
    ))
}

fn copy_to_temp(src: &Path, dst: &Path) -> Result<PathBuf, StageError> {
    let mut input = open_read_no_follow(src)?;
    let temp = temp_beside(dst);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut output = options.open(&temp).map_err(|_| StageError::Io)?;
    let result = (|| -> io::Result<()> {
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
        }
        output.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    Ok(temp)
}

fn copy_atomic_no_follow(src: &Path, dst: &Path) -> Result<(), StageError> {
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(StageError::Symlink);
        }
    }
    let temp = copy_to_temp(src, dst)?;
    if fs::rename(&temp, dst).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    Ok(())
}

fn prefix_matches(path: &Path, len: u64, hash: [u8; 32]) -> Result<bool, StageError> {
    let mut file = open_read_no_follow(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = file.read(&mut buf[..want]).map_err(|_| StageError::Io)?;
        if n == 0 {
            return Ok(false);
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(digest == hash)
}

fn copy_atomic_checked(
    src: &Path,
    dst: &Path,
    expected: (u64, [u8; 32]),
) -> Result<(), StageError> {
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(StageError::Symlink);
        }
    }
    let temp = copy_to_temp(src, dst)?;
    if file_stamp(dst).ok() != Some(expected) {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Conflict);
    }
    if fs::rename(&temp, dst).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(StageError::Io);
    }
    Ok(())
}

pub fn stage_session(
    shared_home: &Path,
    lane_home: &Path,
    session: &str,
) -> Result<StagedSession, StageError> {
    let shared_sessions = shared_home.join("sessions");
    let shared_file = find_rollout(&shared_sessions, session).ok_or(StageError::Missing)?;
    let rel = shared_file
        .strip_prefix(&shared_sessions)
        .map_err(|_| StageError::Io)?;
    check_no_symlink_components(&shared_sessions, rel)?;

    let lane_sessions = lane_home.join("sessions");
    match fs::symlink_metadata(&lane_sessions) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(StageError::Io),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ensure_private_dir(&lane_sessions).map_err(|_| StageError::Io)?;
        }
        Err(_) => return Err(StageError::Io),
    }
    check_no_symlink_components(&lane_sessions, rel)?;

    let (mut base_len, mut base_hash) = file_stamp(&shared_file)?;
    let lane_file = lane_sessions.join(rel);
    match fs::symlink_metadata(&lane_file) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(StageError::Symlink),
        Ok(meta) if meta.is_file() => {
            let lane = file_stamp(&lane_file)?;
            if lane != (base_len, base_hash) {
                if lane.0 > base_len && prefix_matches(&lane_file, base_len, base_hash)? {
                    copy_atomic_checked(&lane_file, &shared_file, (base_len, base_hash))?;
                    (base_len, base_hash) = lane;
                } else if base_len > lane.0 && prefix_matches(&shared_file, lane.0, lane.1)? {
                    copy_atomic_no_follow(&shared_file, &lane_file)?;
                } else {
                    return Err(StageError::Conflict);
                }
            }
        }
        Ok(_) => return Err(StageError::Io),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            ensure_subdirs_no_follow(&lane_sessions, rel)?;
            copy_atomic_no_follow(&shared_file, &lane_file)?;
        }
        Err(_) => return Err(StageError::Io),
    }

    Ok(StagedSession {
        shared_file,
        lane_file,
        base_len,
        base_hash,
    })
}

pub fn sync_back(staged: &StagedSession) -> SyncBack {
    let base = (staged.base_len, staged.base_hash);
    let lane = match file_stamp(&staged.lane_file) {
        Ok(stamp) => stamp,
        Err(StageError::Missing) => return SyncBack::Clean,
        Err(_) => return SyncBack::Io,
    };
    if lane == base {
        let _ = fs::remove_file(&staged.lane_file);
        return SyncBack::Clean;
    }
    let shared = match file_stamp(&staged.shared_file) {
        Ok(stamp) => stamp,
        Err(_) => return SyncBack::Conflict,
    };
    if shared == lane {
        let _ = fs::remove_file(&staged.lane_file);
        return SyncBack::Clean;
    }
    if shared.0 > lane.0 {
        return match prefix_matches(&staged.shared_file, lane.0, lane.1) {
            Ok(true) => {
                let _ = fs::remove_file(&staged.lane_file);
                SyncBack::Clean
            }
            Ok(false) => SyncBack::Conflict,
            Err(_) => SyncBack::Io,
        };
    }
    if lane.0 > shared.0 {
        match prefix_matches(&staged.lane_file, shared.0, shared.1) {
            Ok(true) => {}
            Ok(false) => return SyncBack::Conflict,
            Err(_) => return SyncBack::Io,
        }
        return match copy_atomic_checked(&staged.lane_file, &staged.shared_file, shared) {
            Ok(()) => {
                let _ = fs::remove_file(&staged.lane_file);
                SyncBack::Updated
            }
            Err(StageError::Conflict) => SyncBack::Conflict,
            Err(_) => SyncBack::Io,
        };
    }
    SyncBack::Conflict
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
