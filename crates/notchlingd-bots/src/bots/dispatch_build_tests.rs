use crate::bots_dispatch::{Dispatcher, Parts, Why};
use crate::bots_plan_card_port::FakePlanCards;
use crate::bots_ports::{FakeClock, FixedJitter, LimitsGate, NoCards, NoNotices, Reading};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::switches::Switches;
use notchling_work::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_work::bots::templates;
use notchling_work::bots::{
    BotStore, Follow, Grant, Instance, ItemEvent, Level, State, TemplateRef, TriggerKind, WorkItem,
};
use std::sync::Arc;
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const FAR: i64 = 1 << 50;
const WAIT: Duration = Duration::from_secs(10);

struct Room;

impl LimitsGate for Room {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

fn rig() -> (Arc<BotStore>, Arc<FakeRecipe>, Arc<Dispatcher>) {
    let recipe = FakeRecipe::new(
        templates::BUILD_BUG_RECIPE,
        vec![Script::Finish(RecipeOutcome::Pass); 2],
    );
    let (store, dispatcher) = assemble(Recipes::new().with(recipe.clone()), false);
    (store, recipe, dispatcher)
}

fn instance(bot: &str) -> Instance {
    Instance {
        bot: bot.to_string(),
        project: "p".to_string(),
        organization: "personal".to_string(),
        level: Level::Active,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "maintainer".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn grant(bot: &str) -> Grant {
    Grant {
        bot: bot.to_string(),
        project: "p".to_string(),
        tools: Vec::new(),
        paths: Vec::new(),
        network: Vec::new(),
        commands: Vec::new(),
        card_id: "c1".to_string(),
        expires_at: FAR,
    }
}

fn assemble(recipes: Recipes, planner: bool) -> (Arc<BotStore>, Arc<Dispatcher>) {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let dispatcher = assemble_in(&store, recipes, planner, clock, Arc::new(Room));
    (store, dispatcher)
}

fn assemble_in(
    store: &Arc<BotStore>,
    recipes: Recipes,
    planner: bool,
    clock: Arc<FakeClock>,
    limits: Arc<dyn LimitsGate>,
) -> Arc<Dispatcher> {
    store.upsert_instance(&instance("builder")).unwrap();
    store.upsert_grant(&grant("builder")).unwrap();
    for t in templates::builder().triggers("p", 0) {
        store.add_trigger(&t).unwrap();
    }
    if planner {
        store.upsert_instance(&instance("planner")).unwrap();
        store.upsert_grant(&grant("planner")).unwrap();
        for t in templates::planner().triggers("p", 0) {
            if matches!(t.kind, TriggerKind::Event { .. }) {
                store.add_trigger(&t).unwrap();
            }
        }
    }
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock,
        limits,
        recipes: Arc::new(recipes),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(FakePlanCards::new()),
        jitter: Arc::new(FixedJitter(60_000)),
        switches,
        events: None,
    });
    dispatcher.listen();
    dispatcher
}

#[test]
fn a_building_item_waits_for_a_grant_that_carries_the_build_powers() {
    let (store, recipe, dispatcher) = rig();
    let mut item = WorkItem::new("w-1", "p", "bug", "Fix it", 1);
    item.state = State::Building;
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();

    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.skipped(Why::NoGrant), 1);
    assert_eq!(report.fired, 0);
    assert!(recipe.runs().is_empty());

    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap());
    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.skipped(Why::NoGrant), 0);
    assert_eq!(report.fired, 1);
    assert_eq!(recipe.runs().len(), 1);
}

#[test]
fn a_grant_without_the_checks_power_is_no_grant_for_a_building_item() {
    let (store, recipe, dispatcher) = rig();
    let mut item = WorkItem::new("w-1", "p", "bug", "Fix it", 1);
    item.state = State::Building;
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();
    let mut powers = default_powers(writer_pick(), step_up_pick());
    powers.checks = false;
    store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap();
    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.skipped(Why::NoGrant), 1);
    assert!(recipe.runs().is_empty());
}

#[test]
fn a_build_run_after_a_plan_run_on_the_same_item_fires_under_its_own_id() {
    let plan = FakeRecipe::new(
        templates::PLAN_RECIPE,
        vec![Script::Finish(RecipeOutcome::Pass); 2],
    );
    let build = FakeRecipe::new(
        templates::BUILD_BUG_RECIPE,
        vec![Script::Finish(RecipeOutcome::Pass); 2],
    );
    let recipes = Recipes::new().with(plan.clone()).with(build.clone());
    let (store, dispatcher) = assemble(recipes, true);
    let mut item = WorkItem::new("w-1", "p", "bug", "Fix it", 1);
    item.state = State::Queued;
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();

    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.fired, 1);
    assert_eq!(plan.runs().len(), 1);
    assert!(build.runs().is_empty());

    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap());
    store.apply("w-1", ItemEvent::Started, 2, None).unwrap();
    store.apply("w-1", ItemEvent::PlanReady, 3, None).unwrap();
    store
        .apply("w-1", ItemEvent::PlanApproved, 4, None)
        .unwrap();
    assert_eq!(
        store.get_item("w-1").unwrap().unwrap().state,
        State::Building
    );

    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.fired, 1);
    assert_eq!(build.runs().len(), 1);
    assert_ne!(plan.runs()[0], build.runs()[0]);
}

#[test]
fn a_grant_whose_writer_the_builder_cannot_run_is_no_grant() {
    let (store, recipe, dispatcher) = rig();
    let mut item = WorkItem::new("w-1", "p", "bug", "Fix it", 1);
    item.state = State::Building;
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();
    let mut powers = default_powers(writer_pick(), step_up_pick());
    powers.writer.tool = "agy".to_string();
    store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap();
    let report = dispatcher.tick();
    assert!(dispatcher.wait_idle(WAIT));
    assert_eq!(report.skipped(Why::NoGrant), 1);
    assert!(recipe.runs().is_empty());
}

#[path = "dispatch_leaving_tests.rs"]
mod leaving;

#[path = "dispatch_level_tests.rs"]
mod levels;

#[path = "dispatch_slot_tests.rs"]
mod slots;
