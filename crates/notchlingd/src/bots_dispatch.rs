use crate::bots_ports::{Cards, Clock, Jitter, LimitsGate, Notices};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, Recipes, RunCtx, LEASE_TTL_MS};
use crate::late_emit::Events;
use crate::switches::Switches;
use notchling_engine::bots::{
    due, BotStore, Decision, Due, EventKind, Instance, ItemEvent, Level, LogEvent, Outcome, Run,
    RunStart, Trigger,
};
use notchling_events::kinds::bots::{BotStep, BotWhy, BotsStep};
use notchling_events::spec::Outcome as LogOutcome;
use notchling_events::{Count, Event, Job, Ref};
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

pub const SESSIONS_TOTAL: usize = 5;
pub const SESSIONS_PER_PROJECT: usize = 2;
pub const CARDS_OPEN: usize = 3;
pub const FIVE_HOUR_UNDER: f64 = 60.0;
pub const WEEKLY_UNDER: f64 = 70.0;
pub const BEAT_EVERY_MS: i64 = 60_000;
pub const JITTER_LOW_MS: i64 = 60_000;
pub const JITTER_HIGH_MS: i64 = 600_000;
pub const WINDOW_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const MACHINE: &str = "local";
const CLOSE_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    NoGrant,
    FiveHour,
    Weekly,
    Unusable,
    NoReading,
    Sessions,
    SessionsInProject,
    Cards,
    Lease,
    Held,
    Overlap,
    Capped,
    Store,
}

