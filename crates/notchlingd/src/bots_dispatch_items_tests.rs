use super::PLAN_DAILY_CAP;
use crate::bots_dispatch::{Dispatcher, Parts, TickReport, Why};
use crate::bots_plan_card_port::{FakePlanCards, NoPlanCards};
use crate::bots_ports::{Clock, FakeClock, FixedJitter, LimitsGate, NoCards, NoNotices, Reading};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::switches::Switches;
use notchling_engine::bots::templates;
use notchling_engine::bots::{
    BotStore, Follow, Grant, Instance, ItemEvent, Level, Resume, State, TemplateRef, Trigger,
    TriggerKind, WorkItem,
};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const FAR: i64 = 1 << 50;
const WAIT: Duration = Duration::from_secs(10);

struct Room;

impl LimitsGate for Room {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

struct Rig {
    store: Arc<BotStore>,
    clock: Arc<FakeClock>,
    recipe: Arc<FakeRecipe>,
    plans: Arc<FakePlanCards>,
    dispatcher: Arc<Dispatcher>,
}

fn instance(level: Level) -> Instance {
    Instance {
        bot: "planner".to_string(),
        project: "p".to_string(),
        organization: "personal".to_string(),
        level,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "maintainer".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn triggers() -> Vec<Trigger> {
    templates::planner()
        .triggers("p", 0)
        .into_iter()
        .filter(|t| matches!(t.kind, TriggerKind::Event { .. }))
        .collect()
}

fn rig(level: Level, recipes: usize) -> Rig {
    rig_with_scripts(level, vec![Script::Finish(RecipeOutcome::Pass); recipes])
}

fn rig_with_scripts(level: Level, scripts: Vec<Script>) -> Rig {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let recipe = FakeRecipe::new(templates::PLAN_RECIPE, scripts);
    store.upsert_instance(&instance(level)).unwrap();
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
    let plans = Arc::new(FakePlanCards::new());
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new().with(recipe.clone())),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: plans.clone(),
        jitter: Arc::new(FixedJitter(60_000)),
        switches,
        events: None,
    });
    dispatcher.listen();
    Rig {
        store,
        clock,
        recipe,
        plans,
        dispatcher,
    }
}

fn item(id: &str, state: State, org: &str) -> WorkItem {
    let mut item = WorkItem::new(id, "p", "bug", "Fix it", 1);
    item.state = state;
    item.organization = org.to_string();
    item
}

fn tick(r: &Rig) -> crate::bots_dispatch::TickReport {
    let report = r.dispatcher.tick();
    assert!(r.dispatcher.wait_idle(WAIT));
    report
}

#[test]
fn a_queued_item_fires_the_plan_recipe_once_while_it_is_leased_or_planned() {
    let r = rig(Level::Active, 3);
    r.store
        .insert_item(&item("w-1", State::Queued, "personal"))
        .unwrap();
    let report = tick(&r);
    assert_eq!(report.fired, 1);
    assert_eq!(r.recipe.runs().len(), 1);
    let attempts = r.store.plan_attempts("w-1").unwrap();
    assert_eq!(attempts.ended, 1);
    assert_eq!(attempts.failed, 0);
}

#[test]
fn a_planning_item_fires_too_and_a_waiting_one_does_not() {
    let r = rig(Level::Active, 3);
    r.store
        .insert_item(&item("w-1", State::Planning, "personal"))
        .unwrap();
    r.store
        .insert_item(&item(
            "w-2",
            State::WaitingForYou(notchling_engine::bots::Ask::Plan),
            "personal",
        ))
        .unwrap();
    assert_eq!(tick(&r).fired, 1);
    assert_eq!(r.store.plan_attempts("w-2").unwrap().ended, 0);
}

