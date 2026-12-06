use notchling_engine::tools::notchling_agent::lease::sock_path;
use notchling_engine::tools::notchling_agent::socket::{current_uid, peer_uid, same_user};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(25);

pub(super) fn admits(peer: Option<u32>, mine: u32) -> bool {
    peer.is_some_and(|peer| same_user(peer, mine))
}

pub(super) struct Listening {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listening {
    pub(super) fn bind(
        home: &Path,
        id: &str,
        on_client: impl Fn(UnixStream) + Send + 'static,
    ) -> Option<Listening> {
        let path = sock_path(home, id)?;
        if UnixStream::connect(&path).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).ok()?;
        let private = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        if private.is_err() || listener.set_nonblocking(true).is_err() {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let mine = current_uid();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if stream.set_nonblocking(false).is_ok() && admits(peer_uid(&stream), mine)
                        {
                            on_client(stream);
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(POLL),
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        });
        Some(Listening {
            path,
            stop,
            thread: Some(thread),
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
