use crate::peer::PeerInfo;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};

#[cfg(unix)]
pub fn peer(stream: &Stream) -> io::Result<PeerInfo> {
    use std::os::fd::AsRawFd;
    crate::peer::peer_of_fd(stream.as_raw_fd())
}

#[cfg(unix)]
pub fn connect(path: &Path) -> io::Result<Stream> {
    Stream::connect(path)
}

#[cfg(unix)]
pub fn connect_at_once(path: &Path) -> io::Result<Stream> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let name = path.as_os_str().as_bytes();
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if name.len() >= address.sun_path.len() || name.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a socket path",
        ));
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in address.sun_path.iter_mut().zip(name) {
        *to = *from as libc::c_char;
    }
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let stream = Stream::from(fd);
    stream.set_nonblocking(true)?;
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let to = std::ptr::addr_of!(address).cast::<libc::sockaddr>();
    if unsafe { libc::connect(stream.as_raw_fd(), to, size) } != 0 {
        return Err(io::Error::last_os_error());
    }
    stream.set_nonblocking(false)?;
    Ok(stream)
}

#[cfg(unix)]
pub(crate) fn number(listener: &Listener) -> i32 {
    use std::os::fd::AsRawFd;
    listener.as_raw_fd()
}

#[cfg(not(unix))]
pub(crate) fn number(listener: &Listener) -> i32 {
    match *listener {}
}

#[cfg(unix)]
pub fn is_socket(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::FileTypeExt;
    Ok(std::fs::symlink_metadata(path)?.file_type().is_socket())
}

#[cfg(unix)]
pub fn bind(path: &Path) -> io::Result<Listener> {
    use std::os::unix::fs::PermissionsExt;
    let listener = Listener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(not(unix))]
mod pipe {
    use std::io;
    use std::time::Duration;

    #[derive(Debug)]
    pub enum Stream {}

    impl Stream {
        pub fn try_clone(&self) -> io::Result<Stream> {
            match *self {}
        }
        pub fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
            match *self {}
        }
        pub fn set_write_timeout(&self, _: Option<Duration>) -> io::Result<()> {
            match *self {}
        }
        pub fn set_nonblocking(&self, _: bool) -> io::Result<()> {
            match *self {}
        }
        pub fn shutdown(&self, _: std::net::Shutdown) -> io::Result<()> {
            match *self {}
        }
    }

    impl notchling_platform::waiting::Socket for Stream {
        fn number(&self) -> Option<i32> {
            match *self {}
        }
        fn far_end(&self) -> Option<std::net::SocketAddr> {
            match *self {}
        }
        fn set_nonblocking(&self, _: bool) -> io::Result<()> {
            match *self {}
        }
        fn set_timeout(&self, _: notchling_platform::waiting::For, _: Duration) -> io::Result<()> {
            match *self {}
        }
    }

    impl io::Read for Stream {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            match *self {}
        }
    }

    impl io::Write for Stream {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            match *self {}
        }
        fn flush(&mut self) -> io::Result<()> {
            match *self {}
        }
    }

    impl io::Read for &Stream {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            match **self {}
        }
    }

    impl io::Write for &Stream {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            match **self {}
        }
        fn flush(&mut self) -> io::Result<()> {
            match **self {}
        }
    }

    #[derive(Debug)]
    pub enum Listener {}

    impl Listener {
        pub fn accept(&self) -> io::Result<(Stream, ())> {
            match *self {}
        }
        pub fn set_nonblocking(&self, _: bool) -> io::Result<()> {
            match *self {}
        }
    }
}

#[cfg(not(unix))]
pub use pipe::{Listener, Stream};

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the local API's named pipe is not built yet",
    )
}

#[cfg(not(unix))]
pub fn peer(stream: &Stream) -> io::Result<PeerInfo> {
    match *stream {}
}

#[cfg(not(unix))]
pub fn connect(_path: &Path) -> io::Result<Stream> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn is_socket(_path: &Path) -> io::Result<bool> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn bind(_path: &Path) -> io::Result<Listener> {
    Err(unsupported())
}

pub fn unsupported_error() -> io::Error {
    unsupported()
}
