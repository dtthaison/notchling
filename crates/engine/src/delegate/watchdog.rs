use super::deps::Deps;
use super::outcome::Outcome;
use crate::tools::acp::process::Killer;
use crate::tools::acp::{Output, Spawned, Spawner as AcpSpawner};
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{Next, SpawnError, Stream, ToolProcess, ToolSpawner};
use calls::Call;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[path = "watchdog_calls.rs"]
pub mod calls;
#[path = "watchdog_cpu.rs"]
pub mod cpu;

pub const STALLED: &str = "stalled";
pub const DEFAULT_STALL_MINUTES: u64 = 10;
pub const TICK: Duration = Duration::from_secs(1);
pub const CPU_WINDOW: Duration = Duration::from_secs(60);
pub const CPU_FLOOR: Duration = Duration::from_secs(1);
const MAX_OPEN: usize = 256;

pub trait Clock: Send + Sync {
    fn now(&self) -> Duration;
}

pub trait Cpu: Send + Sync {
    fn used(&self, roots: &[u32]) -> Option<Duration>;
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub enum Held {
    Tool(Arc<dyn ToolProcess>),
    Acp(Arc<dyn Killer>),
}

impl Held {
    fn group(&self) -> bool {
        match self {
            Held::Tool(p) => p.own_group(),
            Held::Acp(k) => k.group(),
        }
    }

    fn kill(&self) {
        match self {
            Held::Tool(p) => p.kill(),
            Held::Acp(k) => k.kill(),
        }
    }
}

pub struct RealClock(Instant);

impl RealClock {
    pub fn new() -> RealClock {
        RealClock(Instant::now())
    }
}

impl Default for RealClock {
    fn default() -> RealClock {
        RealClock::new()
    }
}

impl Clock for RealClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

#[derive(Clone)]
pub struct Watch {
    pub stall: Option<Duration>,
    pub clock: Arc<dyn Clock>,
    pub tick: Duration,
    pub cpu: Arc<dyn Cpu>,
}

impl Watch {
    pub fn real(stall: Option<Duration>) -> Watch {
        Watch {
            stall,
            clock: Arc::new(RealClock::new()),
            tick: TICK,
            cpu: Arc::new(cpu::TreeCpu),
        }
    }

    pub fn dog(&self) -> Option<Arc<Watchdog>> {
        self.stall.filter(|s| !s.is_zero()).map(|stall| {
            Arc::new(Watchdog::new(stall, self.clock.clone()).with_cpu(self.cpu.clone()))
        })
    }
}

pub fn default_stall() -> Option<Duration> {
    Some(Duration::from_secs(DEFAULT_STALL_MINUTES * 60))
}

pub struct Watchdog {
    stall: Duration,
    clock: Arc<dyn Clock>,
    cpu: Option<Arc<dyn Cpu>>,
    last: Mutex<Option<Duration>>,
    quiet: Mutex<Option<Duration>>,
    open: Mutex<HashSet<String>>,
    pids: Mutex<Vec<u32>>,
    held: Mutex<Vec<Held>>,
    cpu_mark: Mutex<Option<(Duration, Duration)>>,
    ended: AtomicBool,
}

impl Watchdog {
    pub fn new(stall: Duration, clock: Arc<dyn Clock>) -> Watchdog {
        Watchdog {
            stall,
            clock,
            cpu: None,
            last: Mutex::new(None),
            quiet: Mutex::new(None),
            open: Mutex::new(HashSet::new()),
            pids: Mutex::new(Vec::new()),
            held: Mutex::new(Vec::new()),
            cpu_mark: Mutex::new(None),
            ended: AtomicBool::new(false),
        }
    }

    pub fn with_cpu(mut self, cpu: Arc<dyn Cpu>) -> Watchdog {
        self.cpu = Some(cpu);
        self
    }

    pub fn heard(&self) {
        *locked(&self.last) = Some(self.clock.now());
    }

    pub fn started(&self, pid: Option<u32>, held: Held) {
        if let Some(pid) = pid.filter(|pid| *pid > 1) {
            locked(&self.pids).push(pid);
        }
        locked(&self.held).push(held);
        self.heard();
        self.sample_cpu(self.clock.now());
    }

    pub fn saw(&self, calls: Vec<Call>) {
        let mut open = locked(&self.open);
        for call in calls {
            match call {
                Call::Open(id) if open.len() < MAX_OPEN => {
                    open.insert(id);
                }
                Call::Open(_) => {}
                Call::Close(id) => {
                    open.remove(&id);
                }
                Call::AllClosed => open.clear(),
            }
        }
    }

    pub fn open_calls(&self) -> usize {
        locked(&self.open).len()
    }

    fn sample_cpu(&self, now: Duration) {
        let Some(cpu) = &self.cpu else { return };
        let pids = locked(&self.pids).clone();
        if pids.is_empty() {
            return;
        }
        let mut mark = locked(&self.cpu_mark);
        if mark.is_some_and(|(at, _)| now.saturating_sub(at) < CPU_WINDOW) {
            return;
        }
        let Some(used) = cpu.used(&pids) else { return };
        if mark.is_some_and(|(_, before)| used.saturating_sub(before) >= CPU_FLOOR) {
            self.heard();
        }
        *mark = Some((now, used));
    }

    pub fn check(&self) -> Option<Duration> {
        if self.stall.is_zero() || locked(&self.last).is_none() {
            return None;
        }
        let now = self.clock.now();
        if !locked(&self.open).is_empty() {
            self.heard();
            return None;
        }
        self.sample_cpu(now);
        let last = (*locked(&self.last))?;
        let quiet = now.saturating_sub(last);
        if quiet < self.stall {
            return None;
        }
        Some(*locked(&self.quiet).get_or_insert(quiet))
    }

