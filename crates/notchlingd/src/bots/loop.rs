use crate::bots_dispatch::{Dispatcher, Parts};
use crate::bots_plan_card_port::PlanCards;
use crate::bots_ports::{RandomJitter, SystemClock};
use crate::bots_real::{InboxCards, InboxNotices, RealLimits};
use crate::bots_recipe::Recipes;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::limits_ops::LimitsOps;
use crate::switches::Switches;
use notchling_engine::bots::BotStore;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub const TICK_EVERY: Duration = Duration::from_secs(30);
const CLOSE_WAIT: Duration = Duration::from_secs(5);

pub const SWEEP_EVERY_MS: i64 = 3_600_000;

pub trait Sweep: Send + Sync {
    fn sweep(&self, now_ms: i64);

    fn every_ms(&self) -> i64 {
        SWEEP_EVERY_MS
    }
}

#[derive(Default)]
pub struct Sweeps {
    list: Mutex<Vec<Registered>>,
}

type Registered = (Arc<dyn Sweep>, Option<i64>);

impl Sweeps {
    pub fn add(&self, sweep: Arc<dyn Sweep>) {
        lock(&self.list).push((sweep, None));
    }

    pub fn run_due(&self, now_ms: i64, bots_on: bool) -> usize {
        if !bots_on {
            return 0;
        }
        let due: Vec<Arc<dyn Sweep>> = lock(&self.list)
            .iter_mut()
            .filter(|(sweep, last)| last.is_none_or(|at| now_ms - at >= sweep.every_ms()))
            .map(|(sweep, last)| {
                *last = Some(now_ms);
                sweep.clone()
            })
            .collect();
        for sweep in &due {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sweep.sweep(now_ms)));
        }
        due.len()
    }
}

pub struct BotsLoop {
    dispatcher: Arc<Dispatcher>,
    sweeps: Arc<Sweeps>,
    tick: Duration,
    stop: Mutex<Option<Sender<()>>>,
    exited: Mutex<Option<Receiver<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl BotsLoop {
    pub fn new(dispatcher: Arc<Dispatcher>) -> Arc<BotsLoop> {
        BotsLoop::with_tick(dispatcher, TICK_EVERY)
    }

    pub fn with_tick(dispatcher: Arc<Dispatcher>, tick: Duration) -> Arc<BotsLoop> {
        Arc::new(BotsLoop {
            dispatcher,
            sweeps: Arc::new(Sweeps::default()),
            tick,
            stop: Mutex::new(None),
            exited: Mutex::new(None),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn for_daemon(
        layout: &Layout,
        store: Arc<BotStore>,
        switches: Arc<Switches>,
        limits: Arc<LimitsOps>,
        inbox: Arc<InboxOps>,
        events: Events,
        recipes: Recipes,
        plans: Arc<dyn PlanCards>,
    ) -> Option<Arc<BotsLoop>> {
        let dispatcher = Dispatcher::new(Parts {
            store,
            clock: Arc::new(SystemClock),
            limits: Arc::new(RealLimits::new(
                limits,
                layout.data_dir.join("daemon").join("accounts"),
            )),
            recipes: Arc::new(recipes),
            notices: Arc::new(InboxNotices::new(inbox.clone())),
            cards: Arc::new(InboxCards::new(inbox)),
            plans,
            jitter: Arc::new(RandomJitter),
            switches,
            events: Some(events),
        });
        Some(BotsLoop::new(dispatcher))
    }

    pub fn dispatcher(&self) -> &Arc<Dispatcher> {
        &self.dispatcher
    }

    pub fn add_sweep(&self, sweep: Arc<dyn Sweep>) {
        self.sweeps.add(sweep);
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let mut exited = lock(&self.exited);
        if exited.is_some() {
            return;
        }
        self.dispatcher.listen();
        self.dispatcher.reconcile();
        let (stop_tx, stop_rx) = channel::<()>();
        *lock(&self.stop) = Some(stop_tx);
        let (exit_tx, exit_rx) = channel::<()>();
        let dispatcher = self.dispatcher.clone();
        let sweeps = self.sweeps.clone();
        let tick = self.tick;
        let spawned = std::thread::Builder::new()
            .name("notchling-bots".into())
            .spawn(move || {
                let _alive = exit_tx;
                while let Err(RecvTimeoutError::Timeout) = stop_rx.recv_timeout(tick) {
                    dispatcher.tick();
                    sweeps.run_due(dispatcher.now_ms(), dispatcher.bots_on());
                }
            });
        if spawned.is_ok() {
            *exited = Some(exit_rx);
        }
    }

    pub fn close(&self) {
        let stop = lock(&self.stop).take();
        drop(stop);
        let exited = lock(&self.exited).take();
        if let Some(exited) = exited {
            let _ = exited.recv_timeout(CLOSE_WAIT);
        }
        self.dispatcher.close();
    }
}
