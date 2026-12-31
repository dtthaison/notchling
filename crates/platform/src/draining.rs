use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);
const SOCKET_INFO: libc::c_int = 3;
const OPTIONS_AT: usize = 188;
const STATE_AT: usize = 192;
const LISTENS: u16 = 0x0002;
const DRAINING: u16 = 0x4000;

fn inspect(pid: i32, number: i32, at: usize) -> Option<u16> {
    let mut info = [0u8; 2048];
    let size = info.len() as libc::c_int;
    let into = info.as_mut_ptr().cast();
    let got = unsafe { libc::proc_pidfdinfo(pid, number, SOCKET_INFO, into, size) };
    (got > 0).then(|| u16::from_ne_bytes([info[at], info[at + 1]]))
}

fn mine_has(number: i32, at: usize, flag: u16) -> bool {
    let me = unsafe { libc::getpid() };
    inspect(me, number, at).is_some_and(|flags| flags & flag != 0)
}

pub fn is_draining(listener: i32) -> bool {
    mine_has(listener, STATE_AT, DRAINING)
}

fn inspect_children(listener: i32, stop: &AtomicBool) {
    let me = unsafe { libc::getpid() };
    let mut pids = [0i32; 1024];
    while !stop.load(Ordering::SeqCst) {
        let size = std::mem::size_of_val(&pids) as libc::c_int;
        let found = unsafe { libc::proc_listchildpids(me, pids.as_mut_ptr().cast(), size) };
        let found = usize::try_from(found).unwrap_or(0).min(pids.len());
        for pid in pids.iter().take(found).filter(|pid| **pid > 0) {
            let _ = inspect(*pid, listener, STATE_AT);
        }
    }
}

pub fn drain(listener: i32) -> bool {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| inspect_children(listener, &stop));
        }
        let deadline = Instant::now() + WAIT;
        while !is_draining(listener) && Instant::now() < deadline {
            let child = Command::new("true")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn();
            let _ = child.and_then(|mut child| child.wait());
        }
        stop.store(true, Ordering::SeqCst);
    });
    is_draining(listener)
}

#[derive(Clone, Copy)]
pub enum At<'a> {
    Port(u16),
    Path(&'a Path),
}

type Named = unsafe extern "C" fn(i32, *mut libc::sockaddr, *mut libc::socklen_t) -> i32;

fn name(number: i32, of: Named) -> Option<libc::sockaddr_storage> {
    let mut name: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let got = unsafe { of(number, std::ptr::addr_of_mut!(name).cast(), &mut len) };
    (got == 0).then_some(name)
}

fn is_at(number: i32, at: At) -> bool {
    let Some(name) = name(number, libc::getsockname) else {
        return false;
    };
    let family = i32::from(name.ss_family);
    match at {
        At::Port(port) => {
            let name = unsafe { *std::ptr::addr_of!(name).cast::<libc::sockaddr_in>() };
            family == libc::AF_INET && u16::from_be(name.sin_port) == port
        }
        At::Path(path) => {
            let name = unsafe { *std::ptr::addr_of!(name).cast::<libc::sockaddr_un>() };
            let bound = name.sun_path.iter().take_while(|c| **c != 0);
            let want = path.as_os_str().as_bytes().iter().copied();
            family == libc::AF_UNIX && bound.map(|c| c.to_ne_bytes()[0]).eq(want)
        }
    }
}

pub fn listener(at: At) -> Option<i32> {
    (3..1024).find(|n| is_at(*n, at) && mine_has(*n, OPTIONS_AT, LISTENS))
}

pub fn accepted(at: At) -> Vec<i32> {
    (3..1024)
        .filter(|n| is_at(*n, at) && name(*n, libc::getpeername).is_some())
        .collect()
}

pub fn take_away(number: i32) -> std::io::Result<()> {
    let other = std::fs::File::open(std::env::current_exe()?)?;
    match unsafe { libc::dup2(std::os::fd::AsRawFd::as_raw_fd(&other), number) } {
        -1 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}

pub fn is_taken(number: i32) -> bool {
    let other = std::env::current_exe().and_then(std::fs::metadata);
    let mut now: libc::stat = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::fstat(number, &mut now) };
    got == 0 && other.is_ok_and(|other| std::os::unix::fs::MetadataExt::ino(&other) == now.st_ino)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};

    #[test]
    fn a_connection_whose_client_left_is_not_taken_for_the_listener() {
        let path = std::env::temp_dir().join(format!("nl-drain-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let lower: Vec<_> = (0..4).map(|_| UnixStream::pair().unwrap()).collect();
        let bound = UnixListener::bind(&path).unwrap();
        drop(lower);
        let client = UnixStream::connect(&path).unwrap();
        let (left, _) = bound.accept().unwrap();
        drop(client);
        assert!(name(left.as_raw_fd(), libc::getpeername).is_none());
        assert_eq!(listener(At::Path(&path)), Some(bound.as_raw_fd()));
        assert!(!accepted(At::Path(&path)).contains(&bound.as_raw_fd()));
        let _ = std::fs::remove_file(&path);
    }
}
