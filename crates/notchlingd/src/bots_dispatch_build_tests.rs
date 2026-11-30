use crate::bots_dispatch::{Dispatcher, Parts, Why};
use crate::bots_plan_card_port::FakePlanCards;
use crate::bots_ports::{FakeClock, FixedJitter, LimitsGate, NoCards, NoNotices, Reading};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::switches::Switches;
use notchling_engine::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_engine::bots::templates;
use notchling_engine::bots::{
    BotStore, Follow, Grant, Instance, Level, State, TemplateRef, WorkItem,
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
    let store = Arc::new(BotStore::in_memory_for_tests());
    let recipe = FakeRecipe::new(
        templates::BUILD_BUG_RECIPE,
        vec![Script::Finish(RecipeOutcome::Pass); 2],
    );
    store
        .upsert_instance(&Instance {
            bot: "builder".to_string(),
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
            bot: "builder".to_string(),
            project: "p".to_string(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c1".to_string(),
            expires_at: FAR,
        })
        .unwrap();
    for t in templates::builder().triggers("p", 0) {
        store.add_trigger(&t).unwrap();
    }
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: FakeClock::at(10 * HOUR),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new().with(recipe.clone())),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(FakePlanCards::new()),
        jitter: Arc::new(FixedJitter(60_000)),
        switches,
        events: None,
    });
    dispatcher.listen();
    (store, recipe, dispatcher)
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