#[test]
fn an_item_parked_after_it_was_listed_does_not_fire_again() {
    let r = rig(Level::Active, 3);
    r.store
        .insert_item(&item("w-1", State::Planning, "personal"))
        .unwrap();
    let listed = r.store.get_item("w-1").unwrap().unwrap();
    let now = r.clock.now_ms();
    r.store
        .apply(
            "w-1",
            ItemEvent::LimitHit {
                resets_at: 11 * HOUR,
            },
            now,
            None,
        )
        .unwrap();
    assert_eq!(
        r.store.get_item("w-1").unwrap().unwrap().state,
        State::Parked(Resume::Planning)
    );
    let planning = triggers()
        .into_iter()
        .find(|t| super::state_of(t) == Some(State::Planning))
        .unwrap();
    let generation = r.dispatcher.generation.load(Ordering::SeqCst);
    let mut report = TickReport::default();
    r.dispatcher.fire_item(
        &instance(Level::Active),
        &planning,
        &listed,
        (now, generation),
        &mut report,
    );
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(report.fired, 0);
    assert!(r.recipe.runs().is_empty());
}

#[test]
fn a_held_item_and_an_item_of_another_organization_are_left_alone() {
    let r = rig(Level::Active, 3);
    let mut held = item("w-1", State::Queued, "personal");
    held.held = true;
    r.store.insert_item(&held).unwrap();
    r.store
        .insert_item(&item("w-2", State::Queued, "someone-else"))
        .unwrap();
    assert_eq!(tick(&r).fired, 0);
    assert!(r.recipe.runs().is_empty());
}

#[test]
fn an_off_or_paused_instance_fires_nothing() {
    let off = rig(Level::Off, 3);
    off.store
        .insert_item(&item("w-1", State::Queued, "personal"))
        .unwrap();
    assert_eq!(tick(&off).fired, 0);
    let paused = rig(Level::Active, 3);
    paused
        .store
        .insert_item(&item("w-1", State::Queued, "personal"))
        .unwrap();
    paused.store.set_paused(Some("p"), true).unwrap();
    assert_eq!(tick(&paused).fired, 0);
    paused.store.set_paused(Some("p"), false).unwrap();
    assert_eq!(tick(&paused).fired, 1);
}

#[test]
fn the_sixth_plan_run_of_a_day_is_capped_and_the_next_day_runs_again() {
    let r = rig(Level::Active, 12);
    let mut ids: [String; 6] = std::array::from_fn(|n| format!("w-{n}"));
    for id in &ids {
        let mut queued = item(id, State::Queued, "personal");
        queued.held = true;
        r.store.insert_item(&queued).unwrap();
    }

    let try_plan = |id: &str| {
        let now = r.dispatcher.now_ms();
        assert!(r.store.set_held(id, false, "test", None, now).unwrap());
        let report = tick(&r);
        assert!(r.store.set_held(id, true, "test", None, now).unwrap());
        report
    };
    let check_day = |ids: &[String; 6]| {
        let (sixth, first_five) = ids.split_last().unwrap();
        for id in first_five {
            let report = try_plan(id);
            assert_eq!(report.fired, 1, "{id} {report:?}");
        }
        let capped = try_plan(sixth);
        assert_eq!(capped.fired, 0);
        assert_eq!(capped.skipped(Why::Capped), 1);
    };

    check_day(&ids);
    assert_eq!(r.recipe.runs().len() as u32, PLAN_DAILY_CAP);

    r.clock.advance(DAY - 1_000);
    let again = try_plan(&ids[5]);
    assert_eq!(again.fired, 0);
    assert_eq!(again.skipped(Why::Capped), 1);

    r.clock.advance(2_000);
    ids.rotate_right(1);
    check_day(&ids);
    assert_eq!(r.recipe.runs().len() as u32, 2 * PLAN_DAILY_CAP);
}

