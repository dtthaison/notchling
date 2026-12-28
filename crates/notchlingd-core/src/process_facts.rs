use notchling_engine::sessions::fresh::Process;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
const FD_VNODE_PATH_INFO: libc::c_int = 2;
#[cfg(target_os = "macos")]
const FD_VNODE_PATH_INFO_SIZE: usize = 1200;
#[cfg(target_os = "macos")]
const FD_VNODE_PATH_OFFSET: usize = 176;
#[cfg(target_os = "macos")]
const PROC_PIDLISTFDS: libc::c_int = 1;
#[cfg(target_os = "macos")]
const PROX_FDTYPE_VNODE: u32 = 1;
#[cfg(target_os = "macos")]
const FD_WRITE: u32 = 2;
#[cfg(target_os = "macos")]
const FD_LIST_MAX: usize = 4096;
#[cfg(target_os = "macos")]
const FD_STATUS_OFFSET: usize = 4;
#[cfg(target_os = "macos")]
const FD_CLOSE_ON_EXEC: u32 = 2;

#[cfg(target_os = "macos")]
fn bsdinfo(pid: u32) -> Option<libc::proc_bsdinfo> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: proc_bsdinfo is plain data; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size).then_some(info)
}

#[cfg(target_os = "macos")]
pub fn start_time(pid: u32) -> Option<u64> {
    let info = bsdinfo(pid)?;
    Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn status_is_zombie(status: u32) -> bool {
    status == 5
}

#[cfg(target_os = "macos")]
fn zombie(pid: u32) -> bool {
    bsdinfo(pid).is_some_and(|info| status_is_zombie(info.pbi_status))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn stat_is_dead(stat: &str) -> bool {
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .is_some_and(|state| matches!(state, "Z" | "X"))
}

#[cfg(target_os = "linux")]
fn zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat_is_dead(&stat))
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
fn zombie(_pid: u32) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_name = stat.rsplit_once(')')?.1;
    after_name.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn started_ms(pid: u32) -> Option<i64> {
    i64::try_from(start_time(pid)? / 1_000).ok()
}

#[cfg(target_os = "linux")]
pub fn started_ms(pid: u32) -> Option<i64> {
    let ticks = start_time(pid)?;
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let boot: u64 = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    // SAFETY: sysconf only reads a system setting.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let hz = u64::try_from(hz).ok().filter(|hz| *hz > 0)?;
    i64::try_from(boot.checked_mul(1_000)? + ticks.checked_mul(1_000)? / hz).ok()
}

#[cfg(unix)]
pub fn process(pid: u32) -> Process {
    let Some(target) = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0) else {
        return Process::Gone;
    };
    // SAFETY: signal 0 delivers nothing; `kill` only checks that the process exists.
    if unsafe { libc::kill(target, 0) } != 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) => Process::Other,
            _ => Process::Gone,
        };
    }
    if zombie(pid) {
        return Process::Gone;
    }
    Process::Ours {
        started_ms: started_ms(pid),
        ticks: cfg!(target_os = "linux").then(|| start_time(pid)).flatten(),
    }
}

#[cfg(not(unix))]
pub fn process(_pid: u32) -> Process {
    Process::Ours {
        started_ms: None,
        ticks: None,
    }
}

#[cfg(target_os = "macos")]
fn procargs2(pid: u32) -> Option<Vec<u8>> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: a null buffer only asks for the size; mib has the length passed.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: the buffer holds `size` writable bytes.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 {
        return None;
    }
    buf.truncate(size);
    Some(buf)
}

#[cfg(target_os = "macos")]
pub fn argv(pid: u32) -> Option<Vec<String>> {
    parse_procargs2(&procargs2(pid)?)
}

#[cfg(target_os = "macos")]
pub fn env_of(pid: u32) -> Option<Vec<String>> {
    parse_procargs2_env(&procargs2(pid)?)
}

