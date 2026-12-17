use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteFail {
    Link,
    NotAFile,
    Io(String),
}

impl WriteFail {
    pub fn reason(&self) -> &'static str {
        match self {
            WriteFail::Link => "link",
            WriteFail::NotAFile => "not_a_file",
            WriteFail::Io(_) => "write_failed",
        }
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_name(name: &str) -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    let first = hasher.finish();
    hasher.write_u64(first);
    format!(".{name}.{first:016x}{:016x}.tmp", hasher.finish())
}

fn ok_part(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\0'])
}

#[cfg(unix)]
mod unix {
    use super::WriteFail;
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    pub fn c_str(bytes: &[u8]) -> Result<CString, WriteFail> {
        CString::new(bytes).map_err(|_| WriteFail::Io("the path has a NUL byte".to_string()))
    }

    pub fn last() -> WriteFail {
        WriteFail::Io(std::io::Error::last_os_error().to_string())
    }

    fn stat_of(at: &OwnedFd, name: &CString) -> Result<Option<libc::stat>, WriteFail> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let r = unsafe {
            libc::fstatat(
                at.as_raw_fd(),
                name.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if r == 0 {
            return Ok(Some(st));
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ENOENT) {
            Ok(None)
        } else {
            Err(WriteFail::Io(err.to_string()))
        }
    }

    fn kind(mode: libc::mode_t, want: libc::mode_t) -> Result<(), WriteFail> {
        match mode & libc::S_IFMT {
            m if m == want => Ok(()),
            libc::S_IFLNK => Err(WriteFail::Link),
            _ => Err(WriteFail::NotAFile),
        }
    }

    pub fn check_file(at: &OwnedFd, name: &CString) -> Result<(), WriteFail> {
        match stat_of(at, name)? {
            None => Ok(()),
            Some(st) => kind(st.st_mode, libc::S_IFREG),
        }
    }

    pub fn open_root(root: &std::path::Path) -> Result<OwnedFd, WriteFail> {
        use std::os::unix::ffi::OsStrExt;
        let top = c_str(root.as_os_str().as_bytes())?;
        let fd = unsafe {
            libc::open(
                top.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(last());
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    pub fn open_dir(at: &OwnedFd, name: &str) -> Result<OwnedFd, WriteFail> {
        let c = c_str(name.as_bytes())?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        for _ in 0..2 {
            let fd = unsafe { libc::openat(at.as_raw_fd(), c.as_ptr(), flags) };
            if fd >= 0 {
                return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::ENOENT) {
                return match stat_of(at, &c)? {
                    Some(st) => match kind(st.st_mode, libc::S_IFDIR) {
                        Ok(()) => Err(WriteFail::Io(err.to_string())),
                        Err(fail) => Err(fail),
                    },
                    None => Err(WriteFail::Io(err.to_string())),
                };
            }
            let made = unsafe { libc::mkdirat(at.as_raw_fd(), c.as_ptr(), 0o755) };
            if made < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                return Err(last());
            }
        }
        Err(WriteFail::Io(format!("{name} could not be opened")))
    }

    pub fn write_in(at: OwnedFd, name: &str, bytes: &[u8]) -> Result<(), WriteFail> {
        use std::io::Write;
        let file_name = c_str(name.as_bytes())?;
        check_file(&at, &file_name)?;
        let tmp = c_str(super::temp_name(name).as_bytes())?;
        let flags =
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let mode: libc::c_uint = 0o644;
        let raw = unsafe { libc::openat(at.as_raw_fd(), tmp.as_ptr(), flags, mode) };
        if raw < 0 {
            return Err(last());
        }
        let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        let result = written
            .map_err(|e| WriteFail::Io(e.to_string()))
            .and_then(|()| check_file(&at, &file_name))
            .and_then(|()| {
                let r = unsafe {
                    libc::renameat(
                        at.as_raw_fd(),
                        tmp.as_ptr(),
                        at.as_raw_fd(),
                        file_name.as_ptr(),
                    )
                };
                if r < 0 {
                    Err(last())
                } else {
                    Ok(())
                }
            });
        if result.is_err() {
            unsafe { libc::unlinkat(at.as_raw_fd(), tmp.as_ptr(), 0) };
            return result;
        }
        let _ = std::fs::File::from(at).sync_all();
        Ok(())
    }
}

#[cfg(unix)]
pub fn write_under(root: &Path, dirs: &[&str], name: &str, bytes: &[u8]) -> Result<(), WriteFail> {
    if !dirs.iter().all(|d| ok_part(d)) || !ok_part(name) {
        return Err(WriteFail::Io(
            "the path is not a plain relative path".to_string(),
        ));
    }
    let mut at = unix::open_root(root)?;
    for dir in dirs {
        at = unix::open_dir(&at, dir)?;
    }
    unix::write_in(at, name, bytes)
}

#[cfg(not(unix))]
pub fn write_under(root: &Path, dirs: &[&str], name: &str, bytes: &[u8]) -> Result<(), WriteFail> {
    use std::io::Write;
    if !dirs.iter().all(|d| ok_part(d)) || !ok_part(name) {
        return Err(WriteFail::Io(
            "the path is not a plain relative path".to_string(),
        ));
    }
    let io = |e: std::io::Error| WriteFail::Io(e.to_string());
    let mut dir = root.to_path_buf();
    for part in dirs {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_symlink() => return Err(WriteFail::Link),
            Ok(m) if !m.is_dir() => return Err(WriteFail::NotAFile),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&dir).map_err(io)?
            }
            Err(e) => return Err(io(e)),
        }
    }
    let path = dir.join(name);
    let check = || match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => Err(WriteFail::Link),
        Ok(m) if !m.is_file() => Err(WriteFail::NotAFile),
        _ => Ok(()),
    };
    check()?;
    let tmp = dir.join(temp_name(name));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(io)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written
        .map_err(io)
        .and_then(|()| check())
        .and_then(|()| std::fs::rename(&tmp, &path).map_err(io));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
