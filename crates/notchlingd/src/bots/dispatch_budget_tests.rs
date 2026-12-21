use crate::bots_dispatch::{BudgetHold, Dispatcher, Parts, TickReport, Why};
use crate::bots_plan_card_port::FakePlanCards;
use crate::bots_ports::{FakeClock, FixedJitter, LimitsGate, NoCards, Notices, Reading};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::switches::Switches;
use notchling_work::bots::templates;
use notchling_work::bots::{
    BotStore, Follow, Grant, Instance, Level, State, TemplateRef, Trigger, TriggerKind, WorkItem,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const FAR: i64 = 1 << 50;

struct Room;

impl LimitsGate for Room {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

const UNKNOWN: u64 = u64::MAX;

#[derive(Default)]
struct Told(Mutex<Vec<(String, u64)>>, Mutex<Vec<(String, i64)>>);

impl Notices for Told {
    fn limit_reached(&self, _tool: &str, _day: i64, _resets_at: i64, _parked: usize) {}

    fn budget_unknown(&self, project: &str, day: i64) {
        self.1
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((project.to_string(), day));
    }

    fn budget_spent(&self, project: &str, resets_at: u64) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((project.to_string(), resets_at));
    }
}

struct Rig {
    store: Arc<BotStore>,
    recipe: Arc<FakeRecipe>,
    dispatcher: Arc<Dispatcher>,
    told: Arc<Told>,
    resets: Arc<AtomicU64>,
}

fn triggers() -> Vec<Trigger> {
    templates::planner()
        .triggers("p", 0)
        .into_iter()
        .filter(|t| matches!(t.kind, TriggerKind::Event { .. }))
        .collect()
}

fn rig(spent_until: u64) -> Rig {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let recipe = FakeRecipe::new(
        templates::PLAN_RECIPE,
        vec![Script::Finish(RecipeOutcome::Pass); 4],
    );
    store
        .upsert_instance(&Instance {
            bot: "planner".to_string(),
            project: "p".to_string(),
            organization: "personal".to_string(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "maintainer".to_string(),
                version: 1,
                hash: "h".to_string(),
            },
        })
        .unwrap();
    store
        .upsert_grant(&Grant {
            bot: "planner".to_string(),
            project: "p".to_string(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c1".to_string(),
            expires_at: FAR,
        })
        .unwrap();
    for t in triggers() {
        store.add_trigger(&t).unwrap();
    }
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let told = Arc::new(Told::default());
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: FakeClock::at(10 * HOUR),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new().with(recipe.clone())),
        notices: told.clone(),
        cards: Arc::new(NoCards),
        plans: Arc::new(FakePlanCards::new()),
        jitter: Arc::new(FixedJitter(60_000)),
        switches,
        events: None,
    });
    let resets = Arc::new(AtomicU64::new(spent_until));
    let gate = resets.clone();
    dispatcher.bind_budget(Arc::new(move |project, _now| {
        assert_eq!(project, "p");
        match gate.load(Ordering::SeqCst) {
            0 => None,
            UNKNOWN => Some(BudgetHold::Unknown),
            at => Some(BudgetHold::Spent(at)),
        }
    }));
    dispatcher.listen();
    Rig {
        store,
        recipe,
        dispatcher,
        told,
        resets,
    }
}

fn queue(r: &Rig, id: &str) {
    let mut item = WorkItem::new(id, "p", "bug", "Fix it", 1);
    item.state = State::Queued;
    item.organization = "personal".to_string();
    r.store.insert_item(&item).unwrap();
}

fn tick(r: &Rig) -> TickReport {
    let report = r.dispatcher.tick();
    assert!(r.dispatcher.wait_idle(Duration::from_secs(10)));
    report
}

