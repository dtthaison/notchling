use notchling_engine::tools::notchling_agent::lease::sock_path;
use notchling_engine::tools::notchling_agent::socket::{current_uid, peer_uid, same_user};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(25);

pub(super) fn admits(peer: Option<u32>, mine: u32) -> bool {
    peer.is_some_and(|peer| same_user(peer, mine))
}

fn clear_stale(path: &Path) -> Option<()> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Some(()),
        Err(_) => None,
        Ok(meta) if !meta.file_type().is_socket() => None,
        Ok(_) => match UnixStream::connect(path) {
            Ok(_) => None,
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => std::fs::remove_file(path).ok(),
            Err(_) => None,
        },
    }
}

fn bind_private(path: &Path) -> Option<(UnixListener, u64)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let run = path.parent()?;
    let nest = (0..8).find_map(|_| {
        let turn = NEXT.fetch_add(1, Ordering::SeqCst) & 0xffff;
        let nest = run.join(format!(".{:08x}{turn:04x}", std::process::id()));
        let made = std::fs::DirBuilder::new().mode(0o700).create(&nest);
        made.ok().map(|()| nest)
    })?;
    let inner = nest.join("s");
    let bound = (|| {
        let listener = UnixListener::bind(&inner)?;
        std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let ino = std::fs::symlink_metadata(&inner)?.ino();
        std::fs::rename(&inner, path)?;
        Ok::<_, std::io::Error>((listener, ino))
    })();
    let _ = std::fs::remove_file(&inner);
    let _ = std::fs::remove_dir(&nest);
    bound.ok()
}

fn ours(path: &Path, ino: u64) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_socket() && meta.ino() == ino)
}

pub(super) struct Listening {
    path: PathBuf,
    ino: u64,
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
        clear_stale(&path)?;
        let (listener, ino) = bind_private(&path)?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let mine = current_uid();
        let thread = std::thread::Builder::new().spawn(move || {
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
                    Err(_) => std::thread::sleep(POLL),
                }
            }
        });
        let Ok(thread) = thread else {
            if ours(&path, ino) {
                let _ = std::fs::remove_file(&path);
            }
            return None;
        };
        Some(Listening {
            path,
            ino,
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
        if ours(&self.path, self.ino) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
