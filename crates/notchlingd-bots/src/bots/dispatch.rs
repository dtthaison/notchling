use crate::bots_bind::{Binding, Bindings};
use crate::bots_plan_card_port::PlanCards;
use crate::bots_ports::{Cards, Clock, Jitter, LimitsGate, Notices, SessionStop};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, Recipes, RunCtx, LEASE_TTL_MS};
use crate::late_emit::Events;
use crate::switches::Switches;
use notchling_events::kinds::bots::{BotStep, BotWhy, BotsStep};
use notchling_events::spec::Outcome as LogOutcome;
use notchling_events::{Count, Event, Job, Ref};
use notchling_locale as t;
use notchling_work::bots::templates::level_allows;
use notchling_work::bots::{
    due, BotStore, Decision, Due, EventKind, Instance, ItemEvent, Level, LogEvent, Outcome, Run,
    RunStart, Trigger,
};
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

pub const SESSIONS_TOTAL: usize = 5;
pub const SESSIONS_PER_PROJECT: usize = 2;
pub const CARDS_OPEN: usize = 3;
pub const FIVE_HOUR_UNDER: f64 = notchling_engine::delegate::pool::BOT_FIVE_HOUR_UNDER;
pub const WEEKLY_UNDER: f64 = notchling_engine::delegate::pool::BOT_WEEK_UNDER;
pub const BEAT_EVERY_MS: i64 = 60_000;
pub const JITTER_LOW_MS: i64 = 60_000;
pub const JITTER_HIGH_MS: i64 = 600_000;
const DAY_MS: i64 = 86_400_000;
const OFFLINE_BASE_MS: i64 = 60_000;
const OFFLINE_DOUBLINGS: u32 = 5;
const OFFLINE_CAP_MS: i64 = 30 * 60_000;
const GRANT_WARN_MS: i64 = 2 * DAY_MS;
const MACHINE: &str = "local";
const CLOSE_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    NoGrant,
    FiveHour,
    Weekly,
    Unusable,
    Stale,
    LimitReached,
    NoReading,
    NoAccount,
    SignIn,
    AccountHit,
    Sessions,
    SessionsInProject,
    Cards,
    Lease,
    Held,
    Overlap,
    Capped,
    Building,
    PrsWaiting,
    Budget,
    Store,
}

impl Why {
    fn of_limits(self) -> bool {
        matches!(
            self,
            Why::FiveHour
                | Why::Weekly
                | Why::Unusable
                | Why::Stale
                | Why::LimitReached
                | Why::NoReading
                | Why::NoAccount
                | Why::SignIn
                | Why::AccountHit
        )
    }

    fn event(self) -> BotWhy {
        match self {
            Why::NoGrant => BotWhy::NoGrant,
            Why::FiveHour => BotWhy::FiveHour,
            Why::Weekly => BotWhy::Weekly,
            Why::Unusable | Why::Stale | Why::LimitReached | Why::AccountHit => BotWhy::Unusable,
            Why::NoReading => BotWhy::NoReading,
            Why::NoAccount | Why::SignIn => BotWhy::NoAccount,
            Why::Sessions => BotWhy::Sessions,
            Why::SessionsInProject => BotWhy::SessionsInProject,
            Why::Cards => BotWhy::Cards,
            Why::Lease => BotWhy::Lease,
            Why::Held => BotWhy::Held,
            Why::Overlap => BotWhy::Overlap,
            Why::Capped | Why::Building | Why::PrsWaiting => BotWhy::Capped,
            Why::Budget => BotWhy::Budget,
            Why::Store => BotWhy::Store,
        }
    }

