use super::chrome_store::ChromeStore;
use super::events::{parse_line, Event};
use super::history::SyncBack;
use super::plan::{failure_of, turn_spec, Pick, Turn, TurnSpec};
use super::process::{Next, Stream, ToolProcess, ToolSpawner};
use super::turn_lane::{LaneGuard, LaneIssue, TurnAccount, TurnLanes};
use super::writer::{self, LockError};
use crate::delegate::quota::{self, Detected};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MAX_RUNNING: usize = 8;

pub const ANNOUNCE_WAIT: Duration = Duration::from_secs(180);
const SETTLE_WAIT: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(250);
const GAVE_UP: &str = "Notchling stopped this turn before Codex answered. Send your message again.";

#[derive(Clone, Debug)]
pub struct Request {
    pub text: String,
    pub session: Option<String>,
    pub folder: String,
    pub pick: Pick,
    pub chrome: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEvent {
    Started {
        session: String,
    },
    Queued {
        session: String,
        waiting: usize,
    },
    Ended {
        session: Option<String>,
        failure: Option<String>,
    },
}

pub trait TurnSink: Send + Sync {
    fn event(&self, event: TurnEvent);
}

pub type MayStart = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    Started { session: String },
    Queued { session: String, waiting: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    TooMany,
    Spawn(String),
    NotStarted(String),
    TurnNotStarted,
    NotAllowed,
    Busy,
    Cut,
    Account(LaneIssue),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::TooMany => write!(f, "{MAX_RUNNING} Codex turns are running already"),
            SendError::Spawn(why) => f.write_str(why),
            SendError::NotStarted(why) => f.write_str(why),
            SendError::TurnNotStarted => f.write_str("missing turn.started event"),
            SendError::NotAllowed => f.write_str("Codex turns may not start right now"),
            SendError::Busy => f.write_str("a Codex turn is running"),
            SendError::Cut => f.write_str("the Codex turn was stopped as it started"),
            SendError::Account(issue) => std::fmt::Display::fmt(issue, f),
        }
    }
}

impl std::error::Error for SendError {}

struct Live {
    process: Arc<dyn ToolProcess>,
    folder: String,
    stopped: Arc<AtomicBool>,
    private_lease: bool,
}

struct Waiting {
    text: String,
    pick: Pick,
    folder: String,
}

#[derive(Default)]
struct State {
    running: HashMap<String, Live>,
    reserved: HashMap<String, String>,
    reserved_private: HashSet<String>,
    moving: HashSet<String>,
    outbox: HashMap<String, VecDeque<Waiting>>,
    chrome_choice: HashMap<String, bool>,
    active: usize,
}

impl State {
    fn has_private(&self) -> bool {
        !self.reserved_private.is_empty() || self.running.values().any(|live| live.private_lease)
    }
}

struct Inner {
    spawner: Arc<dyn ToolSpawner>,
    codex: Mutex<PathBuf>,
    path: Mutex<Option<String>>,
    home: OnceLock<PathBuf>,
    sink: Arc<dyn TurnSink>,
    network: AtomicBool,
    chrome: AtomicBool,
    chrome_store: OnceLock<ChromeStore>,
    announce_ms: AtomicU64,
    settle_ms: AtomicU64,
    closing: AtomicBool,
    may_start: OnceLock<MayStart>,
    lanes: OnceLock<Arc<dyn TurnLanes>>,
    state: Mutex<State>,
    idle_cv: Condvar,
}

#[derive(Clone)]
pub struct CodexRuns {
    inner: Arc<Inner>,
}

type Told = Result<String, SendError>;
type Announce = Sender<Told>;

struct Begun {
    process: Arc<dyn ToolProcess>,
    cut: bool,
    stopped: Arc<AtomicBool>,
    gave_up: Arc<AtomicBool>,
}

impl Begun {
    fn unless_stopped(&self, error: SendError) -> SendError {
        match self.stopped.load(Ordering::SeqCst) {
            true => SendError::Cut,
            false => error,
        }
    }
}