fn cards(r: &Rig) -> Vec<(String, u64)> {
    r.told.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[test]
fn a_spent_budget_makes_new_autonomous_work_wait_and_raises_one_card() {
    let r = rig(1_800_000_000);
    queue(&r, "w-1");
    let first = tick(&r);
    assert_eq!(first.fired, 0);
    assert_eq!(first.skipped(Why::Budget), 1);
    assert!(r.recipe.runs().is_empty());
    assert_eq!(cards(&r), vec![("p".to_string(), 1_800_000_000)]);
    let second = tick(&r);
    assert_eq!(second.skipped(Why::Budget), 1);
    assert_eq!(cards(&r).len(), 1);
}

fn unknowns(r: &Rig) -> Vec<(String, i64)> {
    r.told.1.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[test]
fn an_unreadable_budget_waits_without_a_spent_card_and_tells_once_a_day() {
    let r = rig(UNKNOWN);
    queue(&r, "w-1");
    let first = tick(&r);
    assert_eq!(first.fired, 0);
    assert_eq!(first.skipped(Why::Budget), 1);
    assert!(r.recipe.runs().is_empty());
    assert!(cards(&r).is_empty());
    assert_eq!(unknowns(&r).len(), 1);
    tick(&r);
    tick(&r);
    assert_eq!(unknowns(&r).len(), 1);
    assert!(cards(&r).is_empty());
    r.resets.store(0, Ordering::SeqCst);
    assert_eq!(tick(&r).fired, 1);
}

#[test]
fn the_unreadable_notice_memory_drops_past_days() {
    let r = rig(UNKNOWN);
    let day = 86_400_000;
    for now in [day, day, 2 * day, day] {
        assert_eq!(r.dispatcher.check_budget("o/r", now), Err(Why::Budget));
    }
    let days: Vec<i64> = unknowns(&r).into_iter().map(|(_, d)| d).collect();
    assert_eq!(days, vec![1, 2, 1]);
}

#[test]
fn an_unreadable_budget_does_not_stop_work_started_by_hand() {
    let r = rig(UNKNOWN);
    let started = r
        .dispatcher
        .run_now("planner", "p", templates::PLAN_RECIPE, None);
    assert!(started.is_ok(), "{started:?}");
    assert!(r.dispatcher.wait_idle(Duration::from_secs(10)));
    assert!(cards(&r).is_empty());
}

#[test]
fn the_unreadable_card_has_a_stable_id_for_the_day() {
    let first = crate::bots_real::budget_unknown_item("o/r", 20_000, 1);
    let later = crate::bots_real::budget_unknown_item("o/r", 20_000, 999);
    assert_eq!(first.id, later.id);
    assert_ne!(
        first.id,
        crate::bots_real::budget_unknown_item("o/r", 20_001, 1).id
    );
}

#[test]
fn work_starts_when_the_budget_resets() {
    let r = rig(1_800_000_000);
    queue(&r, "w-1");
    assert_eq!(tick(&r).fired, 0);
    r.resets.store(0, Ordering::SeqCst);
    assert_eq!(tick(&r).fired, 1);
    assert_eq!(r.recipe.runs().len(), 1);
}

#[test]
fn a_budget_with_room_raises_no_card() {
    let r = rig(0);
    queue(&r, "w-1");
    assert_eq!(tick(&r).fired, 1);
    assert!(cards(&r).is_empty());
}

#[test]
fn a_new_window_gets_its_own_card() {
    let r = rig(1_800_000_000);
    queue(&r, "w-1");
    tick(&r);
    r.resets.store(1_800_086_400, Ordering::SeqCst);
    tick(&r);
    assert_eq!(
        cards(&r),
        vec![
            ("p".to_string(), 1_800_000_000),
            ("p".to_string(), 1_800_086_400)
        ]
    );
}

#[test]
fn work_started_by_hand_still_runs_and_only_warns_once() {
    let r = rig(1_800_000_000);
    let started = r
        .dispatcher
        .run_now("planner", "p", templates::PLAN_RECIPE, None);
    assert!(started.is_ok(), "{started:?}");
    assert!(r.dispatcher.wait_idle(Duration::from_secs(10)));
    assert_eq!(r.recipe.runs().len(), 1);
    assert_eq!(cards(&r).len(), 1);
    let _ = r
        .dispatcher
        .run_now("planner", "p", templates::PLAN_RECIPE, None);
    assert!(r.dispatcher.wait_idle(Duration::from_secs(10)));
    assert_eq!(cards(&r).len(), 1);
}