#[cfg(target_os = "macos")]
pub fn own_pids(cap: usize) -> Option<Vec<u32>> {
    let mut buf: Vec<libc::c_int> = vec![0; cap];
    let bytes = libc::c_int::try_from(cap * std::mem::size_of::<libc::c_int>()).ok()?;
    // SAFETY: the buffer holds `cap` writable pids and its size in bytes is passed.
    let n = unsafe { libc::proc_listallpids(buf.as_mut_ptr().cast(), bytes) };
    let n = usize::try_from(n).ok().filter(|n| *n > 0 && *n < cap)?;
    // SAFETY: getuid only reads the process's own user id.
    let me = unsafe { libc::getuid() };
    Some(
        buf[..n]
            .iter()
            .filter_map(|pid| u32::try_from(*pid).ok())
            .filter(|pid| *pid > 0)
            .filter(|pid| bsdinfo(*pid).is_some_and(|info| info.pbi_uid == me))
            .collect(),
    )
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_procargs2(buf: &[u8]) -> Option<Vec<String>> {
    let argc = u32::from_ne_bytes(buf.get(..4)?.try_into().ok()?) as usize;
    let mut rest = buf.get(4..)?;
    let exec_end = rest.iter().position(|b| *b == 0)?;
    rest = &rest[exec_end..];
    let start = rest.iter().position(|b| *b != 0)?;
    rest = &rest[start..];
    let mut out = Vec::with_capacity(argc);
    for part in rest.split(|b| *b == 0).take(argc) {
        out.push(String::from_utf8_lossy(part).into_owned());
    }
    (out.len() == argc && argc > 0).then_some(out)
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_procargs2_env(buf: &[u8]) -> Option<Vec<String>> {
    let argc = u32::from_ne_bytes(buf.get(..4)?.try_into().ok()?) as usize;
    let mut rest = buf.get(4..)?;
    let exec_end = rest.iter().position(|b| *b == 0)?;
    rest = &rest[exec_end..];
    let start = rest.iter().position(|b| *b != 0)?;
    rest = &rest[start..];
    let mut parts = rest.split(|b| *b == 0);
    for _ in 0..argc {
        parts.next()?;
    }
    Some(
        parts
            .take_while(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
    )
}

#[cfg(target_os = "linux")]
pub fn argv(pid: u32) -> Option<Vec<String>> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let raw = raw.strip_suffix(&[0]).unwrap_or(&raw);
    if raw.is_empty() {
        return None;
    }
    Some(
        raw.split(|b| *b == 0)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect(),
    )
}

#[cfg(target_os = "linux")]
pub fn env_of(pid: u32) -> Option<Vec<String>> {
    let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(
        raw.split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
    )
}

#[cfg(target_os = "linux")]
pub fn own_pids(cap: usize) -> Option<Vec<u32>> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid only reads the process's own user id.
    let me = unsafe { libc::getuid() };
    let entries = std::fs::read_dir("/proc").ok()?;
    let own: Vec<u32> = entries
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .parse::<u32>()
                .ok()
                .map(|pid| (pid, e))
        })
        .filter(|(_, e)| e.metadata().is_ok_and(|m| m.uid() == me))
        .map(|(pid, _)| pid)
        .collect();
    (own.len() < cap).then_some(own)
}

#[cfg(target_os = "macos")]
fn vnode_of(pid: libc::c_int, fd: libc::c_int) -> Option<(u32, u32, PathBuf)> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = [0u8; FD_VNODE_PATH_INFO_SIZE];
    // SAFETY: the buffer is writable and its size is passed.
    let n = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            FD_VNODE_PATH_INFO,
            buf.as_mut_ptr().cast(),
            buf.len() as libc::c_int,
        )
    };
    if n != FD_VNODE_PATH_INFO_SIZE as libc::c_int {
        return None;
    }
    let word = |at: usize| Some(u32::from_ne_bytes(buf.get(at..at + 4)?.try_into().ok()?));
    let flags = word(0)?;
    let status = word(FD_STATUS_OFFSET)?;
    let raw: Vec<u8> = buf[FD_VNODE_PATH_OFFSET..]
        .iter()
        .copied()
        .take_while(|b| *b != 0)
        .collect();
    (!raw.is_empty()).then(|| {
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(&raw));
        (flags, status, path)
    })
}

#[cfg(target_os = "macos")]
pub fn stdout_path(pid: u32) -> Option<PathBuf> {
    let pid = libc::c_int::try_from(pid).ok()?;
    vnode_of(pid, 1).map(|(_, _, path)| path)
}

#[cfg(target_os = "macos")]
fn open_vnodes(pid: u32) -> Option<Vec<(u32, u32, PathBuf)>> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut fds = vec![[0i32; 2]; FD_LIST_MAX];
    let size = std::mem::size_of_val(fds.as_slice()) as libc::c_int;
    // SAFETY: the buffer holds `size` writable bytes of (fd, type) pairs.
    let n = unsafe { libc::proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), size) };
    let n = usize::try_from(n)
        .ok()
        .filter(|n| *n > 0 && *n < size as usize)?;
    Some(
        fds.iter()
            .take(n / std::mem::size_of::<[i32; 2]>())
            .filter(|[_, kind]| *kind as u32 == PROX_FDTYPE_VNODE)
            .filter_map(|[fd, _]| vnode_of(pid, *fd))
            .collect(),
    )
}

#[cfg(target_os = "macos")]
pub fn open_files(pid: u32) -> Option<Vec<PathBuf>> {
    let open = open_vnodes(pid)?;
    Some(open.into_iter().map(|(_, _, path)| path).collect())
}