    pub(crate) fn plain(self) -> &'static str {
        match self {
            Why::NoGrant => "No active grant allows this bot to run.",
            Why::FiveHour => t::bots::wait_five_hour(),
            Why::Weekly => t::bots::wait_weekly(),
            Why::Unusable => "Usage limits could not be trusted.",
            Why::Stale => "Usage limits are out of date.",
            Why::LimitReached => t::bots::wait_limit_reached(),
            Why::NoReading => "Usage limits could not be read.",
            Why::NoAccount => t::bots::wait_no_account(),
            Why::SignIn => t::bots::review_held_sign_in(),
            Why::AccountHit => t::bots::review_held_hit(),
            Why::Sessions => t::bots::wait_sessions(),
            Why::SessionsInProject => t::bots::wait_sessions_in_project(),
            Why::Cards => t::bots::wait_cards(),
            Why::Lease => "The work item is already held by another run.",
            Why::Held => "This trigger is waiting for a previous hold to clear.",
            Why::Overlap => "A previous run of this trigger is still running.",
            Why::Capped => t::bots::wait_capped(),
            Why::Building => t::bots::wait_building(),
            Why::PrsWaiting => t::bots::wait_prs_waiting(),
            Why::Budget => "The project budget is reached.",
            Why::Store => "Could not read or write bot state.",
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
    bound: Bindings,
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
    since: i64,
    reason: &'static str,
    origin: String,
    cycle: u32,
}

#[derive(Default)]
struct Inner {
    live: HashMap<String, Live>,
    leaving: HashMap<String, Arc<Mutex<Vec<String>>>>,
    holds: HashMap<String, Hold>,
    noticed: HashSet<(String, i64)>,
    unreadable: HashSet<(String, i64)>,
    lineage: HashMap<String, (String, u32)>,
    granted: HashSet<(String, String, String, bool)>,
    budgeted: HashSet<(String, u64)>,
    budget_unknown: HashSet<(String, i64)>,
    workers: Vec<JoinHandle<()>>,
    served: HashMap<String, i64>,
    last_skips: Vec<(Why, u32)>,
    trigger_skips: HashMap<String, (i64, Why)>,
    trigger_holds: HashMap<String, (i64, Why, Option<String>)>,
    waits: waits::Waits,
    busy: usize,
}

impl Inner {
    fn take_out(&mut self, run: &str) -> Option<Live> {
        let live = self.live.remove(run)?;
        self.leaving.insert(run.to_string(), live.held.clone());
        Some(live)
    }

    fn still_works_on(&self, item: &str) -> bool {
        self.leaving.values().any(|held| {
            let held = held.lock().unwrap_or_else(|e| e.into_inner());
            held.iter().any(|h| h == item)
        })
    }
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
    pub plans: Arc<dyn PlanCards>,
    pub jitter: Arc<dyn Jitter>,
    pub switches: Arc<Switches>,
    pub events: Option<Events>,
}

pub struct Dispatcher {
    parts: Parts,
    inner: Mutex<Inner>,
    idle: Condvar,
    pub(crate) generation: AtomicU64,
    verifier: OnceLock<std::sync::Weak<crate::bots_verify::Verifier>>,
    session_stop: OnceLock<Arc<dyn SessionStop>>,
    bot_filter: OnceLock<BotFilter>,
    renewal: OnceLock<Renewal>,
    budget: OnceLock<BudgetGate>,
}

pub type BotFilter = Arc<dyn Fn(&str) -> bool + Send + Sync>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetHold {
    Spent(u64),
    Unknown,
}

pub type BudgetGate = Arc<dyn Fn(&str, i64) -> Option<BudgetHold> + Send + Sync>;
pub type Renewal = Arc<dyn Fn(&str, &str, i64) + Send + Sync>;

fn fire_key(trigger: &str, fire_at: i64) -> String {
    format!("trigger:{trigger}:{fire_at}")
}

fn said_of(why: Why, recipe: &dyn Recipe) -> Option<String> {
    why.of_limits().then(|| recipe.refusals()).flatten()
}

fn opaque(text: &str) -> String {
    let digest = notchling_engine::bridge::net::crypto::sha256_hex(text.as_bytes());
    digest.chars().take(12).collect()
}

impl Dispatcher {
    pub fn new(parts: Parts) -> Arc<Dispatcher> {
        Arc::new(Dispatcher {
            parts,
            inner: Mutex::new(Inner::default()),
            idle: Condvar::new(),
            generation: AtomicU64::new(0),
            verifier: OnceLock::new(),
            session_stop: OnceLock::new(),
            bot_filter: OnceLock::new(),
            renewal: OnceLock::new(),
            budget: OnceLock::new(),
        })
    }

