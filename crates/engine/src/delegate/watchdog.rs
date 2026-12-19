use super::deps::Deps;
use super::outcome::Outcome;
use crate::tools::acp::{Output, Spawned, Spawner as AcpSpawner};
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{Next, SpawnError, Stream, ToolProcess, ToolSpawner};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const STALLED: &str = "stalled";
pub const DEFAULT_STALL_MINUTES: u64 = 10;
pub const TICK: Duration = Duration::from_secs(1);

pub trait Clock: Send + Sync {
    fn now(&self) -> Duration;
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
}

impl Watch {
    pub fn real(stall: Option<Duration>) -> Watch {
        Watch {
            stall,
            clock: Arc::new(RealClock::new()),
            tick: TICK,
        }
    }

    pub fn dog(&self) -> Option<Arc<Watchdog>> {
        self.stall
            .filter(|s| !s.is_zero())
            .map(|stall| Arc::new(Watchdog::new(stall, self.clock.clone())))
    }
}

pub fn default_stall() -> Option<Duration> {
    Some(Duration::from_secs(DEFAULT_STALL_MINUTES * 60))
}

pub struct Watchdog {
    stall: Duration,
    clock: Arc<dyn Clock>,
    last: Mutex<Duration>,
    quiet: Mutex<Option<Duration>>,
}

impl Watchdog {
    pub fn new(stall: Duration, clock: Arc<dyn Clock>) -> Watchdog {
        let last = Mutex::new(clock.now());
        Watchdog {
            stall,
            clock,
            last,
            quiet: Mutex::new(None),
        }
    }

    pub fn heard(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = self.clock.now();
    }

    pub fn check(&self) -> Option<Duration> {
        if self.stall.is_zero() {
            return None;
        }
        let last = *self.last.lock().unwrap_or_else(|e| e.into_inner());
        let quiet = self.clock.now().saturating_sub(last);
        if quiet < self.stall {
            return None;
        }
        let mut kept = self.quiet.lock().unwrap_or_else(|e| e.into_inner());
        Some(*kept.get_or_insert(quiet))
    }

    pub fn stalled(&self) -> Option<Duration> {
        *self.quiet.lock().unwrap_or_else(|e| e.into_inner())
    }
}

const RELAY_TICK: Duration = Duration::from_secs(60);
const JOIN_LIMIT: Duration = Duration::from_secs(5);

pub struct Guard {
    done: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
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
    let thread = std::thread::spawn(move || loop {
        if parent.load(Ordering::SeqCst) {
            attempt.store(true, Ordering::SeqCst);
        }
        if dog.check().is_some() {
            attempt.store(true, Ordering::SeqCst);
        }
        match finished.recv_timeout(tick) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    });
    Guard {
        done: Some(done),
        thread: Some(thread),
    }
}

pub fn watched(deps: &Deps, dog: &Arc<Watchdog>, tick: Duration) -> (Deps, Guard) {
    let mut scoped = deps.clone();
    let attempt = Arc::new(AtomicBool::new(deps.stop.load(Ordering::SeqCst)));
    scoped.stop = attempt.clone();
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
    });
    let guard = guard(dog.clone(), deps.stop.clone(), attempt, tick);
    (scoped, guard)
}

pub fn mark(outcome: &mut Outcome, quiet: Duration) {
    let minutes = quiet.as_secs() / 60;
    outcome.error = Some(notchling_locale::delegate::stalled(&minutes.to_string()));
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
            }
        }
        next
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
}

impl HeardAcp {
    fn relay(&self, spawned: Spawned) -> Spawned {
        let (tx, rx) = channel::<Output>();
        let dog = self.dog.clone();
        let from = spawned.output;
        std::thread::spawn(move || loop {
            let out = match from.recv_timeout(RELAY_TICK) {
                Ok(out) => out,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if matches!(out, Output::Line(_)) {
                dog.heard();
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