#[test]
fn rereview_resumed_plans_count_toward_the_cap_and_failure_total() {
    let r = rig_with_scripts(
        Level::Active,
        vec![
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 11 * HOUR,
            }),
            Script::Finish(RecipeOutcome::Offline),
            Script::Finish(RecipeOutcome::Failed),
        ],
    );
    r.store
        .insert_item(&item("w-1", State::Planning, "personal"))
        .unwrap();
    assert_eq!(tick(&r).fired, 1);
    r.clock.set(12 * HOUR);
    assert_eq!(tick(&r).resumed, 1);
    assert_eq!(r.store.plan_runs_since("p", 0).unwrap(), 1);
    for n in 0..PLAN_DAILY_CAP - 1 {
        let run = notchling_engine::bots::Run {
            id: format!("seed-{n}"),
            item: None,
            trigger: Some(triggers()[0].id.clone()),
            machine: "local".into(),
            tool: "claude".into(),
            model: String::new(),
            idem_key: format!("plan:other-{n}:0"),
            started: 9 * HOUR + i64::from(n),
            ended: None,
            outcome: None,
        };
        r.store.start_run(&run).unwrap();
        r.store
            .end_run(&run.id, run.started, notchling_engine::bots::Outcome::Pass)
            .unwrap();
    }
    r.clock.set(13 * HOUR);
    let capped = tick(&r);
    assert_eq!(capped.resumed, 0);
    assert_eq!(capped.skipped(Why::Capped), 1);
    r.clock.set(DAY + 9 * HOUR + 1);
    assert_eq!(tick(&r).resumed, 1);
    assert_eq!(
        r.store.plan_runs_since("p", 9 * HOUR + 1).unwrap(),
        PLAN_DAILY_CAP
    );
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 1);
    let runs = r.recipe.runs();
    let resumed = r.store.get_run(&runs[2]).unwrap().unwrap();
    assert_eq!(resumed.idem_key, "plan:w-1:r2");
}

#[test]
fn a_plan_run_needs_the_recipe_to_be_registered() {
    let r = rig(Level::Active, 1);
    let bare = Dispatcher::new(Parts {
        store: r.store.clone(),
        clock: r.clock.clone(),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new()),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(60_000)),
        switches: {
            let s = Arc::new(Switches::off());
            s.bots.set(true);
            s
        },
        events: None,
    });
    r.store
        .insert_item(&item("w-1", State::Queued, "personal"))
        .unwrap();
    assert_eq!(bare.tick().fired, 0);
}

fn waiting_plan(id: &str, org: &str) -> WorkItem {
    let mut waiting = item(
        id,
        State::WaitingForYou(notchling_engine::bots::Ask::Plan),
        org,
    );
    waiting.spec = Some(r#"{"v":1,"goal":"g","outside":false}"#.to_string());
    waiting.issue = Some(5);
    waiting.pinned_sha = Some("sha".to_string());
    waiting
}

fn reopened(r: &Rig) -> Vec<String> {
    let mut ids: Vec<String> = r.plans.opened().into_iter().map(|(id, _)| id).collect();
    ids.sort();
    ids.dedup();
    ids
}

#[test]
fn a_waiting_plan_gets_its_card_opened_again_each_tick() {
    let r = rig(Level::Active, 1);
    r.store
        .insert_item(&waiting_plan("w-1", "personal"))
        .unwrap();
    tick(&r);
    tick(&r);
    assert_eq!(r.plans.opened().len(), 2);
    assert_eq!(reopened(&r), ["w-1"]);
    let (_, input) = &r.plans.opened()[0];
    assert_eq!(input.issue, 5);
    assert_eq!(input.issue_sha, "sha");
    assert!(!input.outside);
}

#[test]
fn a_held_plan_a_plan_of_another_organization_and_other_states_get_no_card() {
    let r = rig(Level::Active, 1);
    let mut held = waiting_plan("w-1", "personal");
    held.held = true;
    r.store.insert_item(&held).unwrap();
    r.store
        .insert_item(&waiting_plan("w-2", "someone-else"))
        .unwrap();
    let mut building = waiting_plan("w-3", "personal");
    building.state = State::Building;
    r.store.insert_item(&building).unwrap();
    let mut rejected = waiting_plan("w-4", "personal");
    rejected.state = State::Closed;
    r.store.insert_item(&rejected).unwrap();
    tick(&r);
    assert!(r.plans.opened().is_empty());
}

#[test]
fn an_off_instance_reopens_no_plan_card() {
    let r = rig(Level::Off, 1);
    r.store
        .insert_item(&waiting_plan("w-1", "personal"))
        .unwrap();
    tick(&r);
    assert!(r.plans.opened().is_empty());
}
