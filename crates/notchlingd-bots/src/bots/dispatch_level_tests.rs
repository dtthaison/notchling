use super::*;
use crate::bots_dispatch::NowRefusal;

const BELOW: [Level; 3] = [Level::ReviewOnly, Level::Watch, Level::Off];
const PASS: Script = Script::Finish(RecipeOutcome::Pass);

struct Desk {
    store: Arc<BotStore>,
    clock: Arc<FakeClock>,
    dispatcher: Arc<Dispatcher>,
    queue: Arc<FakeRecipe>,
    plan: Arc<FakeRecipe>,
    build: Arc<FakeRecipe>,
}

fn desk_over(
    script: &[Script],
    limits: impl FnOnce(&Arc<BotStore>) -> Arc<dyn LimitsGate>,
) -> Desk {
    let recipe = |name: &str| FakeRecipe::new(name, script.to_vec());
    let queue = recipe(templates::PLAN_QUEUE_RECIPE);
    let plan = recipe(templates::PLAN_RECIPE);
    let build = recipe(templates::BUILD_BUG_RECIPE);
    let clock = FakeClock::at(10 * HOUR);
    let recipes = Recipes::new()
        .with(queue.clone())
        .with(plan.clone())
        .with(build.clone());
    let store = Arc::new(BotStore::in_memory_for_tests());
    let limits = limits(&store);
    let dispatcher = assemble_in(&store, recipes, true, clock.clone(), limits);
    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap());
    Desk {
        store,
        clock,
        dispatcher,
        queue,
        plan,
        build,
    }
}

fn desk(script: &[Script]) -> Desk {
    desk_over(script, |_| Arc::new(Room))
}

impl Desk {
    fn item(&self, id: &str, state: State) {
        let mut item = WorkItem::new(id, "p", "bug", "Fix it", 1);
        item.state = state;
        item.organization = "personal".to_string();
        self.store.insert_item(&item).unwrap();
    }

    fn watches_the_label(&self) {
        for t in templates::planner().triggers("p", 0) {
            if t.recipe == templates::PLAN_QUEUE_RECIPE {
                self.store.add_trigger(&t).unwrap();
            }
        }
    }

    fn level(&self, level: Level) {
        assert_eq!(self.store.set_level(None, "p", level).unwrap(), 2);
    }

    fn tick(&self) -> crate::bots_dispatch::TickReport {
        let report = self.dispatcher.tick();
        assert!(self.dispatcher.wait_idle(WAIT));
        report
    }

    fn runs(&self) -> [usize; 3] {
        [&self.queue, &self.plan, &self.build].map(|r| r.runs().len())
    }
}

#[test]
fn no_level_below_active_plans_or_builds_and_active_starts_what_waited() {
    for level in BELOW {
        let d = desk(&[PASS; 4]);
        d.watches_the_label();
        d.item("w-1", State::Queued);
        d.item("w-2", State::Building);
        d.level(level);
        for _ in 0..2 {
            let report = d.tick();
            assert_eq!((report.fired, report.resumed), (0, 0), "{level:?}");
            d.clock.advance(5 * 60_000);
        }
        for (bot, recipe) in [
            ("planner", templates::PLAN_QUEUE_RECIPE),
            ("planner", templates::PLAN_RECIPE),
            ("builder", templates::BUILD_BUG_RECIPE),
        ] {
            let asked = d.dispatcher.run_now(bot, "p", recipe, None);
            assert_eq!(asked, Err(NowRefusal::NoBot), "{level:?} {recipe}");
        }
        assert_eq!(d.runs(), [0, 0, 0], "{level:?}");
        d.level(Level::Active);
        d.tick();
        d.tick();
        assert!(d.runs().iter().all(|n| *n > 0), "{level:?} {:?}", d.runs());
    }
}

