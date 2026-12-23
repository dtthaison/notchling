use crate::acting_ops::now_ms;
use crate::acting_ops::{ActingOps, NoLog, Room};
use crate::awake_loop::agents_in;
use crate::layout::Layout;
use notchling_engine::control::network::{self, Cut, CutReader, NetworkResumer};
use notchling_engine::control::wake::{self, sleep_cut};
use notchling_engine::control::{Nudge, WakeResumer};
use notchling_engine::reply::plan;
use notchling_engine::sessions::Agent;
use notchling_engine::settings::Settings;
use notchling_local_api::ApiError;
use notchling_platform::awake::{PowerEvent, PowerEvents};
use serde_json::Value;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_EVERY: Duration = Duration::from_secs(2);
pub const NETWORK_EVERY_MS: i64 = 15_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub trait Wakes: Send {
    fn woke(&mut self) -> bool;
}

pub struct NoWakes;

impl Wakes for NoWakes {
    fn woke(&mut self) -> bool {
        false
    }
}

struct SystemWakes(PowerEvents);

impl Wakes for SystemWakes {
    fn woke(&mut self) -> bool {
        let mut woke = false;
        while let Ok(event) = self.0.events().try_recv() {
            woke |= event == PowerEvent::DidWake;
        }
        woke
    }
}

pub fn listens_for_real(layout: &Layout) -> bool {
    !layout.fixture
}

pub fn wakes_for(layout: &Layout) -> Box<dyn Wakes> {
    if !listens_for_real(layout) {
        return Box::new(NoWakes);
    }
    match PowerEvents::start() {
        Ok(events) => Box::new(SystemWakes(events)),
        Err(e) => {
            eprintln!("notchling: can't tell when the Mac wakes ({e})");
            Box::new(NoWakes)
        }
    }
}

pub fn store_enabled(file: PathBuf) -> impl Fn() -> bool + Send + Sync {
    move || {
        Settings::open(&file)
            .map(|s| wake::enabled(&s))
            .unwrap_or(false)
    }
}

pub fn network_enabled(file: PathBuf) -> impl Fn() -> bool + Send + Sync {
    move || {
        Settings::open(&file)
            .map(|s| network::enabled(&s))
            .unwrap_or(false)
    }
}

pub fn has_route() -> bool {
    let v4 = SocketAddr::from((Ipv4Addr::new(1, 1, 1, 1), 53));
    let v6 = SocketAddr::from((
        Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111),
        53,
    ));
    let reaches = |from: SocketAddr, to: SocketAddr| {
        UdpSocket::bind(from).is_ok_and(|socket| socket.connect(to).is_ok())
    };
    reaches(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)), v4)
        || reaches(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)), v6)
}

impl ActingOps {
    pub(crate) fn nudge(&self, agent: &Agent, text: &str) -> Result<(), ApiError> {
        self.play(agent, &plan::reply(text), &mut NoLog)?;
        Ok(())
    }
}

pub type CutOff = Box<dyn Fn(&Agent) -> Option<String> + Send + Sync>;
pub type Nudger = Box<dyn Fn(&Agent, &str) -> Result<(), String> + Send + Sync>;

pub struct Sources {
    pub enabled: Box<dyn Fn() -> bool + Send + Sync>,
    pub can_act: Box<dyn Fn() -> bool + Send + Sync>,
    pub agents: Box<dyn Fn() -> Vec<Agent> + Send + Sync>,
    pub cut_off: CutOff,
    pub now_ms: Box<dyn Fn() -> i64 + Send + Sync>,
    pub nudge: Nudger,
}

type CutFinder = Box<dyn FnMut(&[Agent], &Agent, i64) -> Option<Cut> + Send>;

pub struct NetworkSources {
    pub enabled: Box<dyn Fn() -> bool + Send + Sync>,
    pub connected: Box<dyn Fn() -> bool + Send + Sync>,
    pub cut_of: CutFinder,
}

impl NetworkSources {
    fn for_daemon(layout: &Layout) -> NetworkSources {
        let mut reader = CutReader::default();
        NetworkSources {
            enabled: Box::new(network_enabled(layout.data_dir.join("settings.json"))),
            connected: Box::new(has_route),
            cut_of: Box::new(move |agents, agent, now| {
                reader.keep_only(agents);
                reader.cut_of(agent, now)
            }),
        }
    }
}

struct NetworkWatch {
    sources: NetworkSources,
    resumer: NetworkResumer,
    next_ms: i64,
}