#[cfg(target_os = "linux")]
pub fn open_files(pid: u32) -> Option<Vec<PathBuf>> {
    let dir = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(
        dir.flatten()
            .filter_map(|entry| std::fs::read_link(entry.path()).ok())
            .filter(|path| path.is_absolute())
            .collect(),
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn open_files(_pid: u32) -> Option<Vec<PathBuf>> {
    None
}

#[cfg(target_os = "macos")]
pub fn command(pid: u32) -> Option<String> {
    let name: Vec<u8> = bsdinfo(pid)?
        .pbi_comm
        .iter()
        .map(|c| *c as u8)
        .take_while(|b| *b != 0)
        .collect();
    (!name.is_empty()).then(|| String::from_utf8_lossy(&name).into_owned())
}

#[cfg(target_os = "linux")]
pub fn command(pid: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn command(_pid: u32) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
pub fn written_files(pid: u32) -> Vec<PathBuf> {
    open_vnodes(pid)
        .unwrap_or_default()
        .into_iter()
        .filter(|(flags, status, _)| flags & FD_WRITE != 0 && status & FD_CLOSE_ON_EXEC != 0)
        .map(|(_, _, path)| path)
        .collect()
}

#[cfg(any(target_os = "linux", test))]
const LINUX_CLOSE_ON_EXEC: u32 = 0o2_000_000;

#[cfg(any(target_os = "linux", test))]
pub(crate) fn held_for_writing(fdinfo: &str) -> bool {
    fdinfo
        .lines()
        .find_map(|line| line.strip_prefix("flags:"))
        .and_then(|flags| u32::from_str_radix(flags.trim(), 8).ok())
        .is_some_and(|flags| flags & 3 != 0 && flags & LINUX_CLOSE_ON_EXEC != 0)
}

#[cfg(target_os = "linux")]
pub fn written_files(pid: u32) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    dir.flatten()
        .filter(|entry| {
            let fd = entry.file_name();
            let info = format!("/proc/{pid}/fdinfo/{}", fd.to_string_lossy());
            std::fs::read_to_string(info).is_ok_and(|text| held_for_writing(&text))
        })
        .filter_map(|entry| std::fs::read_link(entry.path()).ok())
        .filter(|path| path.is_absolute())
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn written_files(_pid: u32) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(target_os = "linux")]
pub fn stdout_path(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/fd/1"))
        .ok()
        .filter(|p| p.is_absolute())
}

#[cfg(target_os = "macos")]
pub fn exe(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is writable and its size is passed.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let n = usize::try_from(n)
        .ok()
        .filter(|n| *n > 0 && *n <= buf.len())?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n])))
}

#[cfg(target_os = "linux")]
pub fn exe(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn start_time(_pid: u32) -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn started_ms(_pid: u32) -> Option<i64> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn argv(_pid: u32) -> Option<Vec<String>> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn stdout_path(_pid: u32) -> Option<PathBuf> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn env_of(_pid: u32) -> Option<Vec<String>> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn own_pids(_cap: usize) -> Option<Vec<u32>> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn exe(_pid: u32) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "macos")]
pub fn parent(pid: u32) -> Option<u32> {
    bsdinfo(pid).map(|info| info.pbi_ppid)
}

#[cfg(target_os = "linux")]
pub fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn parent(_pid: u32) -> Option<u32> {
    None
}

pub fn booted_ms() -> Option<i64> {
    let up = i64::try_from(notchling_platform::clock::boot_ms().ok()?).ok()?;
    Some(crate::acting_ops::now_ms() - up)
}

pub fn booted_ms_if_starts_repeat() -> Option<i64> {
    if cfg!(target_os = "linux") {
        booted_ms()
    } else {
        Some(i64::MIN)
    }
}

pub fn since_boot(seen_ms: i64, booted_ms: Option<i64>) -> bool {
    booted_ms.is_some_and(|booted| seen_ms >= booted)
}

#[cfg(unix)]
pub fn places(pid: u32) -> Option<(i32, i32)> {
    let pid = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 1)?;
    // SAFETY: both only read the ids of a process.
    let (group, session) = unsafe { (libc::getpgid(pid), libc::getsid(pid)) };
    (group > 1 && session >= 0).then_some((group, session))
}

#[cfg(not(unix))]
pub fn places(_pid: u32) -> Option<(i32, i32)> {
    None
}

#[cfg(unix)]
pub fn group_alive(pgid: u32) -> bool {
    let Some(group) = libc::pid_t::try_from(pgid).ok().filter(|g| *g > 1) else {
        return false;
    };
    // SAFETY: signal 0 delivers nothing; `killpg` only checks that the group exists.
    if unsafe { libc::killpg(group, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
pub fn group_alive(_pgid: u32) -> bool {
    false
}