    pub fn stalled(&self) -> Option<Duration> {
        *locked(&self.quiet)
    }

    pub fn end(&self) {
        self.ended.store(true, Ordering::SeqCst);
    }

    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    pub fn end_all(&self) -> bool {
        let held = locked(&self.held);
        let clean = !held.is_empty() && held.iter().all(Held::group);
        for process in held.iter() {
            process.kill();
        }
        clean
    }
}

const JOIN_LIMIT: Duration = Duration::from_secs(5);

pub struct Guard {
    dog: Arc<Watchdog>,
    done: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.dog.end();
        drop(self.done.take());
        if let Some(thread) = self.thread.take() {
            let deadline = Instant::now() + JOIN_LIMIT;
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

pub fn guard(
    dog: Arc<Watchdog>,
    parent: Arc<AtomicBool>,
    attempt: Arc<AtomicBool>,
    tick: Duration,
) -> Guard {
    let (done, finished) = channel::<()>();
    let watched = dog.clone();
    let thread = std::thread::spawn(move || loop {
        if parent.load(Ordering::SeqCst) || watched.check().is_some() {
            attempt.store(true, Ordering::SeqCst);
        }
        match finished.recv_timeout(tick) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    });
    Guard {
        dog,
        done: Some(done),
        thread: Some(thread),
    }
}

pub fn watched(deps: &Deps, dog: &Arc<Watchdog>, tick: Duration) -> (Deps, Guard) {
    let mut scoped = deps.clone();
    let attempt = Arc::new(AtomicBool::new(deps.stop.load(Ordering::SeqCst)));
    scoped.stop = attempt.clone();
    let waiting = dog.clone();
    scoped.heard = Some(Arc::new(move || waiting.heard()));
    scoped.codex = Arc::new(Heard {
        inner: deps.codex.clone(),
        dog: dog.clone(),
    });
    scoped.claude = Arc::new(Heard {
        inner: deps.claude.clone(),
        dog: dog.clone(),
    });
    scoped.agy = Arc::new(HeardAcp {
        inner: deps.agy.clone(),
        dog: dog.clone(),
        tick,
    });
    let guard = guard(dog.clone(), deps.stop.clone(), attempt, tick);
    (scoped, guard)
}

pub fn mark(outcome: &mut Outcome, quiet: Duration) {
    let minutes = quiet.as_secs() / 60;
    outcome.error = Some(crate::words::delegate::stalled(&minutes.to_string()));
    outcome.code = Some(STALLED.into());
    outcome.timed_out = false;
    outcome.wrapped_up = false;
    outcome.quiet_secs = Some(quiet.as_secs());
}

struct Heard {
    inner: Arc<dyn ToolSpawner>,
    dog: Arc<Watchdog>,
}

impl ToolSpawner for Heard {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        let inner = self.inner.spawn(spec)?;
        self.dog.started(inner.pid(), Held::Tool(inner.clone()));
        Ok(Arc::new(HeardProcess {
            inner,
            dog: self.dog.clone(),
        }))
    }
}

struct HeardProcess {
    inner: Arc<dyn ToolProcess>,
    dog: Arc<Watchdog>,
}

impl ToolProcess for HeardProcess {
    fn next(&self) -> Next {
        let next = self.inner.next();
        if let Next::Line(line) = &next {
            if matches!(line.stream, Stream::Out) && !line.text.trim().is_empty() {
                self.dog.heard();
                self.dog.saw(calls::tool_line(&line.text));
            }
        }
        next
    }

    fn own_group(&self) -> bool {
        self.inner.own_group()
    }

    fn interrupt(&self) {
        self.inner.interrupt();
    }

    fn terminate(&self) {
        self.inner.terminate();
    }

    fn kill(&self) {
        self.inner.kill();
    }

    fn pid(&self) -> Option<u32> {
        self.inner.pid()
    }
}

struct HeardAcp {
    inner: Arc<dyn AcpSpawner>,
    dog: Arc<Watchdog>,
    tick: Duration,
}

impl HeardAcp {
    fn relay(&self, spawned: Spawned) -> Spawned {
        self.dog
            .started(spawned.process.pid(), Held::Acp(spawned.process.killer()));
        let (tx, rx) = channel::<Output>();
        let dog = self.dog.clone();
        let tick = self.tick;
        let from = spawned.output;
        std::thread::spawn(move || loop {
            if dog.ended() {
                return;
            }
            let out = match from.recv_timeout(tick) {
                Ok(out) => out,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Output::Line(line) = &out {
                dog.heard();
                dog.saw(calls::acp_line(line));
            }
            if tx.send(out).is_err() {
                return;
            }
        });
        Spawned {
            process: spawned.process,
            output: rx,
        }
    }
}

impl AcpSpawner for HeardAcp {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        self.inner
            .spawn(program, args, folder)
            .map(|s| self.relay(s))
    }

    fn spawn_with_env(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        env: &[(String, String)],
    ) -> Result<Spawned, String> {
        self.inner
            .spawn_with_env(program, args, folder, env)
            .map(|s| self.relay(s))
    }

    fn spawn_while(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Spawned, String> {
        self.inner
            .spawn_while(program, args, folder, wanted)
            .map(|s| self.relay(s))
    }
}

#[cfg(test)]
#[path = "watchdog_tests.rs"]
mod tests;
