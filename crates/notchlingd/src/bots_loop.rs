use crate::bots_dispatch::{Dispatcher, Parts};
use crate::bots_ports::{RandomJitter, SystemClock};
use crate::bots_real::{InboxCards, InboxNotices, RealLimits};
use crate::bots_recipe::Recipes;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::limits_ops::LimitsOps;
use crate::switches::Switches;
use notchling_engine::bots::BotStore;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_EVERY: Duration = Duration::from_secs(30);

pub struct BotsLoop {
    dispatcher: Arc<Dispatcher>,
    tick: Duration,
    stop: Mutex<Option<Sender<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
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
            tick,
            stop: Mutex::new(None),
            thread: Mutex::new(None),
        })
    }

    pub fn for_daemon(
        layout: &Layout,
        switches: Arc<Switches>,
        limits: Arc<LimitsOps>,
        inbox: Arc<InboxOps>,
        events: Events,
        recipes: Recipes,
    ) -> Option<Arc<BotsLoop>> {
        let store = Arc::new(BotStore::open(&layout.data_dir).ok()?);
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
            jitter: Arc::new(RandomJitter),
            switches,
            events: Some(events),
        });
        Some(BotsLoop::new(dispatcher))
    }

    pub fn dispatcher(&self) -> &Arc<Dispatcher> {
        &self.dispatcher
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let mut thread = lock(&self.thread);
        if thread.is_some() {
            return;
        }
        self.dispatcher.listen();
        self.dispatcher.reconcile();
        let (stop_tx, stop_rx) = channel::<()>();
        *lock(&self.stop) = Some(stop_tx);
        let dispatcher = self.dispatcher.clone();
        let tick = self.tick;
        *thread = std::thread::Builder::new()
            .name("notchling-bots".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stop_rx.recv_timeout(tick) {
                    dispatcher.tick();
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
        self.dispatcher.close();
    }
}