pub struct WakeLoop {
    resumer: Mutex<WakeResumer>,
    wakes: Mutex<Box<dyn Wakes>>,
    sources: Sources,
    network: Mutex<Option<NetworkWatch>>,
    tick: Duration,
    stop: Mutex<Option<Sender<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl WakeLoop {
    pub fn new(sources: Sources, wakes: Box<dyn Wakes>) -> WakeLoop {
        WakeLoop {
            resumer: Mutex::new(WakeResumer::new()),
            wakes: Mutex::new(wakes),
            sources,
            network: Mutex::new(None),
            tick: TICK_EVERY,
            stop: Mutex::new(None),
            thread: Mutex::new(None),
        }
    }

    pub fn for_daemon(
        layout: &Layout,
        sessions: Arc<Mutex<Value>>,
        acting: Arc<ActingOps>,
        room: Arc<dyn Room>,
        wakes: Box<dyn Wakes>,
    ) -> WakeLoop {
        let may = acting.clone();
        WakeLoop::new(
            Sources {
                enabled: Box::new(store_enabled(layout.data_dir.join("settings.json"))),
                can_act: Box::new(move || may.is_on() && room.can_answer()),
                agents: Box::new(agents_in(sessions)),
                cut_off: Box::new(sleep_cut),
                now_ms: Box::new(now_ms),
                nudge: Box::new(move |agent, text| {
                    acting.nudge(agent, text).map_err(|e| e.message)
                }),
            },
            wakes,
        )
        .with_network(NetworkSources::for_daemon(layout))
    }

    pub fn with_network(self, sources: NetworkSources) -> WakeLoop {
        *lock(&self.network) = Some(NetworkWatch {
            sources,
            resumer: NetworkResumer::default(),
            next_ms: 0,
        });
        self
    }

    pub fn with_tick(mut self, tick: Duration) -> WakeLoop {
        self.tick = tick;
        self
    }

    pub fn with_clock(mut self, now_ms: Box<dyn Fn() -> i64 + Send + Sync>) -> WakeLoop {
        self.sources.now_ms = now_ms;
        self
    }

    pub fn tick_once(&self) -> Vec<Nudge> {
        let mut nudges = self.after_sleep();
        nudges.extend(self.after_network());
        nudges
    }

    fn after_network(&self) -> Vec<Nudge> {
        let mut held = lock(&self.network);
        let Some(watch) = held.as_mut() else {
            return Vec::new();
        };
        let now = (self.sources.now_ms)();
        if now < watch.next_ms || !(watch.sources.enabled)() || !(self.sources.can_act)() {
            return Vec::new();
        }
        watch.next_ms = now + NETWORK_EVERY_MS;
        let connected = (watch.sources.connected)();
        let agents = (self.sources.agents)();
        let cut_of = &mut watch.sources.cut_of;
        let nudges = watch
            .resumer
            .check(&agents, now, connected, &mut |a| cut_of(&agents, a, now));
        drop(held);
        let missed = self.tell(&agents, &nudges, "the network dropped");
        if let Some(watch) = lock(&self.network).as_mut() {
            for id in &missed {
                watch.resumer.not_told(id);
            }
        }
        let mut sleep = lock(&self.resumer);
        for nudge in nudges.iter().filter(|n| !missed.contains(&n.agent_id)) {
            sleep.told_after_network(&nudge.cut);
        }
        drop(sleep);
        nudges
    }

    fn after_sleep(&self) -> Vec<Nudge> {
        if lock(&self.wakes).woke() {
            lock(&self.resumer).did_wake((self.sources.now_ms)());
        }
        if !lock(&self.resumer).waiting() || !(self.sources.enabled)() || !(self.sources.can_act)()
        {
            return Vec::new();
        }
        let agents = (self.sources.agents)();
        let now = (self.sources.now_ms)();
        let nudges = lock(&self.resumer).check(&agents, now, true, &*self.sources.cut_off);
        let missed = self.tell(&agents, &nudges, "sleep");
        if let Some(watch) = lock(&self.network).as_mut() {
            for nudge in nudges.iter().filter(|n| !missed.contains(&n.agent_id)) {
                watch.resumer.told_after_sleep(&nudge.cut);
            }
        }
        for nudge in &nudges {
            lock(&self.resumer).finished(&nudge.agent_id);
        }
        nudges
    }

    fn tell(&self, agents: &[Agent], nudges: &[Nudge], after: &str) -> Vec<String> {
        let mut missed = Vec::new();
        for nudge in nudges {
            let Some(agent) = agents.iter().find(|a| a.id == nudge.agent_id) else {
                continue;
            };
            let told = (self.sources.nudge)(agent, &nudge.text);
            if told.is_err() {
                missed.push(nudge.agent_id.clone());
            }
            match told {
                Ok(()) => eprintln!(
                    "notchling: told job {} to continue after {after}",
                    nudge.job_id
                ),
                Err(why) => eprintln!(
                    "notchling: couldn't tell job {} to continue after {after} ({why})",
                    nudge.job_id
                ),
            }
        }
        missed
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
            .name("notchling-wake".into())
            .spawn(move || loop {
                let Some(wake) = me.upgrade() else { return };
                wake.tick_once();
                drop(wake);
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
    }
}
