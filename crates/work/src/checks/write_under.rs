use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteFail {
    Link,
    NotAFile,
    Exists,
    Io(String),
    Unsupported,
}

impl WriteFail {
    pub fn reason(&self) -> &'static str {
        match self {
            WriteFail::Link => "link",
            WriteFail::NotAFile => "not_a_file",
            WriteFail::Exists => "file_exists",
            WriteFail::Io(_) => "write_failed",
            WriteFail::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveFail {
    Changed,
    Aside(String),
    Write(WriteFail),
}

impl From<WriteFail> for RemoveFail {
    fn from(fail: WriteFail) -> RemoveFail {
        RemoveFail::Write(fail)
    }
}

pub const SUPPORTED: bool = cfg!(unix);

const ASIDE: &str = ".aside";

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

pub fn aside_name(name: &str) -> String {
    let temp = temp_name(name);
    format!("{}{ASIDE}", temp.strip_suffix(".tmp").unwrap_or(&temp))
}

fn is_aside(file: &str, name: &str) -> bool {
    let rest = file.strip_prefix('.').and_then(|f| f.strip_prefix(name));
    let id = rest.and_then(|r| r.strip_prefix('.')?.strip_suffix(ASIDE));
    id.is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn asides_under(root: &Path, dir: &str, name: &str) -> Vec<String> {
    let at = root.join(dir);
    if !std::fs::symlink_metadata(&at).is_ok_and(|held| held.is_dir()) {
        return Vec::new();
    }
    let entries = std::fs::read_dir(&at).into_iter().flatten().flatten();
    let mut found: Vec<(SystemTime, String)> = entries
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let held = entry.metadata().ok().filter(|held| held.is_file())?;
            is_aside(&file, name).then(|| (held.modified().unwrap_or(UNIX_EPOCH), file))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, file)| file).collect()
}

#[cfg(unix)]
fn ok_part(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\0'])
}

#[cfg(unix)]
mod unix {
    use super::{RemoveFail, WriteFail};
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

    pub fn write_new_in(at: OwnedFd, name: &str, bytes: &[u8]) -> Result<(), WriteFail> {
        use std::io::Write;
        let file_name = c_str(name.as_bytes())?;
        if let Some(st) = stat_of(&at, &file_name)? {
            return match kind(st.st_mode, libc::S_IFREG) {
                Ok(()) => Err(WriteFail::Exists),
                Err(fail) => Err(fail),
            };
        }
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
        let linked = written
            .map_err(|e| WriteFail::Io(e.to_string()))
            .and_then(|()| {
                let r = unsafe {
                    libc::linkat(
                        at.as_raw_fd(),
                        tmp.as_ptr(),
                        at.as_raw_fd(),
                        file_name.as_ptr(),
                        0,
                    )
                };
                if r < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() == Some(libc::EEXIST) {
                        return match stat_of(&at, &file_name)? {
                            Some(st) => match kind(st.st_mode, libc::S_IFREG) {
                                Ok(()) => Err(WriteFail::Exists),
                                Err(fail) => Err(fail),
                            },
                            None => Err(WriteFail::Exists),
                        };
                    }
                    Err(WriteFail::Io(err.to_string()))
                } else {
                    Ok(())
                }
            });
        unsafe { libc::unlinkat(at.as_raw_fd(), tmp.as_ptr(), 0) };
        linked?;
        let _ = std::fs::File::from(at).sync_all();
        Ok(())
    }

    fn unlink(at: &OwnedFd, name: &CString) -> Result<(), WriteFail> {
        match unsafe { libc::unlinkat(at.as_raw_fd(), name.as_ptr(), 0) } {
            0 => Ok(()),
            _ => Err(last()),
        }
    }

