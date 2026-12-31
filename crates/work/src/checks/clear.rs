use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const OPEN: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

fn named(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn done(code: libc::c_int) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn folder(at: RawFd, name: &CStr) -> io::Result<OwnedFd> {
    let fd = unsafe { libc::openat(at, name.as_ptr(), OPEN) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn is_folder(at: RawFd, name: &CStr) -> io::Result<bool> {
    let mut meta: libc::stat = unsafe { std::mem::zeroed() };
    done(unsafe { libc::fstatat(at, name.as_ptr(), &mut meta, libc::AT_SYMLINK_NOFOLLOW) })?;
    Ok(meta.st_mode & libc::S_IFMT == libc::S_IFDIR)
}

#[cfg(target_os = "macos")]
fn clear_flags(at: RawFd, name: &CStr) -> io::Result<()> {
    let mut wanted: libc::attrlist = unsafe { std::mem::zeroed() };
    wanted.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    wanted.commonattr = libc::ATTR_CMN_FLAGS;
    let mut none: u32 = 0;
    done(unsafe {
        libc::setattrlistat(
            at,
            name.as_ptr(),
            (&mut wanted as *mut libc::attrlist).cast(),
            (&mut none as *mut u32).cast(),
            std::mem::size_of::<u32>(),
            libc::FSOPT_NOFOLLOW,
        )
    })
}

#[cfg(not(target_os = "macos"))]
fn clear_flags(_at: RawFd, _name: &CStr) -> io::Result<()> {
    Ok(())
}

fn unlock(at: RawFd, name: &CStr) -> io::Result<bool> {
    let _ = clear_flags(at, name);
    let folder = is_folder(at, name)?;
    if folder {
        let _ = done(unsafe { libc::fchmodat(at, name.as_ptr(), 0o700, nofollow_mode()) });
    }
    Ok(folder)
}

#[cfg(target_os = "macos")]
fn nofollow_mode() -> libc::c_int {
    libc::AT_SYMLINK_NOFOLLOW
}

#[cfg(not(target_os = "macos"))]
fn nofollow_mode() -> libc::c_int {
    0
}

fn names(at: &OwnedFd) -> io::Result<Vec<CString>> {
    let own = folder(at.as_raw_fd(), c".")?;
    let dir = unsafe { libc::fdopendir(own.as_raw_fd()) };
    if dir.is_null() {
        return Err(io::Error::last_os_error());
    }
    std::mem::forget(own);
    let mut all = Vec::new();
    loop {
        let entry = unsafe { libc::readdir(dir) };
        if entry.is_null() {
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if name != c"." && name != c".." {
            all.push(name.to_owned());
        }
    }
    unsafe { libc::closedir(dir) };
    Ok(all)
}

fn unlink(at: RawFd, name: &CStr, flags: libc::c_int) -> io::Result<()> {
    done(unsafe { libc::unlinkat(at, name.as_ptr(), flags) })
}

fn empty(top: &OwnedFd, name: &CStr, moved: &mut u64) -> io::Result<()> {
    let inside = folder(top.as_raw_fd(), name)?;
    for child in names(&inside)? {
        if !unlock(inside.as_raw_fd(), &child)? {
            unlink(inside.as_raw_fd(), &child, 0)?;
            continue;
        }
        loop {
            *moved += 1;
            let free = CString::new(format!(".moved-{moved}"))?;
            if is_folder(top.as_raw_fd(), &free).is_ok() {
                continue;
            }
            done(unsafe {
                libc::renameat(
                    inside.as_raw_fd(),
                    child.as_ptr(),
                    top.as_raw_fd(),
                    free.as_ptr(),
                )
            })?;
            break;
        }
    }
    unlink(top.as_raw_fd(), name, libc::AT_REMOVEDIR)
}

pub fn remove_tree(path: &Path) -> io::Result<()> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let name = named(name)?;
    let above = match folder(libc::AT_FDCWD, &named(parent.as_os_str())?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        found => found?,
    };
    match unlock(above.as_raw_fd(), &name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(false) => return unlink(above.as_raw_fd(), &name, 0),
        Ok(true) => {}
    }
    let top = folder(above.as_raw_fd(), &name)?;
    let mut moved = 0;
    loop {
        let left = names(&top)?;
        if left.is_empty() {
            return unlink(above.as_raw_fd(), &name, libc::AT_REMOVEDIR);
        }
        for child in left {
            if unlock(top.as_raw_fd(), &child)? {
                empty(&top, &child, &mut moved)?;
            } else {
                unlink(top.as_raw_fd(), &child, 0)?;
            }
        }
    }
}

#[cfg(test)]
#[path = "clear_tests.rs"]
mod clear_tests;