    pub fn bind_verifier(&self, verifier: &Arc<crate::bots_verify::Verifier>) {
        let _ = self.verifier.set(Arc::downgrade(verifier));
    }

    pub(crate) fn verifier_held(&self, project: &str) -> Option<(i64, String)> {
        let verifier = self.verifier.get().and_then(std::sync::Weak::upgrade)?;
        verifier.held(project)
    }

    pub fn bind_session_stop(&self, stop: Arc<dyn SessionStop>) {
        let _ = self.session_stop.set(stop);
    }

    pub fn bind_bot_filter(&self, filter: BotFilter) {
        let _ = self.bot_filter.set(filter);
    }

    pub fn bind_budget(&self, gate: BudgetGate) {
        let _ = self.budget.set(gate);
    }

    pub fn bind_renewal(&self, renewal: Renewal) {
        let _ = self.renewal.set(renewal);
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

    pub(crate) fn live_bindings(&self) -> Vec<(String, Vec<Binding>)> {
        self.lock()
            .live
            .iter()
            .map(|(run, live)| {
                let bound = live.bound.lock().unwrap_or_else(|e| e.into_inner()).clone();
                (run.clone(), bound)
            })
            .collect()
    }

    pub(crate) fn bots_on(&self) -> bool {
        self.parts.switches.bots.is_on()
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.parts.clock.now_ms()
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
        self.log_why(step, why.map(Why::event), count, run);
    }

    fn log_why(&self, step: BotStep, why: Option<BotWhy>, count: u64, run: Option<&str>) {
        let Some(events) = &self.parts.events else {
            return;
        };
        events.push(Event::new(
            &BotsStep {
                step,
                why,
                count: Count(count),
                run: run.map(Ref::<Job>::new),
            },
            LogOutcome::Ok,
            self.parts.clock.now_ms(),
        ));
    }

    pub fn tick(self: &Arc<Self>) -> TickReport {
        let mut report = TickReport::default();
        let now = self.parts.clock.now_ms();
        if !self.parts.switches.bots.is_on() {
            self.tell_waits(now);
            return report;
        }
        report.ran = true;
        let generation = self.generation.load(Ordering::SeqCst);
        self.beat(now);
        self.stop_lowered(None);
        let resumed = self.release_holds(now, generation, &mut report);
        match self.parts.store.list_instances(None, None) {
            Ok(instances) => {
                let mut ready = Vec::new();
                for instance in instances.iter().filter(|i| i.level != Level::Off) {
                    self.notice_grants(instance, now);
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
                self.scan_items(&instances, now, generation, &resumed, &mut report);
                self.reopen_plans(&instances);
            }
            Err(_) => report.skip(Why::Store),
        }
        if let Ok(unknown) = self.parts.store.unknown_levels() {
            self.parts.notices.unknown_levels(&unknown);
        }
        self.tell_waits(now);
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

    pub(crate) fn last_skip(&self, trigger: &Trigger) -> Option<(i64, BotWhy)> {
        let (at, why) = *self.lock().trigger_skips.get(&trigger.id)?;
        (at >= trigger.since).then(|| (at, why.event()))
    }

    pub(crate) fn hold_of(&self, trigger: &Trigger) -> Option<(i64, String)> {
        let inner = self.lock();
        let found = inner
            .trigger_holds
            .get(&trigger.id)
            .map(|(at, why, said)| {
                let said = said.clone().unwrap_or_else(|| why.plain().to_string());
                (*at, said)
            })
            .or_else(|| {
                let parked = inner.holds.get(&trigger.id)?;
                Some((parked.since, parked.reason.to_string()))
            })?;
        (found.0 >= trigger.since).then_some(found)
    }

    pub(crate) fn record_hold(&self, trigger: &str, now: i64, why: Why, said: Option<String>) {
        let mut inner = self.lock();
        let entry = inner
            .trigger_holds
            .entry(trigger.to_string())
            .or_insert((now, why, None));
        entry.1 = why;
        entry.2 = said;
    }

    pub(crate) fn clear_hold(&self, trigger: &str) {
        self.lock().trigger_holds.remove(trigger);
    }

    pub(crate) fn forget_skip(&self, trigger: &str) {
        let mut inner = self.lock();
        inner.trigger_skips.remove(trigger);
        inner.trigger_holds.remove(trigger);
    }

    pub(super) fn note_skip(&self, trigger: &Trigger, now: i64, why: Why, report: &mut TickReport) {
        let mut inner = self.lock();
        let last = inner
            .trigger_skips
            .entry(trigger.id.clone())
            .or_insert((now, why));
        if now >= last.0 {
            *last = (now, why);
        }
        report.skip(why);
    }

    pub(super) fn skip_fire(&self, trigger: &Trigger, now: i64, why: Why, report: &mut TickReport) {
        self.note_skip(trigger, now, why, report);
        self.record_hold(&trigger.id, now, why, None);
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
            if !level_allows(&instance.bot, &trigger.recipe, instance.level) {
                continue;
            }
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
                    self.note_skip(&trigger, now, Why::Overlap, report);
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
}

pub fn check_reading(
    got: Result<Option<crate::bots_ports::ToolLimits>, crate::bots_ports::NoAccount>,
) -> Result<(), Why> {
    let got = got.map_err(|none| match none {
        crate::bots_ports::NoAccount::Free => Why::NoAccount,
        crate::bots_ports::NoAccount::SignIn => Why::SignIn,
        crate::bots_ports::NoAccount::Hit => Why::AccountHit,
    })?;
    let Some(got) = got else {
        return Err(Why::NoReading);
    };
    if got.stale {
        return if got.may_run_stale {
            Ok(())
        } else if got.known_hit {
            Err(Why::LimitReached)
        } else {
            Err(Why::Stale)
        };
    }
    if !got.reading.usable {
        return Err(Why::Unusable);
    }
    if got.reading.five_hour.is_some_and(|p| p >= FIVE_HOUR_UNDER) {
        return Err(Why::FiveHour);
    }
    if got.reading.weekly.is_some_and(|p| p >= WEEKLY_UNDER) {
        return Err(Why::Weekly);
    }
    Ok(())
}

impl Dispatcher {
    fn check_limits_for(
        &self,
        tool: &str,
        model: &str,
        delegated: bool,
        now: i64,
    ) -> Result<(), Why> {
        let got = self.parts.limits.reading_for(tool, model, delegated);
        let err = match check_reading(got) {
            Ok(()) => return Ok(()),
            Err(why) => why,
        };
        if matches!(err, Why::NoReading | Why::Unusable | Why::Stale) {
            self.notice_unreadable(tool, now);
        }
        Err(err)
    }

    fn admit(
        &self,
        instance: &Instance,
        recipe: &dyn Recipe,
        items: &[String],
        now: i64,
    ) -> Result<(), Why> {
        self.admit_from(true, instance, recipe, items, now)
    }

    fn admit_from(
        &self,
        autonomous: bool,
        instance: &Instance,
        recipe: &dyn Recipe,
        items: &[String],
        now: i64,
    ) -> Result<(), Why> {
        self.admit_on((autonomous, recipe.target()), instance, recipe, items, now)
    }

    fn admit_on(
        &self,
        (autonomous, (tool, model)): (bool, (String, String)),
        instance: &Instance,
        recipe: &dyn Recipe,
        items: &[String],
        now: i64,
    ) -> Result<(), Why> {
        if self
            .bot_filter
            .get()
            .is_some_and(|runs| !runs(&instance.bot))
        {
            return Err(Why::NoGrant);
        }
        let grants = self
            .parts
            .store
            .live_grants(&instance.bot, &instance.project, now)
            .map_err(|_| Why::Store)?;
        if grants.is_empty() {
            return Err(Why::NoGrant);
        }
        if autonomous {
            self.check_budget(&instance.project, now)?;
        } else {
            self.warn_budget(&instance.project, now);
        }
        if tool != crate::bots_digest::TOOL {
            self.check_limits_for(&tool, &model, recipe.delegated(), now)?;
        }
        let (total, here) = self.slots_taken(&instance.project, recipe.name());
        if total >= SESSIONS_TOTAL {
            return Err(Why::Sessions);
        }
        if here >= SESSIONS_PER_PROJECT {
            return Err(Why::SessionsInProject);
        }
        if self.parts.cards.open() >= CARDS_OPEN {
            return Err(Why::Cards);
        }
        for item in items {
            if self.lock().still_works_on(item) {
                return Err(Why::Lease);
            }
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
            self.note_skip(trigger, now, Why::Held, report);
            return;
        }
        let item = recipe.item(trigger);
        let items: Vec<String> = item.iter().cloned().collect();
        if let Err(why) = self.admit(instance, recipe.as_ref(), &items, now) {
            self.note_skip(trigger, now, why, report);
            self.record_hold(&trigger.id, now, why, said_of(why, recipe.as_ref()));
            return;
        }
        if !self.permitted(instance, trigger, generation) {
            self.note_skip(trigger, now, Why::Held, report);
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
                    self.clear_hold(&trigger.id);
                    report.fired += 1;
                } else {
                    self.skip_fire(trigger, now, Why::Lease, report);
                }
            }
            Err(_) => self.skip_fire(trigger, now, Why::Store, report),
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
        let bound: Bindings = Arc::new(Mutex::new(Vec::new()));
        let ctx = RunCtx {
            run: run.clone(),
            trigger: trigger.clone(),
            instance: instance.clone(),
            store: self.parts.store.clone(),
            clock: self.parts.clock.clone(),
            held: held.clone(),
            bound: bound.clone(),
        };
        let mut inner = self.lock();
        if !self.permitted(instance, trigger, generation) {
            drop(inner);
            self.abandon(&run.id, &ctx.items(), now);
            return false;
        }
        inner.live.insert(
            run.id.clone(),
            Live {
                cancel: cancel.clone(),
                held,
                bound,
                instance: instance.clone(),
                trigger: trigger.clone(),
                tool: run.tool.clone(),
                last_beat: now,
            },
        );
        inner.busy += 1;
        inner.workers.retain(|w| !w.is_finished());
        let me = self.clone();
        let store = self.parts.store.clone();
        let id = run.id.clone();
        let spawned = std::thread::Builder::new()
            .name("notchling-bots-run".into())
            .spawn(move || {
                let outcome =
                    match std::panic::catch_unwind(AssertUnwindSafe(|| recipe.run(ctx, cancel))) {
                        Ok(outcome) => outcome,
                        Err(_) => {
                            let _ = store.set_run_note(&id, "The run stopped unexpectedly.");
                            RecipeOutcome::Failed
                        }
                    };
                me.finished(&id, outcome);
                let mut inner = me.lock();
                inner.leaving.remove(&id);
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
}

#[path = "dispatch_budget.rs"]
mod budget_gate;
#[path = "dispatch_hold.rs"]
mod hold;
#[path = "dispatch_now.rs"]
mod now;
pub use now::NowRefusal;
#[path = "dispatch_items.rs"]
mod items;
#[path = "dispatch_waits.rs"]
mod waits;