#[test]
fn one_lowered_bot_leaves_the_other_at_work() {
    for (bot, works) in [
        ("planner", [false, false, true]),
        ("builder", [true, true, false]),
    ] {
        let d = desk(&[PASS; 4]);
        d.watches_the_label();
        d.item("w-1", State::Queued);
        d.item("w-2", State::Building);
        d.store
            .set_level(Some(bot), "p", Level::ReviewOnly)
            .unwrap();
        d.tick();
        d.tick();
        assert_eq!(d.runs().map(|n| n > 0), works, "{bot}");
    }
}

#[test]
fn a_run_ends_when_its_bot_is_lowered_and_starts_again_when_it_is_raised() {
    for level in BELOW {
        for (state, runs) in [(State::Planning, [0, 1, 0]), (State::Building, [0, 0, 1])] {
            let d = desk(&[Script::UntilCancelled, PASS]);
            d.item("w-1", state);
            assert_eq!(d.dispatcher.tick().fired, 1);
            assert_eq!(d.dispatcher.live_runs(), 1);
            d.level(level);
            let report = d.tick();
            assert_eq!(report.fired, 0, "{level:?} {state:?}");
            assert_eq!(d.dispatcher.live_runs(), 0);
            assert_eq!(d.runs(), runs);
            assert_eq!(d.store.get_item("w-1").unwrap().unwrap().state, state);
            assert!(d.store.lease("w-1").unwrap().is_none());
            d.level(Level::Active);
            assert_eq!(d.tick().fired, 1, "{level:?} {state:?}");
            assert_eq!(d.runs(), runs.map(|n| n * 2));
        }
    }
}

#[test]
fn a_parked_run_does_not_come_back_while_its_bot_is_lowered() {
    for level in BELOW {
        for (state, runs) in [(State::Planning, [0, 1, 0]), (State::Building, [0, 0, 1])] {
            let hit = Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 11 * HOUR,
            });
            let d = desk(&[hit, PASS]);
            d.item("w-1", state);
            d.tick();
            assert_eq!(d.dispatcher.holds(), 1);
            d.level(level);
            d.clock.set(13 * HOUR);
            for _ in 0..2 {
                let report = d.tick();
                assert_eq!((report.fired, report.resumed), (0, 0), "{level:?}");
            }
            assert_eq!(d.runs(), runs, "{level:?} {state:?}");
            d.level(Level::Active);
            d.tick();
            assert_eq!(d.runs(), runs.map(|n| n * 2), "{level:?} {state:?}");
        }
    }
}

struct Lowers(Arc<BotStore>, Level);

impl LimitsGate for Lowers {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        self.0.set_level(None, "p", self.1).unwrap();
        Some(Reading::room())
    }
}

#[test]
fn a_level_lowered_while_a_run_is_being_admitted_still_stops_it() {
    for level in BELOW {
        for state in [State::Queued, State::Building] {
            let d = desk_over(&[PASS; 2], |store| Arc::new(Lowers(store.clone(), level)));
            d.item("w-1", state);
            assert_eq!(d.tick().fired, 0, "{level:?} {state:?}");
            assert_eq!(d.runs(), [0, 0, 0], "{level:?} {state:?}");
        }
    }
}

#[test]
fn a_reviewer_still_reviews_below_active() {
    for level in [Level::Active, Level::ReviewOnly, Level::Watch] {
        let heads = FakeRecipe::new(templates::HEADS_RECIPE, vec![PASS]);
        let (store, dispatcher) = assemble(Recipes::new().with(heads.clone()), false);
        let mut reviewer = instance("reviewer");
        reviewer.level = level;
        store.upsert_instance(&reviewer).unwrap();
        store.upsert_grant(&grant("reviewer")).unwrap();
        let spec = templates::find("review-only").unwrap().bots;
        for t in spec[0].triggers("p", 0) {
            if t.recipe == templates::HEADS_RECIPE {
                store.add_trigger(&t).unwrap();
            }
        }
        assert_eq!(dispatcher.tick().fired, 1, "{level:?}");
        assert!(dispatcher.wait_idle(WAIT));
        assert_eq!(heads.runs().len(), 1);
    }
}