fn millis(wait: Duration) -> u64 {
    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
thread_local! {
    pub(super) static NO_FOLLOW_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn spawn_follow(follow: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    #[cfg(test)]
    if NO_FOLLOW_THREAD.with(std::cell::Cell::get) {
        return Err(std::io::Error::other("no thread"));
    }
    std::thread::Builder::new()
        .name("codex-turn".into())
        .spawn(follow)
        .map(|_| ())
}

impl CodexRuns {
    pub fn new(
        spawner: Arc<dyn ToolSpawner>,
        codex: PathBuf,
        path: Option<String>,
        sink: Arc<dyn TurnSink>,
    ) -> CodexRuns {
        CodexRuns {
            inner: Arc::new(Inner {
                spawner,
                codex: Mutex::new(codex),
                path: Mutex::new(path),
                home: OnceLock::new(),
                sink,
                network: AtomicBool::new(true),
                chrome: AtomicBool::new(false),
                chrome_store: OnceLock::new(),
                announce_ms: AtomicU64::new(millis(ANNOUNCE_WAIT)),
                settle_ms: AtomicU64::new(millis(SETTLE_WAIT)),
                closing: AtomicBool::new(false),
                may_start: OnceLock::new(),
                lanes: OnceLock::new(),
                state: Mutex::new(State::default()),
                idle_cv: Condvar::new(),
            }),
        }
    }

    pub fn set_network(&self, on: bool) {
        self.inner.network.store(on, Ordering::SeqCst);
    }

    pub fn set_chrome(&self, on: bool) {
        self.inner.chrome.store(on, Ordering::SeqCst);
    }

    pub fn chrome_default(&self) -> bool {
        self.inner.chrome.load(Ordering::SeqCst)
    }

    pub fn attach_chrome_store(&self, store: ChromeStore) {
        let saved = store.load();
        if self.inner.chrome_store.set(store).is_ok() {
            self.state().chrome_choice.extend(saved.sessions);
        }
    }

    pub fn set_session_chrome(&self, session: &str, on: bool) {
        self.state().chrome_choice.insert(session.to_string(), on);
        if let Some(store) = self.inner.chrome_store.get() {
            store.update(|saved| saved.set(session, on));
        }
    }

    pub fn chrome_choice(&self, session: &str) -> Option<bool> {
        self.state().chrome_choice.get(session).copied()
    }

    pub fn chrome_on(&self, session: &str) -> bool {
        self.chrome_choice(session)
            .unwrap_or_else(|| self.chrome_default())
    }

    pub fn carry_chrome(&self, from: &str, to: &str) {
        if let Some(on) = self.chrome_choice(from) {
            self.set_session_chrome(to, on);
        }
    }

    pub fn set_command(&self, codex: PathBuf, path: Option<String>) {
        *self.inner.codex.lock().unwrap_or_else(|e| e.into_inner()) = codex;
        *self.inner.path.lock().unwrap_or_else(|e| e.into_inner()) = path;
    }

    pub fn set_codex_home(&self, home: PathBuf) {
        let _ = self.inner.home.set(home);
    }

    pub fn set_announce_wait(&self, wait: Duration) {
        self.inner.announce_ms.store(millis(wait), Ordering::SeqCst);
    }

    pub fn set_settle_wait(&self, wait: Duration) {
        self.inner.settle_ms.store(millis(wait), Ordering::SeqCst);
    }

    pub fn stop_waiting(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
    }

    pub fn set_may_start(&self, may_start: MayStart) {
        let _ = self.inner.may_start.set(may_start);
    }

    pub fn set_lanes(&self, lanes: Arc<dyn TurnLanes>) {
        let _ = self.inner.lanes.set(lanes);
    }

    pub fn close_and_wait(&self, wait: Duration) {
        self.stop_waiting();
        self.stop_all();
        let until = Instant::now() + wait;
        let kill_at = Instant::now() + wait / 2;
        let mut killed = false;
        let mut state = self.state();
        while state.has_private() {
            let now = Instant::now();
            let Some(left) = until.checked_duration_since(now) else {
                break;
            };
            if !killed && now >= kill_at {
                killed = true;
                let processes: Vec<Arc<dyn ToolProcess>> = state
                    .running
                    .values()
                    .filter(|live| live.private_lease)
                    .map(|live| live.process.clone())
                    .collect();
                drop(state);
                for process in processes {
                    process.kill();
                }
                state = self.state();
                continue;
            }
            let step = if killed {
                left
            } else {
                kill_at.saturating_duration_since(now).min(left)
            };
            let (next, _) = self
                .inner
                .idle_cv
                .wait_timeout(state, step)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
        }
    }

    fn send_error_text(&self, error: &SendError) -> String {
        match error {
            SendError::Account(issue) => self
                .inner
                .lanes
                .get()
                .map_or_else(|| issue.to_string(), |lanes| lanes.issue_message(*issue)),
            other => other.to_string(),
        }
    }

    fn conflict_text(&self) -> String {
        self.inner.lanes.get().map_or_else(
            || LaneIssue::HistoryConflict.to_string(),
            |lanes| lanes.conflict_message(),
        )
    }

    fn pending_text(&self) -> String {
        self.inner.lanes.get().map_or_else(
            || "history_pending".to_string(),
            |lanes| lanes.pending_message(),
        )
    }

    fn unchanged_text(&self) -> String {
        self.inner.lanes.get().map_or_else(
            || "history_unchanged".to_string(),
            |lanes| lanes.unchanged_message(),
        )
    }

    fn recover_lane_files(
        &self,
        lanes: &dyn TurnLanes,
        session: &str,
        guard: &mut LaneGuard,
    ) -> Result<(), SendError> {
        let Some(shared_home) = self.inner.home.get() else {
            return Ok(());
        };
        let homes = lanes.lane_homes();
        if homes.is_empty() {
            return Ok(());
        }
        match super::history::bring_home(shared_home, &homes, session) {
            Ok(SyncBack::Conflict) => {
                guard.set_prior_conflict(true);
                Ok(())
            }
            Ok(SyncBack::Deferred) | Err(super::history::StageError::Locked) => {
                Err(SendError::Account(LaneIssue::OpenElsewhere))
            }
            Ok(SyncBack::Io) | Err(_) => Err(SendError::Account(LaneIssue::Unavailable)),
            Ok(_) => Ok(()),
        }
    }

    fn acquire_lane(&self, session: Option<&str>) -> Result<LaneGuard, SendError> {
        let (Some(session), Some(lanes)) = (session, self.inner.lanes.get()) else {
            return Ok(LaneGuard::none());
        };
        match lanes.acquire(session) {
            Ok(TurnAccount::Default | TurnAccount::Active) => {
                let mut guard = LaneGuard::none();
                self.recover_lane_files(lanes.as_ref(), session, &mut guard)?;
                Ok(guard)
            }
            Ok(TurnAccount::Private(lease)) => {
                let mut guard = LaneGuard::private(lease);
                guard.set_session(session.to_string());
                if let Some(shared_home) = self.inner.home.get() {
                    match writer::lock(shared_home, session) {
                        Ok(Some(lock)) => guard.set_session_lock(lock),
                        Ok(None) => {}
                        Err(LockError::Taken) => {
                            return Err(SendError::Account(LaneIssue::OpenElsewhere));
                        }
                        Err(LockError::Io) => {
                            return Err(SendError::Account(LaneIssue::Unavailable));
                        }
                    }
                }
                self.recover_lane_files(lanes.as_ref(), session, &mut guard)?;
                if !guard.shared_sessions() {
                    let shared_home = self
                        .inner
                        .home
                        .get()
                        .ok_or(SendError::Account(LaneIssue::Unavailable))?;
                    let lane_home = guard
                        .home()
                        .ok_or(SendError::Account(LaneIssue::Unavailable))?;
                    if writer::locked(lane_home, session) {
                        return Err(SendError::Account(LaneIssue::OpenElsewhere));
                    }
                    let staged = super::history::stage_session(shared_home, lane_home, session)
                        .map_err(|err| match err {
                            super::history::StageError::Conflict => {
                                SendError::Account(LaneIssue::HistoryConflict)
                            }
                            _ => SendError::Account(LaneIssue::Unavailable),
                        })?;
                    guard.set_staged(staged);
                }
                Ok(guard)
            }
            Err(issue) => Err(SendError::Account(issue)),
        }
    }

    fn may_start(&self) -> bool {
        self.inner.may_start.get().is_none_or(|may| may())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn running(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.state().running.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn processes(&self) -> Vec<(String, u32)> {
        self.state()
            .running
            .iter()
            .filter_map(|(id, live)| Some((id.clone(), live.process.pid()?)))
            .collect()
    }

    pub fn is_running(&self, session: &str) -> bool {
        let state = self.state();
        state.running.contains_key(session) || state.reserved.contains_key(session)
    }

    pub fn waiting(&self, session: &str) -> usize {
        self.state().outbox.get(session).map_or(0, VecDeque::len)
    }

    pub fn active(&self) -> usize {
        self.state().active
    }

    pub fn send(&self, request: Request) -> Result<Sent, SendError> {
        self.start(request, true)
    }

    pub fn send_if_idle(&self, request: Request) -> Result<Sent, SendError> {
        self.start(request, false)
    }

    fn start(&self, request: Request, queue_busy: bool) -> Result<Sent, SendError> {
        let session = request.session.as_deref();
        {
            let mut state = self.state();
            if !self.may_start() {
                return Err(SendError::NotAllowed);
            }
            if session.is_some_and(|id| state.moving.contains(id)) {
                return Err(SendError::Busy);
            }
            if let Some(session) = session
                .filter(|&id| state.running.contains_key(id) || state.reserved.contains_key(id))
            {
                if !queue_busy {
                    return Err(SendError::Busy);
                }
                let folder = if request.folder.is_empty() {
                    let live = state.running.get(session).map(|live| live.folder.clone());
                    live.or_else(|| state.reserved.get(session).cloned())
                        .unwrap_or_default()
                } else {
                    request.folder
                };
                let session = session.to_string();
                let queue = state.outbox.entry(session.clone()).or_default();
                queue.push_back(Waiting {
                    text: request.text,
                    pick: request.pick,
                    folder,
                });
                let waiting = queue.len();
                drop(state);
                self.inner.sink.event(TurnEvent::Queued {
                    session: session.clone(),
                    waiting,
                });
                return Ok(Sent::Queued { session, waiting });
            }
            if state.active >= MAX_RUNNING {
                return Err(SendError::TooMany);
            }
            state.active += 1;
            if let Some(session) = session {
                state
                    .reserved
                    .insert(session.to_string(), request.folder.clone());
            }
        }
        let (tx, rx) = channel();
        let announce = (session.is_none() || !queue_busy).then_some(tx);
        let begun = match self.begin(&request, session, announce) {
            Ok(begun) => begun,
            Err(e) => {
                let mut state = self.state();
                if let Some(session) = session {
                    state.reserved.remove(session);
                    state.reserved_private.remove(session);
                }
                state.active -= 1;
                if state.active == 0 || !state.has_private() {
                    self.inner.idle_cv.notify_all();
                }
                return Err(e);
            }
        };
        if let Some(session) = session {
            if queue_busy {
                return Ok(Sent::Started {
                    session: session.to_string(),
                });
            }
            if begun.cut {
                return Err(SendError::Cut);
            }
        }
        let started = |session| Sent::Started { session };
        if let Some(told) = self.announced(&rx) {
            return told.map(started).map_err(|e| begun.unless_stopped(e));
        }
        begun.gave_up.store(true, Ordering::SeqCst);
        begun.process.interrupt();
        let settle = Duration::from_millis(self.inner.settle_ms.load(Ordering::SeqCst));
        let late = rx.recv_timeout(settle);
        if late.is_err() {
            begun.process.kill();
        }
        match (late, session) {
            (Ok(Ok(session)), None) => Ok(started(session)),
            (_, None) => Err(SendError::NotStarted(
                "Codex didn't name the session in time".to_string(),
            )),
            (_, Some(_)) => Err(SendError::Cut),
        }
    }

    fn announced(&self, rx: &Receiver<Told>) -> Option<Told> {
        let wait = Duration::from_millis(self.inner.announce_ms.load(Ordering::SeqCst));
        let began = Instant::now();
        while !self.inner.closing.load(Ordering::SeqCst) {
            let Some(left) = wait.checked_sub(began.elapsed()) else {
                break;
            };
            match rx.recv_timeout(left.min(LOOK_EVERY)) {
                Ok(told) => return Some(told),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        rx.try_recv().ok()
    }

    fn spec_for(
        &self,
        request: &Request,
        session: Option<&str>,
        lane_home: Option<&Path>,
        keep_fd: Option<i32>,
    ) -> TurnSpec {
        let codex = self.inner.codex.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.inner.path.lock().unwrap_or_else(|e| e.into_inner());
        let chrome = request.chrome.unwrap_or_else(|| {
            session.map_or_else(|| self.chrome_default(), |id| self.chrome_on(id))
        });
        let mut spec = turn_spec(
            &codex,
            &Turn {
                prompt: &request.text,
                session,
                folder: &request.folder,
                pick: &request.pick,
                network: self.inner.network.load(Ordering::SeqCst),
                chrome,
                codex_home: lane_home.or_else(|| self.inner.home.get().map(PathBuf::as_path)),
            },
            path.as_deref(),
        );
        spec.keep_fd = keep_fd;
        spec
    }

    fn begin(
        &self,
        request: &Request,
        session: Option<&str>,
        announce: Option<Announce>,
    ) -> Result<Begun, SendError> {
        if !self.may_start() {
            return Err(SendError::NotAllowed);
        }
        let lane = self.acquire_lane(session)?;
        let private_lease = lane.home().is_some();
        if private_lease {
            if let Some(session) = session {
                self.state().reserved_private.insert(session.to_string());
            }
        }
        let spec = self.spec_for(request, session, lane.home(), lane.keep_fd());
        if let (Some(id), Some(on)) = (session, request.chrome) {
            self.set_session_chrome(id, on);
        }
        let chrome = request.chrome;
        let model = request.pick.model.clone();
        let (hand, take) = channel::<(Arc<dyn ToolProcess>, LaneGuard)>();
        let runs = self.clone();
        let owner = session.map(String::from);
        let folder = request.folder.clone();
        let gave_up = Arc::new(AtomicBool::new(false));
        let given_up = gave_up.clone();
        spawn_follow(move || {
            if let Ok(process) = take.recv() {
                let (process, lane) = process;
                runs.follow(
                    process, owner, folder, announce, chrome, model, lane, &given_up,
                );
            }
        })
        .map_err(|e| SendError::Spawn(e.to_string()))?;
        let process = self
            .inner
            .spawner
            .spawn(&spec)
            .map_err(|e| SendError::Spawn(e.to_string()))?;
        if let Some(pid) = process.pid() {
            lane.note_child(pid);
        }
        let stopped = Arc::new(AtomicBool::new(false));
        if let Some(session) = session {
            let mut state = self.state();
            state.reserved.remove(session);
            state.reserved_private.remove(session);
            state.running.insert(
                session.to_string(),
                Live {
                    process: process.clone(),
                    folder: request.folder.clone(),
                    stopped: stopped.clone(),
                    private_lease,
                },
            );
        }
        let cut = !self.may_start();
        if cut {
            process.interrupt();
        }
        if let Some(session) = session {
            self.inner.sink.event(TurnEvent::Started {
                session: session.to_string(),
            });
        }
        let _ = hand.send((process.clone(), lane));
        Ok(Begun {
            process,
            cut,
            stopped,
            gave_up,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn follow(
        &self,
        mut process: Arc<dyn ToolProcess>,
        mut session: Option<String>,
        folder: String,
        mut announce: Option<Announce>,
        chrome: Option<bool>,
        mut model: Option<String>,
        mut lane: LaneGuard,
        gave_up: &AtomicBool,
    ) {
        loop {
            let mut last_error = String::new();
            let mut reported = false;
            let mut refused = None;
            let mut completed = false;
            let mut limit_hit: Option<Detected> = None;
            let exit = loop {
                match process.next() {
                    Next::Exited(info) => break info,
                    Next::Line(line) => match line.stream {
                        Stream::Err => {
                            if limit_hit.is_none() {
                                limit_hit = quota::detect(&line.text);
                            }
                            if !reported && line.text.contains("rror") {
                                last_error = line.text;
                            }
                        }
                        Stream::Out => match parse_line(&line.text) {
                            Event::ThreadStarted { thread_id } if session.is_none() => {
                                if let Some(on) = chrome {
                                    self.set_session_chrome(&thread_id, on);
                                }
                                self.state().running.insert(
                                    thread_id.clone(),
                                    Live {
                                        process: process.clone(),
                                        folder: folder.clone(),
                                        stopped: Arc::default(),
                                        private_lease: false,
                                    },
                                );
                                self.inner.sink.event(TurnEvent::Started {
                                    session: thread_id.clone(),
                                });
                                if let Some(tx) = announce.take() {
                                    let _ = tx.send(Ok(thread_id.clone()));
                                }
                                session = Some(thread_id);
                            }
                            Event::ThreadStarted { thread_id }
                                if session.as_deref().is_some_and(|old| old != thread_id) =>
                            {
                                if let Some(old) = &session {
                                    self.carry_chrome(old, &thread_id);
                                }
                                lane.note_thread(thread_id);
                            }
                            Event::TurnStarted => {
                                reported = false;
                                if let Some(session) = &session {
                                    if let Some(tx) = announce.take() {
                                        let _ = tx.send(Ok(session.clone()));
                                    }
                                }
                            }
                            Event::Failed {
                                message: Some(message),
                            } => {
                                if limit_hit.is_none() {
                                    limit_hit = quota::detect(&message);
                                }
                                if announce.is_some() && refused.is_none() {
                                    refused = Some(message.clone());
                                    process.interrupt();
                                }
                                last_error = message;
                                reported = true;
                            }
                            Event::TurnCompleted => {
                                reported = false;
                                completed = true;
                            }
                            Event::Item { kind, .. } if kind != "error" => reported = false,
                            _ => {}
                        },
                    },
                }
            };
            let refused = refused.filter(|_| announce.is_some());
            let mut failure = failure_of(&exit, &last_error).or(refused);
            if session.is_none() && failure.is_none() {
                failure = Some("Codex didn't start a session.".to_string());
            }
            if gave_up.swap(false, Ordering::SeqCst) && !completed && announce.is_none() {
                failure = failure
                    .filter(|_| reported)
                    .or_else(|| Some(GAVE_UP.to_string()));
            }
            if limit_hit.is_none() {
                limit_hit = failure.as_deref().and_then(quota::detect);
            }
            if !completed {
                if let Some(hit) = limit_hit {
                    lane.record_limit(model.as_deref(), hit);
                }
            }
            lane.set_completed(completed);
            let sync = lane.finish();
            let shut = self.inner.closing.load(Ordering::SeqCst) || !self.may_start();
            let stopped = shut || session.as_deref().is_some_and(|id| self.was_stopped(id));
            let extra = match sync {
                SyncBack::Conflict => Some(self.conflict_text()),
                SyncBack::Deferred | SyncBack::Io => Some(self.pending_text()),
                SyncBack::Unchanged if !stopped => Some(self.unchanged_text()),
                SyncBack::Clean | SyncBack::Updated | SyncBack::Unchanged => None,
            };
            let shown = match (failure.clone().filter(|_| !stopped), extra) {
                (Some(why), Some(note)) => Some(format!("{why} {note}")),
                (Some(why), None) => Some(why),
                (None, Some(note)) => Some(note),
                (None, None) => None,
            };
            let next = self.finish(session.as_deref());
            if let Some(tx) = announce.take() {
                let error = failure.map_or(SendError::TurnNotStarted, SendError::NotStarted);
                let _ = tx.send(Err(error));
            }
            self.inner.sink.event(TurnEvent::Ended {
                session: session.clone(),
                failure: shown,
            });
            let (Some(waiting), Some(id)) = (next, session.clone()) else {
                return;
            };
            let request = Request {
                text: waiting.text,
                session: Some(id.clone()),
                folder: waiting.folder,
                pick: waiting.pick,
                chrome: None,
            };
            let next_lane = match self.acquire_lane(Some(&id)) {
                Ok(next_lane) => next_lane,
                Err(why) => {
                    self.abort_restart(&id, &self.send_error_text(&why));
                    return;
                }
            };
            lane = next_lane;
            match self.restart(&request, &id, lane.home(), lane.keep_fd()) {
                Ok(next) => {
                    if let Some(pid) = next.pid() {
                        lane.note_child(pid);
                    }
                    model = request.pick.model;
                    process = next;
                    self.inner.sink.event(TurnEvent::Started { session: id });
                }
                Err(why) => {
                    let _ = lane.finish();
                    self.abort_restart(&id, &why);
                    return;
                }
            }
        }
    }

    fn abort_restart(&self, id: &str, why: &str) {
        let dropped = {
            let mut state = self.state();
            state.running.remove(id);
            state.active -= 1;
            if state.active == 0 || !state.has_private() {
                self.inner.idle_cv.notify_all();
            }
            state.outbox.remove(id).map_or(0, |q| q.len())
        };
        let more = if dropped > 0 {
            format!(" ({dropped} more waiting messages were dropped)")
        } else {
            String::new()
        };
        self.inner.sink.event(TurnEvent::Ended {
            session: Some(id.to_string()),
            failure: Some(format!("couldn't start the next message: {why}{more}")),
        });
    }

    fn was_stopped(&self, session: &str) -> bool {
        let state = self.state();
        let live = state.running.get(session);
        live.is_some_and(|live| live.stopped.load(Ordering::SeqCst))
    }

    fn finish(&self, session: Option<&str>) -> Option<Waiting> {
        let mut state = self.state();
        let allowed = self.may_start();
        if let Some(s) = session.filter(|_| !allowed) {
            state.outbox.remove(s);
        }
        let next = session.filter(|_| allowed).and_then(|s| {
            let queue = state.outbox.get_mut(s)?;
            let next = queue.pop_front();
            if queue.is_empty() {
                state.outbox.remove(s);
            }
            next
        });
        if next.is_none() {
            if let Some(s) = session {
                state.running.remove(s);
            }
            state.active -= 1;
            if state.active == 0 || !state.has_private() {
                self.inner.idle_cv.notify_all();
            }
        }
        next
    }

    fn restart(
        &self,
        request: &Request,
        session: &str,
        lane_home: Option<&Path>,
        keep_fd: Option<i32>,
    ) -> Result<Arc<dyn ToolProcess>, String> {
        let spec = self.spec_for(request, Some(session), lane_home, keep_fd);
        let process = self.inner.spawner.spawn(&spec).map_err(|e| e.to_string())?;
        self.state().running.insert(
            session.to_string(),
            Live {
                process: process.clone(),
                folder: request.folder.clone(),
                stopped: Arc::default(),
                private_lease: lane_home.is_some(),
            },
        );
        if !self.may_start() {
            process.interrupt();
        }
        Ok(process)
    }

    pub fn stop(&self, session: &str) -> bool {
        let process = self.state().running.get(session).map(|live| {
            live.stopped.store(true, Ordering::SeqCst);
            live.process.clone()
        });
        match process {
            Some(process) => {
                process.interrupt();
                true
            }
            None => false,
        }
    }

    pub fn stop_all(&self) {
        let processes: Vec<Arc<dyn ToolProcess>> = {
            let mut state = self.state();
            state.outbox.clear();
            let running = state.running.values();
            running
                .map(|live| {
                    live.stopped.store(true, Ordering::SeqCst);
                    live.process.clone()
                })
                .collect()
        };
        for process in processes {
            process.interrupt();
        }
    }

    pub fn forget(&self, session: &str) -> bool {
        self.state().outbox.remove(session);
        self.stop(session)
    }
}

#[path = "runs_move.rs"]
mod runs_move;
pub use runs_move::MoveGuard;

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "runs_lane_tests.rs"]
mod lane_tests;
