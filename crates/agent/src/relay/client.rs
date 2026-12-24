use super::{origin, Asked, Open, Said, COMMAND};
use crate::mcp::vault::RelayAsk;
use base64::Engine as _;
use notchling_engine::providers::http::Trust;
use notchling_engine::providers::http_stream::{
    cancelled_error, closed_message, not_connected_message, stalled_error, timed_out_message,
    HttpStream, StreamRequest, StreamResponse,
};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(50);
const REST_TICK: Duration = Duration::from_secs(1);
const CLOSE_WAIT: Duration = Duration::from_secs(2);
const REST_WAIT: Duration = Duration::from_secs(1);
const MARGIN: Duration = Duration::from_secs(30);
const STDERR_MOST: usize = 16 * 1024;
const NOT_RUNNING_EXIT: i32 = 3;
const CUT: &str = "the stream was cut";
const BROKEN: &str = "The Vault relay sent a line that can't be read, so it was stopped.";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Shared {
    ready: bool,
    ended: Option<Ended>,
    routes: HashMap<u64, Sender<Said>>,
}

pub type ExitOf = fn(&str) -> Option<i32>;

#[derive(Deserialize)]
struct Stopped {
    error: Why,
}

#[derive(Deserialize)]
struct Why {
    reason: String,
    message: String,
}

fn why(said: &str) -> Option<Why> {
    let lines = said.lines().rev();
    lines
        .filter_map(|line| serde_json::from_str::<Stopped>(line).ok())
        .map(|stopped| stopped.error)
        .next()
}

#[derive(Clone)]
enum Ended {
    Refused { said: String },
    Lost,
    Broken,
}

struct Link {
    input: Mutex<Option<Sender<Vec<u8>>>>,
    shared: Arc<Mutex<Shared>>,
    child: Arc<Mutex<Child>>,
}

impl Link {
    fn say(&self, asked: &Asked) -> bool {
        let Ok(mut line) = serde_json::to_vec(asked) else {
            return false;
        };
        line.push(b'\n');
        let input = lock(&self.input);
        input.as_ref().is_some_and(|lines| lines.send(line).is_ok())
    }

    fn state(&self) -> (bool, Option<Ended>) {
        let shared = lock(&self.shared);
        (shared.ready, shared.ended.clone())
    }

    fn forget(&self, id: u64) {
        lock(&self.shared).routes.remove(&id);
    }

