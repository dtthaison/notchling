#![cfg(target_os = "macos")]

use notchling_local_api::peer::peer_of_fd;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn peer_pid(server_end: &UnixStream) -> u32 {
    peer_of_fd(server_end.as_raw_fd()).unwrap().pid
}

fn wait_for_peer(server_end: &UnixStream, want: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while peer_pid(server_end) != want {
        assert!(Instant::now() < deadline, "the peer never became {want}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn cloexec_pipe() -> (OwnedFd, OwnedFd) {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: a fresh pipe; both ends are ours and owned from here on.
    unsafe {
        assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
        for fd in fds {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
    }
}

struct Scene {
    dir: PathBuf,
    child: libc::pid_t,
    hold: Option<OwnedFd>,
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.hold.take();
        if self.child > 0 {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut gone = false;
            while Instant::now() < deadline {
                // SAFETY: our own child.
                if unsafe { libc::waitpid(self.child, std::ptr::null_mut(), libc::WNOHANG) } != 0 {
                    gone = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            if !gone {
                // SAFETY: our own child.
                unsafe {
                    libc::kill(self.child, libc::SIGKILL);
                    libc::waitpid(self.child, std::ptr::null_mut(), 0);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_peer_of_a_stream_is_the_last_process_that_used_the_socket() {
    let dir =
        notchling_platform::files::short_temp().join(format!("nl-peer-263-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut scene = Scene {
        dir: dir.clone(),
        child: 0,
        hold: None,
    };
    let path = dir.join("s.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let client = UnixStream::connect(&path).unwrap();
    let (server_end, _) = listener.accept().unwrap();
    let me = std::process::id();
    assert_eq!(peer_pid(&server_end), me);

    let fd = client.as_raw_fd();
    let (hold_r, hold_w) = cloexec_pipe();
    let hold_fd = hold_r.as_raw_fd();
    let hold_w_fd = hold_w.as_raw_fd();
    // SAFETY: the child only writes, waits on the pipe and exits.
    let child = unsafe { libc::fork() };
    assert!(child >= 0);
    if child == 0 {
        // SAFETY: as above.
        unsafe {
            libc::close(hold_w_fd);
            libc::write(fd, b"x".as_ptr().cast(), 1);
            let mut byte = 0u8;
            libc::read(hold_fd, (&mut byte as *mut u8).cast(), 1);
            libc::_exit(0);
        }
    }
    scene.child = child;
    scene.hold = Some(hold_w);
    drop(hold_r);

    wait_for_peer(&server_end, child as u32);

    let mut byte = 0u8;
    // SAFETY: a non-blocking peek by this process on its own socket.
    unsafe {
        libc::recv(
            fd,
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_DONTWAIT | libc::MSG_PEEK,
        )
    };
    assert_eq!(
        peer_pid(&server_end),
        me,
        "known limit: a request written by another process is attributed to whoever used the socket last"
    );
}
