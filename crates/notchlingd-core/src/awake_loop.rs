use crate::acting_ops::Room;
use crate::agy_ops::AgyOps;
use crate::codex_ops::CodexOps;
use crate::layout::Layout;
use notchling_engine::awake::{
    self, state_json, Awake, FakePower, Kind, Outcome, Power, RealPower, Setting, Work,
};
use notchling_engine::sessions::Agent;
use notchling_engine::settings::Settings;
use notchling_local_api::topics;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_EVERY: Duration = Duration::from_secs(2);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Sources {
    pub setting: Box<dyn Fn() -> Option<Setting> + Send + Sync>,
    pub agents: Box<dyn Fn() -> Vec<Agent> + Send + Sync>,
    pub work: Box<dyn Fn() -> Work + Send + Sync>,
}

pub struct AwakeLoop {
    state: Mutex<Awake>,
    sources: Sources,
    attached: Box<dyn Fn() -> bool + Send + Sync>,
    announce: Box<dyn Fn(Option<Kind>) + Send + Sync>,
    tick: Duration,
    stop: Mutex<Option<Sender<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    scheduled: std::sync::OnceLock<Scheduled>,
    own_sessions: AtomicUsize,
    own_runs: Mutex<Vec<OwnRuns>>,
}

pub type Scheduled = Box<dyn Fn() -> bool + Send + Sync>;
pub type OwnRuns = Box<dyn Fn() -> usize + Send + Sync>;

pub fn holds_for_real(layout: &Layout) -> bool {
    !layout.fixture
}

pub fn power_for(layout: &Layout) -> Box<dyn Power> {
    if holds_for_real(layout) {
        Box::new(RealPower)
    } else {
        Box::new(FakePower::new())
    }
}

pub fn store_setting(file: PathBuf) -> impl Fn() -> Option<Setting> + Send + Sync {
    move || Settings::open(&file).ok().map(|s| awake::read(&s))
}

pub fn agents_in(sessions: Arc<Mutex<Value>>) -> impl Fn() -> Vec<Agent> + Send + Sync {
    move || {
        let list = lock(&sessions).clone();
        serde_json::from_value(list).unwrap_or_default()
    }
}

fn say(outcome: &Outcome) {
    match outcome {
        Outcome::Unchanged => {}
        Outcome::Held(Kind::System) => eprintln!("notchling: keeping the Mac awake"),
        Outcome::Held(Kind::Display) => {
            eprintln!("notchling: keeping the Mac and its display awake")
        }
        Outcome::Released => eprintln!("notchling: no longer keeping the Mac awake"),
        Outcome::Failed(why) => eprintln!("notchling: couldn't keep the Mac awake ({why})"),
    }
}

impl AwakeLoop {
    pub fn new(sources: Sources, power: Box<dyn Power>) -> AwakeLoop {
        AwakeLoop {
            state: Mutex::new(Awake::new(power)),
            sources,
            attached: Box::new(|| true),
            announce: Box::new(|_| {}),
            tick: TICK_EVERY,
            stop: Mutex::new(None),
            thread: Mutex::new(None),
            scheduled: std::sync::OnceLock::new(),
            own_sessions: AtomicUsize::new(0),
            own_runs: Mutex::new(Vec::new()),
        }
    }

    pub fn bind_scheduled(&self, scheduled: Scheduled) {
        let _ = self.scheduled.set(scheduled);
    }

    pub fn set_own_sessions(&self, count: usize) {
        self.own_sessions.store(count, Ordering::SeqCst);
    }

    pub fn add_own_runs(&self, source: OwnRuns) {
        lock(&self.own_runs).push(source);
    }

    fn own_runs_count(&self) -> usize {
        let extra: usize = lock(&self.own_runs).iter().map(|f| f()).sum();
        self.own_sessions.load(Ordering::SeqCst) + extra
    }

    pub fn for_daemon(
        layout: &Layout,
        sessions: Arc<Mutex<Value>>,
        codex: Arc<CodexOps>,
        agy: Arc<AgyOps>,
        room: Arc<dyn Room>,
        power: Box<dyn Power>,
    ) -> AwakeLoop {
        let asked = room.clone();
        AwakeLoop::new(
            Sources {
                setting: Box::new(store_setting(layout.data_dir.join("settings.json"))),
                agents: Box::new(agents_in(sessions)),
                work: Box::new(move || Work {
                    codex_turns: codex.runs().running().len(),
                    agy_sessions: agy.working_count(),
                    bot_runs: 0,
                }),
            },
            power,
        )
        .with_attached(Box::new(move || asked.can_answer()))
        .with_announce(Box::new(move |holding| {
            room.publish(
                topics::SETTINGS,
                topics::AWAKE_CHANGED,
                &state_json(holding),
            )
        }))
    }

    pub fn with_tick(mut self, tick: Duration) -> AwakeLoop {
        self.tick = tick;
        self
    }

    pub fn with_attached(mut self, attached: Box<dyn Fn() -> bool + Send + Sync>) -> AwakeLoop {
        self.attached = attached;
        self
    }

    pub fn with_announce(mut self, announce: Box<dyn Fn(Option<Kind>) + Send + Sync>) -> AwakeLoop {
        self.announce = announce;
        self
    }

    pub fn holding(&self) -> Option<Kind> {
        lock(&self.state).holding()
    }

    pub fn tick_once(&self) -> Outcome {
        let outcome = if (self.attached)() {
            let Some(setting) = (self.sources.setting)() else {
                return Outcome::Unchanged;
            };
            lock(&self.state).apply(setting, || {
                let mut work = (self.sources.work)();
                work.bot_runs = work.bot_runs.saturating_add(self.own_runs_count());
                awake::busy(&(self.sources.agents)(), &work)
                    || self.scheduled.get().is_some_and(|f| f())
            })
        } else {
            lock(&self.state).release()
        };
        say(&outcome);
        match &outcome {
            Outcome::Held(kind) => (self.announce)(Some(*kind)),
            Outcome::Released => (self.announce)(None),
            Outcome::Unchanged | Outcome::Failed(_) => {}
        }
        outcome
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let mut thread = lock(&self.thread);
        if thread.is_some() {
            return;
        }
        let (stop_tx, stop_rx) = channel::<()>();
        *lock(&self.stop) = Some(stop_tx);
        let me = Arc::downgrade(self);
        let tick = self.tick;
        *thread = std::thread::Builder::new()
            .name("notchling-awake".into())
            .spawn(move || loop {
                let Some(awake) = me.upgrade() else { return };
                awake.tick_once();
                drop(awake);
                if !matches!(stop_rx.recv_timeout(tick), Err(RecvTimeoutError::Timeout)) {
                    return;
                }
            })
            .ok();
    }

    pub fn close(&self) {
        let stop = lock(&self.stop).take();
        drop(stop);
        let thread = lock(&self.thread).take();
        if let Some(handle) = thread {
            let _ = handle.join();
        }
        say(&lock(&self.state).release());
    }
}