    fn read_in(at: &OwnedFd, name: &CString) -> Option<Vec<u8>> {
        use std::io::Read;
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
        let raw = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), flags) };
        if raw < 0 {
            return None;
        }
        let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        let mut bytes = Vec::new();
        let plain = file.metadata().is_ok_and(|held| held.is_file());
        (plain && file.read_to_end(&mut bytes).is_ok()).then_some(bytes)
    }

    fn put_back(at: &OwnedFd, aside: &CString, name: &CString) -> Result<(), WriteFail> {
        let fd = at.as_raw_fd();
        if unsafe { libc::linkat(fd, aside.as_ptr(), fd, name.as_ptr(), 0) } < 0 {
            let err = std::io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(libc::EEXIST) => WriteFail::Exists,
                _ => WriteFail::Io(err.to_string()),
            });
        }
        let _ = unlink(at, aside);
        Ok(())
    }

    pub fn put_back_in(at: &OwnedFd, aside: &str, name: &str) -> Result<(), WriteFail> {
        let (aside, name) = (c_str(aside.as_bytes())?, c_str(name.as_bytes())?);
        check_file(at, &aside)?;
        put_back(at, &aside, &name)
    }

    pub fn remove_in(
        at: &OwnedFd,
        name: &str,
        ours: &dyn Fn(&[u8]) -> bool,
    ) -> Result<(), RemoveFail> {
        let aside = super::aside_name(name);
        let (name, tmp) = (c_str(name.as_bytes())?, c_str(aside.as_bytes())?);
        check_file(at, &name)?;
        let fd = at.as_raw_fd();
        if unsafe { libc::renameat(fd, name.as_ptr(), fd, tmp.as_ptr()) } < 0 {
            return Err(last().into());
        }
        let fail = match read_in(at, &tmp).is_some_and(|bytes| ours(&bytes)) {
            true => match unlink(at, &tmp) {
                Ok(()) => return Ok(()),
                Err(fail) => fail.into(),
            },
            false => RemoveFail::Changed,
        };
        match put_back(at, &tmp, &name) {
            Ok(()) => Err(fail),
            Err(_) => Err(RemoveFail::Aside(aside)),
        }
    }

    pub fn drop_empty(at: &OwnedFd, name: &str) {
        if let Ok(name) = c_str(name.as_bytes()) {
            unsafe { libc::unlinkat(at.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
        }
    }
}

#[cfg(unix)]
pub fn remove_under(
    root: &Path,
    dir: &str,
    name: &str,
    with_dir: bool,
    ours: &dyn Fn(&[u8]) -> bool,
) -> Result<(), RemoveFail> {
    if !ok_part(dir) || !ok_part(name) {
        let why = "the path is not a plain relative path".to_string();
        return Err(WriteFail::Io(why).into());
    }
    let top = unix::open_root(root)?;
    let at = unix::open_dir(&top, dir)?;
    unix::remove_in(&at, name, ours)?;
    if with_dir {
        unix::drop_empty(&top, dir);
    }
    Ok(())
}

#[cfg(unix)]
pub fn put_back_under(root: &Path, dir: &str, aside: &str, name: &str) -> Result<(), WriteFail> {
    if ![dir, aside, name].into_iter().all(ok_part) {
        let why = "the path is not a plain relative path".to_string();
        return Err(WriteFail::Io(why));
    }
    let top = unix::open_root(root)?;
    unix::put_back_in(&unix::open_dir(&top, dir)?, aside, name)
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

#[cfg(unix)]
pub fn write_under_new(
    root: &Path,
    dirs: &[&str],
    name: &str,
    bytes: &[u8],
) -> Result<(), WriteFail> {
    if !dirs.iter().all(|d| ok_part(d)) || !ok_part(name) {
        return Err(WriteFail::Io(
            "the path is not a plain relative path".to_string(),
        ));
    }
    let mut at = unix::open_root(root)?;
    for dir in dirs {
        at = unix::open_dir(&at, dir)?;
    }
    unix::write_new_in(at, name, bytes)
}

#[cfg(not(unix))]
pub fn write_under(_: &Path, _: &[&str], _: &str, _: &[u8]) -> Result<(), WriteFail> {
    Err(WriteFail::Unsupported)
}

#[cfg(not(unix))]
pub fn write_under_new(_: &Path, _: &[&str], _: &str, _: &[u8]) -> Result<(), WriteFail> {
    Err(WriteFail::Unsupported)
}

#[cfg(not(unix))]
pub fn put_back_under(_: &Path, _: &str, _: &str, _: &str) -> Result<(), WriteFail> {
    Err(WriteFail::Unsupported)
}

#[cfg(not(unix))]
pub fn remove_under(
    _: &Path,
    _: &str,
    _: &str,
    _: bool,
    _: &dyn Fn(&[u8]) -> bool,
) -> Result<(), RemoveFail> {
    Err(WriteFail::Unsupported.into())
}
