#![cfg(target_os = "macos")]

use notchling_local_api::peer::peer_of_fd;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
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

#[test]
fn the_peer_of_a_stream_is_the_last_process_that_used_the_socket() {
    let dir = std::env::temp_dir().join(format!("nl-peer-263-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let mut client = UnixStream::connect(&path).unwrap();
    let (server_end, _) = listener.accept().unwrap();
    let me = std::process::id();
    assert_eq!(peer_pid(&server_end), me);

    let fd = client.as_raw_fd();
    let mut hold = [0i32; 2];
    // SAFETY: a fresh pipe for this test.
    assert_eq!(unsafe { libc::pipe(hold.as_mut_ptr()) }, 0);
    // SAFETY: the child only writes, waits on the pipe and exits.
    let child = unsafe { libc::fork() };
    assert!(child >= 0);
    if child == 0 {
        // SAFETY: as above.
        unsafe {
            libc::close(hold[1]);
            libc::write(fd, b"x".as_ptr().cast(), 1);
            let mut byte = 0u8;
            libc::read(hold[0], (&mut byte as *mut u8).cast(), 1);
            libc::_exit(0);
        }
    }
    // SAFETY: our end of the pipe.
    unsafe { libc::close(hold[0]) };

    wait_for_peer(&server_end, child as u32);

    client.set_nonblocking(true).unwrap();
    let mut byte = [0u8; 1];
    let _ = client.read(&mut byte);
    assert_eq!(peer_pid(&server_end), me);

    // SAFETY: closing the pipe lets our own child exit.
    unsafe {
        libc::close(hold[1]);
        libc::waitpid(child, std::ptr::null_mut(), 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