    fn cancel(&self, id: u64) {
        self.forget(id);
        self.say(&Asked {
            id,
            open: None,
            cancel: true,
        });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        lock(&self.input).take();
        let ready = lock(&self.shared).ready;
        let end = Instant::now() + if ready { CLOSE_WAIT } else { Duration::ZERO };
        loop {
            if matches!(lock(&self.child).try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn tell(mut input: ChildStdin, lines: Receiver<Vec<u8>>) {
    for line in lines {
        if input.write_all(&line).and_then(|()| input.flush()).is_err() {
            break;
        }
    }
}

fn hear(output: ChildStdout, shared: &Mutex<Shared>, child: &Mutex<Child>) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = output.read_until(b'\n', &mut line);
        if read.is_err() || line.last() != Some(&b'\n') {
            return;
        }
        let Ok(said) = serde_json::from_slice::<Said>(&line) else {
            return broken(shared, child);
        };
        let mut shared = lock(shared);
        if said.ready {
            shared.ready = true;
        } else if let Some(route) = said.id.and_then(|id| shared.routes.get(&id)) {
            let _ = route.send(said);
        }
    }
}

fn broken(shared: &Mutex<Shared>, child: &Mutex<Child>) {
    {
        let mut shared = lock(shared);
        if shared.ended.is_some() {
            return;
        }
        shared.ended = Some(Ended::Broken);
        for (id, route) in shared.routes.drain() {
            let _ = route.send(Said {
                id: Some(id),
                error: Some(BROKEN.into()),
                ..Said::default()
            });
        }
    }
    let _ = lock(child).kill();
}

fn keep(mut errors: ChildStderr, text: &Mutex<Vec<u8>>) {
    let mut chunk = [0u8; 1024];
    loop {
        match errors.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                let mut text = lock(text);
                let room = STDERR_MOST.saturating_sub(text.len());
                text.extend_from_slice(&chunk[..n.min(room)]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

fn watch(
    child: &Mutex<Child>,
    rest: Receiver<()>,
    errors: &Mutex<Vec<u8>>,
    shared: &Mutex<Shared>,
) {
    let mut over: Option<Instant> = None;
    while matches!(lock(child).try_wait(), Ok(None)) {
        match over {
            None if rest.recv_timeout(REST_TICK) == Err(RecvTimeoutError::Timeout) => {}
            None => over = Some(Instant::now() + REST_WAIT),
            Some(end) => {
                if Instant::now() >= end {
                    let _ = lock(child).kill();
                }
                std::thread::sleep(TICK);
            }
        }
    }
    let end = Instant::now() + REST_WAIT;
    while rest
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .is_ok()
    {}
    let said = String::from_utf8_lossy(&lock(errors)).trim().to_string();
    let mut shared = lock(shared);
    if shared.ended.is_none() {
        shared.ended = Some(match shared.ready {
            true => Ended::Lost,
            false => Ended::Refused { said },
        });
    }
    shared.routes.clear();
}

fn spawned(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
        .map_err(|e| format!("the Vault relay couldn't be started: {e}"))
}

fn attach(mut child: Child) -> Result<Link, String> {
    let (Some(input), Some(output), Some(errors)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        return Err("the Vault relay has no streams".into());
    };
    let (lines, queued) = mpsc::channel();
    let link = Link {
        input: Mutex::new(Some(lines)),
        shared: Arc::default(),
        child: Arc::new(Mutex::new(child)),
    };
    let (ended, rest) = mpsc::channel::<()>();
    let text: Arc<Mutex<Vec<u8>>> = Arc::default();
    spawned("relay-asks", move || tell(input, queued))?;
    let (kept, done) = (text.clone(), ended.clone());
    spawned("relay-errors", move || {
        keep(errors, &kept);
        drop(done);
    })?;
    let (heard, killed) = (link.shared.clone(), link.child.clone());
    spawned("relay-answers", move || {
        hear(output, &heard, &killed);
        let _ = ended.send(());
    })?;
    let (shared, watched) = (link.shared.clone(), link.child.clone());
    spawned("relay-watch", move || watch(&watched, rest, &text, &shared))?;
    Ok(link)
}

#[derive(Default)]
struct State {
    link: Option<Arc<Link>>,
    refused: Option<String>,
    was_ready: bool,
    exit: Option<i32>,
}

pub struct RelayStream {
    command: Vec<OsString>,
    folder: PathBuf,
    label: String,
    state: Mutex<State>,
    next: AtomicU64,
    margin: Duration,
    exit_of: ExitOf,
}

type Cache = Mutex<Vec<(RelayAsk, Weak<RelayStream>)>>;

static SHARED: Cache = Mutex::new(Vec::new());

impl RelayStream {
    pub fn new(program: PathBuf, ask: &RelayAsk, exit_of: ExitOf) -> RelayStream {
        let program = program.into_os_string();
        let mut command: Vec<OsString> = vec![program.clone()];
        command.extend(["secret", "--live", "--json"].map(OsString::from));
        command.push(ask.entries.join(",").into());
        command.extend(["--".into(), program, "agent".into(), COMMAND.into()]);
        command.push(ask.origin.clone().into());
        command.extend(["--fill".into(), ask.vars.join(",").into()]);
        if ask.allow_plain {
            command.push("--allow-plain".into());
        }
        RelayStream {
            command,
            folder: ask.folder.clone(),
            label: ask.entries.join(", "),
            state: Mutex::default(),
            next: AtomicU64::new(1),
            margin: MARGIN,
            exit_of,
        }
    }

    pub fn shared(program: PathBuf, ask: &RelayAsk, exit_of: ExitOf) -> Arc<RelayStream> {
        let mut cache = lock(&SHARED);
        cache.retain(|(_, held)| held.strong_count() > 0);
        let found = cache.iter().find(|(held, _)| held == ask);
        if let Some(found) = found.and_then(|(_, held)| held.upgrade()) {
            return found;
        }
        let made = Arc::new(RelayStream::new(program, ask, exit_of));
        cache.push((ask.clone(), Arc::downgrade(&made)));
        made
    }

    fn start(&self) -> Result<Arc<Link>, String> {
        let (program, args) = self.command.split_first().ok_or("no relay command")?;
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if self.folder.is_dir() {
            command.current_dir(&self.folder);
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0200);
        let child = command
            .spawn()
            .map_err(|e| format!("the Vault relay couldn't be started: {e}"))?;
        attach(child).map(Arc::new)
    }

    fn link(&self) -> Result<Arc<Link>, String> {
        let mut state = lock(&self.state);
        if let Some(refused) = &state.refused {
            return Err(refused.clone());
        }
        if let Some(link) = state.link.clone() {
            let (ready, ended) = link.state();
            state.was_ready |= ready;
            match ended {
                None => return Ok(link),
                Some(Ended::Lost) => state.link = None,
                Some(ended) => return Err(self.over(&mut state, &link, ended)),
            }
        }
        let link = self.start()?;
        state.link = Some(link.clone());
        Ok(link)
    }

    fn over(&self, state: &mut State, link: &Arc<Link>, ended: Ended) -> String {
        if state.link.as_ref().is_some_and(|l| Arc::ptr_eq(l, link)) {
            state.link = None;
        }
        match ended {
            Ended::Refused { said } => self.turned_away(state, said),
            Ended::Lost => closed_message().to_string(),
            Ended::Broken => {
                state.refused = Some(BROKEN.into());
                BROKEN.into()
            }
        }
    }

    fn turned_away(&self, state: &mut State, said: String) -> String {
        let told = why(&said);
        let exit = told.as_ref().and_then(|why| (self.exit_of)(&why.reason));
        let not_running = exit == Some(NOT_RUNNING_EXIT);
        if state.was_ready && not_running {
            return not_connected_message().to_string();
        }
        let why = match &told {
            Some(why) => why.message.as_str(),
            None if said.is_empty() => "Notchling didn't start the request.",
            None => said.as_str(),
        };
        let refused = format!("The Vault entry {} wasn't given out: {why}", self.label);
        state.exit = exit;
        if !not_running {
            state.refused = Some(refused.clone());
        }
        refused
    }

    fn ready(&self, cancel: &AtomicBool) -> Result<Arc<Link>, String> {
        let link = self.link()?;
        loop {
            let (ready, ended) = link.state();
            if ready {
                let mut state = lock(&self.state);
                state.was_ready = true;
                state.exit = None;
            }
            match ended {
                Some(ended) => return Err(self.over(&mut lock(&self.state), &link, ended)),
                None if ready => return Ok(link),
                None => {}
            }
            if cancel.load(Ordering::SeqCst) {
                return Err("cancelled".into());
            }
            std::thread::sleep(TICK);
        }
    }

    fn send(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Option<Instant>,
    ) -> Result<StreamResponse, String> {
        if request.trust != Trust::System {
            return Err("the Vault relay needs system TLS trust".into());
        }
        origin(&request.url)?;
        let body = match &request.body {
            Some(body) => Some(
                String::from_utf8(body.clone())
                    .map_err(|_| "the Vault relay only sends text".to_string())?,
            ),
            None => None,
        };
        let left = deadline.map(|end| end.saturating_duration_since(Instant::now()));
        if cancel.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let link = self.ready(&cancel)?;
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (route, answers) = mpsc::channel();
        {
            let mut shared = lock(&link.shared);
            if shared.ended.is_some() {
                return Err(closed_message().to_string());
            }
            shared.routes.insert(id, route);
        }
        let millis = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        let open = Open {
            method: request.method.to_string(),
            url: request.url.clone(),
            headers: request.headers.clone(),
            body,
            connect_ms: millis(request.connect_timeout),
            idle_ms: millis(request.idle_timeout),
            deadline_ms: left.map(millis),
        };
        let asked = Asked {
            id,
            open: Some(open),
            cancel: false,
        };
        let idle = request.idle_timeout.saturating_add(self.margin);
        let end = Instant::now().checked_add(idle.saturating_add(request.connect_timeout));
        if !link.say(&asked) {
            link.forget(id);
            return Err(closed_message().to_string());
        }
        let head = loop {
            if cancel.load(Ordering::SeqCst) {
                link.cancel(id);
                return Err("cancelled".into());
            }
            match answers.recv_timeout(TICK) {
                Ok(said) => break said,
                Err(RecvTimeoutError::Timeout) if end.is_some_and(|end| Instant::now() >= end) => {
                    link.cancel(id);
                    return Err(timed_out_message().to_string());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(closed_message().to_string()),
            }
        };
        if let Some(error) = head.error {
            link.forget(id);
            return Err(error);
        }
        let Some(status) = head.status else {
            link.cancel(id);
            return Err(closed_message().to_string());
        };
        Ok(StreamResponse {
            status,
            headers: head.headers.unwrap_or_default(),
            body: Box::new(Body {
                link,
                id,
                answers,
                cancel,
                held: VecDeque::new(),
                done: false,
                idle,
            }),
        })
    }
}

impl HttpStream for RelayStream {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        self.send(request, cancel, None)
    }

    fn open_by(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
        deadline: Instant,
    ) -> Result<StreamResponse, String> {
        self.send(request, cancel, Some(deadline))
    }

    fn refused_exit(&self) -> Option<i32> {
        lock(&self.state).exit
    }
}

struct Body {
    link: Arc<Link>,
    id: u64,
    answers: Receiver<Said>,
    cancel: Arc<AtomicBool>,
    held: VecDeque<u8>,
    done: bool,
    idle: Duration,
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        use std::io::{Error, ErrorKind};
        if out.is_empty() {
            return Ok(0);
        }
        let mut end = Instant::now().checked_add(self.idle);
        loop {
            if !self.held.is_empty() {
                return self.held.read(out);
            }
            if self.done {
                return Ok(0);
            }
            if self.cancel.load(Ordering::SeqCst) {
                return Err(cancelled_error());
            }
            let said = match self.answers.recv_timeout(TICK) {
                Ok(said) => {
                    end = Instant::now().checked_add(self.idle);
                    said
                }
                Err(RecvTimeoutError::Timeout) if end.is_some_and(|end| Instant::now() >= end) => {
                    self.link.cancel(self.id);
                    return Err(stalled_error());
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::new(ErrorKind::UnexpectedEof, CUT))
                }
            };
            if let Some(error) = said.error {
                let kind = match said.timeout {
                    true => ErrorKind::TimedOut,
                    false => ErrorKind::UnexpectedEof,
                };
                return Err(Error::new(kind, error));
            }
            if let Some(data) = said.data {
                self.held.extend(data.into_bytes());
            }
            if let Some(bytes) = said.bytes {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(bytes)
                    .map_err(|_| Error::new(ErrorKind::InvalidData, CUT))?;
                self.held.extend(bytes);
            }
            self.done |= said.end;
        }
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if self.done {
            self.link.forget(self.id);
        } else {
            self.link.cancel(self.id);
        }
    }
}

#[cfg(all(test, unix))]
#[path = "client_tests.rs"]
mod tests;