impl Why {
    fn event(self) -> BotWhy {
        match self {
            Why::NoGrant => BotWhy::NoGrant,
            Why::FiveHour => BotWhy::FiveHour,
            Why::Weekly => BotWhy::Weekly,
            Why::Unusable => BotWhy::Unusable,
            Why::NoReading => BotWhy::NoReading,
            Why::Sessions => BotWhy::Sessions,
            Why::SessionsInProject => BotWhy::SessionsInProject,
            Why::Cards => BotWhy::Cards,
            Why::Lease => BotWhy::Lease,
            Why::Held => BotWhy::Held,
            Why::Overlap => BotWhy::Overlap,
            Why::Capped => BotWhy::Capped,
            Why::Store => BotWhy::Store,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub ran: bool,
    pub fired: u32,
    pub resumed: u32,
    pub merged: u32,
    pub failed: u32,
    pub skips: HashMap<Why, u32>,
}

impl TickReport {
    pub fn skipped(&self, why: Why) -> u32 {
        self.skips.get(&why).copied().unwrap_or(0)
    }

    pub(crate) fn skip(&mut self, why: Why) {
        *self.skips.entry(why).or_insert(0) += 1;
    }
}

struct Live {
    cancel: CancelToken,
    held: Arc<Mutex<Vec<String>>>,
    instance: Instance,
    trigger: Trigger,
    tool: String,
    last_beat: i64,
}

struct Hold {
    instance: Instance,
    trigger: Trigger,
    items: Vec<String>,
    release_at: i64,
    parked_run: String,
}

#[derive(Default)]
struct Inner {
    live: HashMap<String, Live>,
    holds: HashMap<String, Hold>,
    noticed: HashSet<(String, i64)>,
    unreadable: HashSet<(String, i64)>,
    workers: Vec<JoinHandle<()>>,
    served: HashMap<String, i64>,
    last_skips: Vec<(Why, u32)>,
    busy: usize,
}

struct Ready {
    instance: Instance,
    trigger: Trigger,
    fire: Due,
    rank: u8,
    served: i64,
}

fn priority_rank(priority: &str) -> u8 {
    match priority {
        "high" => 0,
        "low" => 2,
        _ => 1,
    }
}

pub struct Parts {
    pub store: Arc<BotStore>,
    pub clock: Arc<dyn Clock>,
    pub limits: Arc<dyn LimitsGate>,
    pub recipes: Arc<Recipes>,
    pub notices: Arc<dyn Notices>,
    pub cards: Arc<dyn Cards>,
    pub jitter: Arc<dyn Jitter>,
    pub switches: Arc<Switches>,
    pub events: Option<Events>,
}

pub struct Dispatcher {
    parts: Parts,
    inner: Mutex<Inner>,
    idle: Condvar,
    pub(crate) generation: AtomicU64,
}

fn fire_key(trigger: &str, fire_at: i64) -> String {
    format!("trigger:{trigger}:{fire_at}")
}

fn opaque(text: &str) -> String {
    let digest = notchling_engine::bridge::net::crypto::sha256_hex(text.as_bytes());
    digest.chars().take(12).collect()
}

fn window_of(resets_at: i64) -> i64 {
    resets_at.div_euclid(WINDOW_MS)
}

impl Dispatcher {
    pub fn new(parts: Parts) -> Arc<Dispatcher> {
        Arc::new(Dispatcher {
            parts,
            inner: Mutex::new(Inner::default()),
            idle: Condvar::new(),
            generation: AtomicU64::new(0),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn listen(self: &Arc<Self>) {
        let me: Weak<Dispatcher> = Arc::downgrade(self);
        self.parts.switches.bots.subscribe(move |on| {
            if let Some(dispatcher) = me.upgrade() {
                dispatcher.switched(on);
            }
        });
    }

    pub fn switched(&self, on: bool) {
        if on {
            self.reconcile();
        } else {
            self.stop_all();
        }
    }

    pub fn live_runs(&self) -> usize {
        self.lock().live.len()
    }

    pub fn holds(&self) -> usize {
        self.lock().holds.len()
    }

    pub fn wait_idle(&self, up_to: Duration) -> bool {
        let guard = self.lock();
        let (guard, _) = self
            .idle
            .wait_timeout_while(guard, up_to, |i| i.busy > 0)
            .unwrap_or_else(|e| e.into_inner());
        guard.busy == 0
    }

    pub fn close(&self) {
        self.stop_all();
        if !self.wait_idle(CLOSE_WAIT) {
            return;
        }
        let workers = std::mem::take(&mut self.lock().workers);
        drop(workers);
    }

    fn log(&self, step: BotStep, why: Option<Why>, count: u64, run: Option<&str>) {
        let Some(events) = &self.parts.events else {
            return;
        };
        events.push(Event::new(
            &BotsStep {
                step,
                why: why.map(Why::event),
                count: Count(count),
                run: run.map(Ref::<Job>::new),
            },
            LogOutcome::Ok,
            self.parts.clock.now_ms(),
        ));
    }

    pub fn tick(self: &Arc<Self>) -> TickReport {
        let mut report = TickReport::default();
        if !self.parts.switches.bots.is_on() {
            return report;
        }
        report.ran = true;
        let generation = self.generation.load(Ordering::SeqCst);
        let now = self.parts.clock.now_ms();
        self.beat(now);
        self.release_holds(now, generation, &mut report);
        match self.parts.store.list_instances(None, None) {
            Ok(instances) => {
                let mut ready = Vec::new();
                for instance in instances.iter().filter(|i| i.level != Level::Off) {
                    match self.parts.store.paused(&instance.bot, &instance.project) {
                        Ok(false) => self.visit(instance, now, &mut ready, &mut report),
                        Ok(true) => {}
                        Err(_) => report.skip(Why::Store),
                    }
                }
                ready.sort_by_key(|r| (r.rank, r.served, r.fire.fire_at));
                for r in ready {
                    let started = report.fired;
                    self.fire(
                        &r.instance,
                        &r.trigger,
                        r.fire,
                        now,
                        generation,
                        &mut report,
                    );
                    if report.fired > started {
                        self.lock().served.insert(r.instance.project.clone(), now);
                    }
                }
            }
            Err(_) => report.skip(Why::Store),
        }
        self.record(&report);
        report
    }

    fn record(&self, report: &TickReport) {
        if report.fired > 0 {
            self.log(BotStep::Fired, None, u64::from(report.fired), None);
        }
        if report.resumed > 0 {
            self.log(BotStep::Resumed, None, u64::from(report.resumed), None);
        }
        if report.failed > 0 {
            self.log(BotStep::Failed, None, u64::from(report.failed), None);
        }
        for (why, count) in self.fresh_skips(report) {
            self.log(BotStep::Skipped, Some(why), u64::from(count), None);
        }
    }

    pub(crate) fn fresh_skips(&self, report: &TickReport) -> Vec<(Why, u32)> {
        let mut skips: Vec<(Why, u32)> = report.skips.iter().map(|(w, c)| (*w, *c)).collect();
        skips.sort_by_key(|(why, _)| format!("{why:?}"));
        let mut inner = self.lock();
        if inner.last_skips == skips {
            return Vec::new();
        }
        inner.last_skips = skips.clone();
        skips
    }

    fn visit(
        self: &Arc<Self>,
        instance: &Instance,
        now: i64,
        ready: &mut Vec<Ready>,
        report: &mut TickReport,
    ) {
        let triggers = match self
            .parts
            .store
            .list_triggers(&instance.bot, &instance.project)
        {
            Ok(list) => list,
            Err(_) => {
                report.skip(Why::Store);
                return;
            }
        };
        let rank = priority_rank(
            &self
                .parts
                .store
                .project_priority(&instance.project)
                .unwrap_or_default(),
        );
        let served = self
            .lock()
            .served
            .get(&instance.project)
            .copied()
            .unwrap_or(i64::MIN);
        for trigger in triggers {
            let last = self.parts.store.last_fired(&trigger.id).ok().flatten();
            let running = self
                .parts
                .store
                .trigger_running(&trigger.id)
                .unwrap_or(false);
            match due(&trigger, last, now, running) {
                Decision::Idle => {}
                Decision::Skipped { fire_at } => {
                    let _ = self.parts.store.mark_fired(&trigger.id, fire_at);
                    report.skip(Why::Overlap);
                }
                Decision::Fire(fire) => ready.push(Ready {
                    instance: instance.clone(),
                    trigger,
                    fire,
                    rank,
                    served,
                }),
            }
        }
    }

    fn new_run(&self, id: String, key: String, trigger: &Trigger, item: Option<String>) -> Run {
        let recipe = self.parts.recipes.get(&trigger.recipe);
        Run {
            id,
            item,
            trigger: Some(trigger.id.clone()),
            machine: MACHINE.to_string(),
            tool: recipe.as_ref().map(|r| r.tool()).unwrap_or_default(),
            model: recipe
                .as_ref()
                .map(|r| r.model().to_string())
                .unwrap_or_default(),
            idem_key: key,
            started: self.parts.clock.now_ms(),
            ended: None,
            outcome: None,
        }
    }

    fn notice_unreadable(&self, tool: &str, now: i64) {
        let day = now.div_euclid(DAY_MS);
        let fresh = self.lock().unreadable.insert((tool.to_string(), day));
        if fresh {
            self.parts.notices.unreadable(tool, day);
            self.log(BotStep::Noticed, Some(Why::NoReading), 1, None);
        }
    }

    fn admit(
        &self,
        instance: &Instance,
        tool: &str,
        items: &[String],
        now: i64,
    ) -> Result<(), Why> {
        let grants = self
            .parts
            .store
            .live_grants(&instance.bot, &instance.project, now)
            .map_err(|_| Why::Store)?;
        if grants.is_empty() {
            return Err(Why::NoGrant);
        }
        let Some(reading) = self.parts.limits.reading(tool) else {
            self.notice_unreadable(tool, now);
            return Err(Why::NoReading);
        };
        if !reading.usable {
            self.notice_unreadable(tool, now);
            return Err(Why::Unusable);
        }
        if reading.five_hour.is_some_and(|p| p >= FIVE_HOUR_UNDER) {
            return Err(Why::FiveHour);
        }
        if reading.weekly.is_some_and(|p| p >= WEEKLY_UNDER) {
            return Err(Why::Weekly);
        }
        {
            let inner = self.lock();
            if inner.live.len() >= SESSIONS_TOTAL {
                return Err(Why::Sessions);
            }
            let here = inner
                .live
                .values()
                .filter(|l| l.instance.project == instance.project)
                .count();
            if here >= SESSIONS_PER_PROJECT {
                return Err(Why::SessionsInProject);
            }
        }
        if self.parts.cards.open() >= CARDS_OPEN {
            return Err(Why::Cards);
        }
        for item in items {
            match self.parts.store.lease(item) {
                Ok(Some(lease)) if lease.expires > now => return Err(Why::Lease),
                Ok(_) => {}
                Err(_) => return Err(Why::Store),
            }
        }
        Ok(())
    }

    fn fire(
        self: &Arc<Self>,
        instance: &Instance,
        trigger: &Trigger,
        fire: Due,
        now: i64,
        generation: u64,
        report: &mut TickReport,
    ) {
        let key = fire_key(&trigger.id, fire.fire_at);
        let id = format!("run-{}-{}", opaque(&trigger.id), fire.fire_at);
        let Some(recipe) = self.parts.recipes.get(&trigger.recipe) else {
            self.fail_without_recipe(trigger, id, key, fire.fire_at, report);
            return;
        };
        if self.lock().holds.contains_key(&trigger.id) {
            report.skip(Why::Held);
            return;
        }
        let item = recipe.item(trigger);
        let items: Vec<String> = item.iter().cloned().collect();
        if let Err(why) = self.admit(instance, &recipe.tool(), &items, now) {
            report.skip(why);
            return;
        }
        if !self.permitted(instance, generation) {
            report.skip(Why::Held);
            return;
        }
        let run = self.new_run(id, key, trigger, item);
        match self.parts.store.start_run(&run) {
            Ok(RunStart::Existing(_)) => {
                let _ = self.parts.store.mark_fired(&trigger.id, fire.fire_at);
            }
            Ok(RunStart::Started(run)) => {
                let _ = self.parts.store.mark_fired(&trigger.id, fire.fire_at);
                report.merged += fire.merged_missed;
                if self.launch(instance, trigger, recipe, run, items, (now, generation)) {
                    report.fired += 1;
                } else {
                    report.skip(Why::Lease);
                }
            }
            Err(_) => report.skip(Why::Store),
        }
    }

    fn fail_without_recipe(
        &self,
        trigger: &Trigger,
        id: String,
        key: String,
        fire_at: i64,
        report: &mut TickReport,
    ) {
        let run = self.new_run(id.clone(), key, trigger, None);
        if let Ok(RunStart::Started(_)) = self.parts.store.start_run(&run) {
            let _ = self
                .parts
                .store
                .end_run(&id, self.parts.clock.now_ms(), Outcome::Failed);
            report.failed += 1;
        }
        let _ = self.parts.store.mark_fired(&trigger.id, fire_at);
    }

    pub(crate) fn launch(
        self: &Arc<Self>,
        instance: &Instance,
        trigger: &Trigger,
        recipe: Arc<dyn Recipe>,
        run: Run,
        items: Vec<String>,
        (now, generation): (i64, u64),
    ) -> bool {
        for item in &items {
            if self
                .parts
                .store
                .acquire(item, &run.id, now, LEASE_TTL_MS)
                .is_err()
            {
                self.abandon(&run.id, &items, now);
                return false;
            }
        }
        let cancel = CancelToken::new();
        let held = Arc::new(Mutex::new(items));
        let ctx = RunCtx {
            run: run.clone(),
            trigger: trigger.clone(),
            instance: instance.clone(),
            store: self.parts.store.clone(),
            clock: self.parts.clock.clone(),
            held: held.clone(),
        };
        let mut inner = self.lock();
        if !self.permitted(instance, generation) {
            drop(inner);
            self.abandon(&run.id, &ctx.items(), now);
            return false;
        }
        inner.live.insert(
            run.id.clone(),
            Live {
                cancel: cancel.clone(),
                held,
                instance: instance.clone(),
                trigger: trigger.clone(),
                tool: run.tool.clone(),
                last_beat: now,
            },
        );
        inner.busy += 1;
        inner.workers.retain(|w| !w.is_finished());
        let me = self.clone();
        let id = run.id.clone();
        let spawned = std::thread::Builder::new()
            .name("notchling-bots-run".into())
            .spawn(move || {
                let outcome =
                    std::panic::catch_unwind(AssertUnwindSafe(|| recipe.run(ctx, cancel)))
                        .unwrap_or(RecipeOutcome::Failed);
                me.finished(&id, outcome);
                let mut inner = me.lock();
                inner.busy = inner.busy.saturating_sub(1);
                me.idle.notify_all();
            });
        match spawned {
            Ok(handle) => {
                inner.workers.push(handle);
                true
            }
            Err(_) => {
                inner.busy = inner.busy.saturating_sub(1);
                let gone = inner.live.remove(&run.id);
                drop(inner);
                if let Some(live) = gone {
                    self.release_items(&run.id, &live);
                }
                let _ = self.parts.store.end_run(&run.id, now, Outcome::Failed);
                false
            }
        }
    }

    fn permitted(&self, instance: &Instance, generation: u64) -> bool {
        self.parts.switches.bots.is_on()
            && self.generation.load(Ordering::SeqCst) == generation
            && !self
                .parts
                .store
                .paused(&instance.bot, &instance.project)
                .unwrap_or(false)
    }

    fn abandon(&self, run: &str, items: &[String], now: i64) {
        for item in items {
            let _ = self.parts.store.release(item, run);
        }
        let _ = self.parts.store.end_run(run, now, Outcome::Interrupted);
    }

    fn release_items(&self, run: &str, live: &Live) {
        let held = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for item in held {
            let _ = self.parts.store.release(&item, run);
        }
    }

    fn finished(&self, run_id: &str, outcome: RecipeOutcome) {
        let Some(live) = self.lock().live.remove(run_id) else {
            return;
        };
        let now = self.parts.clock.now_ms();
        let ended = match outcome {
            RecipeOutcome::Pass => Outcome::Pass,
            RecipeOutcome::Issues => Outcome::Issues,
            RecipeOutcome::Blocked => Outcome::Blocked,
            RecipeOutcome::Failed => Outcome::Failed,
            RecipeOutcome::LimitHit { .. } => Outcome::Parked,
        };
        let _ = self.parts.store.end_run(run_id, now, ended);
        let items = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let RecipeOutcome::LimitHit { resets_at } = outcome {
            for item in &items {
                let _ = self.parts.store.apply(
                    item,
                    ItemEvent::LimitHit { resets_at },
                    now,
                    Some(run_id),
                );
            }
            self.park(&live, items.clone(), run_id, resets_at);
        }
        self.release_items(run_id, &live);
        let step = match outcome {
            RecipeOutcome::LimitHit { .. } => BotStep::Parked,
            RecipeOutcome::Failed => BotStep::Failed,
            _ => BotStep::Ended,
        };
        self.log(step, None, 1, Some(run_id));
    }

    fn park(&self, live: &Live, items: Vec<String>, run_id: &str, resets_at: i64) {
        let jitter = self
            .parts
            .jitter
            .between(JITTER_LOW_MS, JITTER_HIGH_MS)
            .clamp(JITTER_LOW_MS, JITTER_HIGH_MS);
        let mut inner = self.lock();
        inner.holds.insert(
            live.trigger.id.clone(),
            Hold {
                instance: live.instance.clone(),
                trigger: live.trigger.clone(),
                items,
                release_at: resets_at + jitter,
                parked_run: run_id.to_string(),
            },
        );
        let fresh = inner
            .noticed
            .insert((live.tool.clone(), window_of(resets_at)));
        let parked = inner.holds.len();
        drop(inner);
        if fresh {
            self.parts
                .notices
                .limit_reached(&live.tool, resets_at, parked);
            self.log(BotStep::Noticed, None, 1, None);
        }
    }

    fn release_holds(self: &Arc<Self>, now: i64, generation: u64, report: &mut TickReport) {
        let due_now: Vec<(String, Hold)> = {
            let mut inner = self.lock();
            inner
                .noticed
                .retain(|(_, window)| (window + 1) * WINDOW_MS + JITTER_HIGH_MS > now);
            inner
                .unreadable
                .retain(|(_, day)| (day + 1) * DAY_MS > now);
            let ids: Vec<String> = inner
                .holds
                .iter()
                .filter(|(_, h)| h.release_at <= now)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.holds.remove(&id).map(|h| (id, h)))
                .collect()
        };
        for (id, hold) in due_now {
            if !self.still_wanted(&hold) {
                continue;
            }
            if self.is_paused(&hold.instance) || !self.resume(&hold, now, generation, report) {
                self.lock().holds.insert(id, hold);
            }
        }
    }

    fn is_paused(&self, instance: &Instance) -> bool {
        self.parts
            .store
            .paused(&instance.bot, &instance.project)
            .unwrap_or(false)
    }

    fn still_wanted(&self, hold: &Hold) -> bool {
        let Ok(instances) = self
            .parts
            .store
            .list_instances(Some(&hold.instance.project), None)
        else {
            return true;
        };
        let level_on = instances
            .iter()
            .any(|i| i.bot == hold.instance.bot && i.level != Level::Off);
        if !level_on {
            return false;
        }
        match self
            .parts
            .store
            .list_triggers(&hold.instance.bot, &hold.instance.project)
        {
            Ok(list) => list.iter().any(|t| t.id == hold.trigger.id && t.on),
            Err(_) => true,
        }
    }

    fn resume(
        self: &Arc<Self>,
        hold: &Hold,
        now: i64,
        generation: u64,
        report: &mut TickReport,
    ) -> bool {
        let Some(recipe) = self.parts.recipes.get(&hold.trigger.recipe) else {
            return true;
        };
        if let Err(why) = self.admit(&hold.instance, &recipe.tool(), &hold.items, now) {
            report.skip(why);
            return false;
        }
        if !self.permitted(&hold.instance, generation) {
            return false;
        }
        let key = format!("resume:{}", hold.parked_run);
        let id = format!("run-resume-{}", hold.parked_run);
        let item = hold.items.first().cloned();
        let run = self.new_run(id, key, &hold.trigger, item);
        match self.parts.store.start_run(&run) {
            Ok(RunStart::Existing(_)) => true,
            Ok(RunStart::Started(run)) => {
                for item in &hold.items {
                    let _ = self
                        .parts
                        .store
                        .apply(item, ItemEvent::LimitReset, now, Some(&run.id));
                }
                let started = self.launch(
                    &hold.instance,
                    &hold.trigger,
                    recipe,
                    run,
                    hold.items.clone(),
                    (now, generation),
                );
                if started {
                    report.resumed += 1;
                } else {
                    report.skip(Why::Lease);
                }
                true
            }
            Err(_) => {
                report.skip(Why::Store);
                false
            }
        }
    }

    fn beat(&self, now: i64) {
        let due: Vec<(String, Vec<String>, CancelToken)> = {
            let mut inner = self.lock();
            inner
                .live
                .iter_mut()
                .filter(|(_, live)| now - live.last_beat >= BEAT_EVERY_MS)
                .map(|(run, live)| {
                    live.last_beat = now;
                    let held = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    (run.clone(), held, live.cancel.clone())
                })
                .collect()
        };
        for (run, held, cancel) in due {
            for item in held {
                if self
                    .parts
                    .store
                    .heartbeat(&item, &run, now, LEASE_TTL_MS)
                    .is_err()
                {
                    cancel.cancel();
                }
            }
        }
    }

    pub fn stop_all(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let stopped: Vec<(String, Live)> = self.lock().live.drain().collect();
        self.end_stopped(stopped);
    }

    pub fn stop_project(&self, project: &str) -> usize {
        let stopped: Vec<(String, Live)> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner
                .live
                .iter()
                .filter(|(_, l)| l.instance.project == project)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.live.remove(&id).map(|l| (id, l)))
                .collect()
        };
        let count = stopped.len();
        self.end_stopped(stopped);
        count
    }

    fn end_stopped(&self, stopped: Vec<(String, Live)>) {
        let now = self.parts.clock.now_ms();
        for (id, live) in &stopped {
            live.cancel.cancel();
            let _ = self.parts.store.end_run(id, now, Outcome::Interrupted);
            self.release_items(id, live);
        }
        if !stopped.is_empty() {
            self.log(BotStep::Interrupted, None, stopped.len() as u64, None);
        }
    }

    pub fn reconcile(&self) {
        let now = self.parts.clock.now_ms();
        let mut interrupted = 0u64;
        if let Ok(open) = self.parts.store.open_runs() {
            for run in open {
                if self.lock().live.contains_key(&run.id) {
                    continue;
                }
                if self
                    .parts
                    .store
                    .end_run(&run.id, now, Outcome::Interrupted)
                    .is_ok()
                {
                    interrupted += 1;
                }
            }
        }
        let mut freed = 0u64;
        if let Ok(expired) = self.parts.store.expired(now) {
            for lease in expired {
                if self.lock().live.contains_key(&lease.holder) {
                    continue;
                }
                if self
                    .parts
                    .store
                    .release(&lease.item, &lease.holder)
                    .unwrap_or(false)
                {
                    let _ = self.parts.store.append_event(&LogEvent {
                        item: lease.item.clone(),
                        at: now,
                        kind: EventKind::LeaseExpired,
                        from: None,
                        to: None,
                        run: Some(lease.holder.clone()),
                        count: None,
                    });
                    freed += 1;
                }
            }
        }
        if interrupted > 0 {
            self.log(BotStep::Interrupted, None, interrupted, None);
        }
        if freed > 0 {
            self.log(BotStep::Tick, None, freed, None);
        }
    }
}

impl crate::bots_ports::ProjectStop for Dispatcher {
    fn stop_project(&self, project: &str) -> usize {
        Dispatcher::stop_project(self, project)
    }
}
