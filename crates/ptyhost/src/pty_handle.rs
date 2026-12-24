use crate::host::{ExitHandler, Handle, Listener, Spawner};
use crate::system;
use crate::wire::SessionId;
use crate::HostError;
use notchling_term::{Pty, PtyCommand, ReadOutcome};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const SCROLLBACK_LIMIT: usize = 2 * 1024 * 1024;

const START_COLUMNS: u16 = 200;
const START_ROWS: u16 = 50;

pub const LISTENER_BACKLOG_LIMIT: usize = 2 * SCROLLBACK_LIMIT;

struct Slot {
    queue: Sender<Vec<u8>>,
    pending: Arc<AtomicUsize>,
    alive: Arc<AtomicBool>,
}

impl Slot {
    fn push(&self, chunk: &[u8]) -> bool {
        let queued = self.pending.fetch_add(chunk.len(), Ordering::SeqCst);
        if queued + chunk.len() > LISTENER_BACKLOG_LIMIT {
            return false;
        }
        self.queue.send(chunk.to_vec()).is_ok()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

fn deliver(
    listener: &Listener,
    chunks: &Receiver<Vec<u8>>,
    pending: &AtomicUsize,
    alive: &AtomicBool,
) {
    for chunk in chunks {
        if !alive.load(Ordering::SeqCst) {
            return;
        }
        listener(&chunk);
        pending.fetch_sub(chunk.len(), Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Scrollback(VecDeque<u8>);

impl Scrollback {
    fn push(&mut self, chunk: &[u8]) {
        let chunk = &chunk[chunk.len().saturating_sub(SCROLLBACK_LIMIT)..];
        let over = (self.0.len() + chunk.len()).saturating_sub(SCROLLBACK_LIMIT);
        self.0.drain(..over);
        let needed = self.0.len() + chunk.len();
        if needed > self.0.capacity() {
            let room = (2 * self.0.capacity()).clamp(needed, SCROLLBACK_LIMIT);
            self.0.reserve_exact(room - self.0.len());
        }
        self.0.extend(chunk);
    }

    fn bytes(&self) -> Vec<u8> {
        let (older, newer) = self.0.as_slices();
        [older, newer].concat()
    }
}

#[derive(Default)]
struct Delivery {
    scrollback: Scrollback,
    listeners: HashMap<u64, Slot>,
    next: u64,
}

#[derive(Default)]
struct Exit {
    done: bool,
    handlers: Vec<ExitHandler>,
}

struct Shared {
    delivery: Mutex<Delivery>,
    exit: Mutex<Exit>,
}

impl Shared {
    fn finish(&self) {
        let handlers = {
            let mut exit = self.exit.lock().unwrap_or_else(|p| p.into_inner());
            if exit.done {
                return;
            }
            exit.done = true;
            std::mem::take(&mut exit.handlers)
        };
        for handler in handlers {
            handler();
        }
    }
}

pub struct PtyHandle {
    id: SessionId,
    cwd: PathBuf,
    model: Option<String>,
    started_at_ms: i64,
    pid: i32,
    pty: Arc<Pty>,
    shared: Arc<Shared>,
    input: Mutex<Sender<Vec<u8>>>,
}

impl PtyHandle {
    pub fn spawn(
        executable: &Path,
        arguments: &[String],
        cwd: &Path,
        model: Option<&str>,
        environment: &[(String, String)],
    ) -> Result<Arc<PtyHandle>, HostError> {
        let mut command = PtyCommand::new(executable);
        command
            .args(arguments)
            .cwd(cwd)
            .env_clear()
            .size(START_ROWS, START_COLUMNS);
        for (key, value) in environment {
            command.env(key, value);
        }
        let pty = Pty::spawn(&command)
            .map_err(|error| HostError::Refused(format!("Can't run claude: {error}")))?;
        let pty = Arc::new(pty);
        let shared = Arc::new(Shared {
            delivery: Mutex::new(Delivery::default()),
            exit: Mutex::new(Exit::default()),
        });

        let reader_pty = pty.clone();
        let reader_shared = shared.clone();
        std::thread::spawn(move || read_loop(&reader_pty, &reader_shared));

        let (tx, rx) = channel::<Vec<u8>>();
        let writer_pty = pty.clone();
        std::thread::spawn(move || {
            for bytes in rx {
                if writer_pty.write_all(&bytes).is_err() {
                    return;
                }
            }
        });

        Ok(Arc::new(PtyHandle {
            id: SessionId::random(),
            cwd: cwd.to_path_buf(),
            model: model.map(String::from),
            started_at_ms: system::now_ms(),
            pid: pty.pid(),
            pty,
            shared,
            input: Mutex::new(tx),
        }))
    }
}

fn read_loop(pty: &Pty, shared: &Shared) {
    let mut buf = vec![0u8; 65536];
    loop {
        match pty.read(&mut buf) {
            Ok(ReadOutcome::Data(n)) => {
                let chunk = &buf[..n];
                let mut delivery = shared.delivery.lock().unwrap_or_else(|p| p.into_inner());
                delivery.scrollback.push(chunk);
                delivery.listeners.retain(|_, slot| slot.push(chunk));
            }
            Ok(ReadOutcome::Timeout) => continue,
            Ok(ReadOutcome::Closed) | Err(_) => break,
        }
    }
    let _ = pty.wait();
    shared.finish();
}

impl Handle for PtyHandle {
    fn id(&self) -> SessionId {
        self.id
    }
    fn cwd(&self) -> &Path {
        &self.cwd
    }
    fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }
    fn started_at_ms(&self) -> i64 {
        self.started_at_ms
    }
    fn root_pid(&self) -> i32 {
        self.pid
    }
    fn is_running(&self) -> bool {
        let done = self
            .shared
            .exit
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .done;
        !done && matches!(self.pty.try_wait(), Ok(None))
    }
    fn on_exit(&self, handler: ExitHandler) {
        let mut exit = self.shared.exit.lock().unwrap_or_else(|p| p.into_inner());
        if exit.done {
            drop(exit);
            handler();
            return;
        }
        exit.handlers.push(handler);
    }
    fn add_listener(&self, listener: Listener) -> u64 {
        let (queue, chunks) = channel::<Vec<u8>>();
        let slot = Slot {
            queue,
            pending: Arc::new(AtomicUsize::new(0)),
            alive: Arc::new(AtomicBool::new(true)),
        };
        let (pending, alive) = (slot.pending.clone(), slot.alive.clone());
        let (token, replay) = {
            let mut delivery = self
                .shared
                .delivery
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            delivery.next += 1;
            let token = delivery.next;
            delivery.listeners.insert(token, slot);
            (token, delivery.scrollback.bytes())
        };
        if !replay.is_empty() {
            listener(&replay);
        }
        std::thread::spawn(move || deliver(&listener, &chunks, &pending, &alive));
        token
    }
    fn remove_listener(&self, token: u64) {
        self.shared
            .delivery
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .listeners
            .remove(&token);
    }
    fn write(&self, bytes: &[u8]) {
        let input = self.input.lock().unwrap_or_else(|p| p.into_inner());
        let _ = input.send(bytes.to_vec());
    }
    fn resize(&self, columns: u16, rows: u16) {
        let _ = self.pty.resize(rows, columns);
    }
    fn terminate(&self) {
        if !self.is_running() {
            self.shared.finish();
            return;
        }
        let pty = self.pty.clone();
        std::thread::spawn(move || {
            pty.terminate(Duration::from_secs(2));
        });
    }
}

pub struct PtySpawner {
    environment: OnceLock<Vec<(String, String)>>,
    home: Option<PathBuf>,
}

impl PtySpawner {
    pub fn new() -> PtySpawner {
        PtySpawner {
            environment: OnceLock::new(),
            home: system::home(),
        }
    }

    pub fn with_environment(environment: Vec<(String, String)>) -> PtySpawner {
        let spawner = PtySpawner::new();
        let _ = spawner.environment.set(system::scrubbed(environment));
        spawner
    }

    fn environment(&self) -> &[(String, String)] {
        self.environment
            .get_or_init(|| system::scrubbed(system::login_environment(Duration::from_secs(5))))
    }
}

impl Default for PtySpawner {
    fn default() -> Self {
        PtySpawner::new()
    }
}

impl Spawner for PtySpawner {
    fn spawn(
        &self,
        executable: &Path,
        arguments: &[String],
        cwd: &Path,
        model: Option<&str>,
    ) -> Result<Arc<dyn Handle>, HostError> {
        let handle = PtyHandle::spawn(executable, arguments, cwd, model, self.environment())?;
        Ok(handle)
    }

    fn claude_executable(&self) -> Result<PathBuf, HostError> {
        let home = self.home.as_deref().ok_or_else(|| {
            HostError::Refused(
                "The claude command was not found (~/.local/bin/claude).".to_string(),
            )
        })?;
        system::resolve_claude(home)
    }
}

#[cfg(test)]
mod tests {
    use super::{Scrollback, SCROLLBACK_LIMIT};

    fn numbered(from: usize, count: usize) -> Vec<u8> {
        (from..from + count).map(|n| (n % 251) as u8).collect()
    }

    #[test]
    fn the_scrollback_keeps_the_newest_bytes_in_order_and_no_more_memory_than_that() {
        let mut kept = Scrollback::default();
        let mut sent = 0;
        while sent < 2 * SCROLLBACK_LIMIT + 5_000 {
            kept.push(&numbered(sent, 1_000));
            sent += 1_000;
            assert!(kept.0.capacity() <= SCROLLBACK_LIMIT);
        }
        let last = numbered(sent - SCROLLBACK_LIMIT, SCROLLBACK_LIMIT);
        assert!(kept.bytes() == last, "the last bytes, in order");
    }

    #[test]
    fn a_chunk_larger_than_the_scrollback_leaves_its_end() {
        let mut kept = Scrollback::default();
        kept.push(b"older");
        let chunk = numbered(7, SCROLLBACK_LIMIT + 9);
        kept.push(&chunk);
        assert!(kept.bytes() == chunk[9..], "the end of the chunk");
    }

    #[test]
    fn a_short_scrollback_is_kept_whole() {
        let mut kept = Scrollback::default();
        kept.push(b"one ");
        kept.push(b"");
        kept.push(b"two");
        assert_eq!(kept.bytes(), b"one two");
    }
}
