use super::*;
use notchling_work::bots::Detail;

struct Floor {
    store: Arc<BotStore>,
    dispatcher: Arc<Dispatcher>,
    heads: Arc<FakeRecipe>,
    plan: Arc<FakeRecipe>,
    build: Arc<FakeRecipe>,
}

impl Floor {
    fn item(&self, id: &str, state: State) {
        let mut item = WorkItem::new(id, "p", "bug", "Fix it", 1);
        item.state = state;
        item.organization = "personal".to_string();
        self.store.insert_item(&item).unwrap();
    }

    fn goes_to(&self, id: &str, step: Detail) {
        let store = &self.store;
        store.apply(id, ItemEvent::BuildPassed, 2, None).unwrap();
        store.apply(id, ItemEvent::Step(step), 3, None).unwrap();
    }

    fn reviewer_comes_in(&self) {
        self.store.upsert_instance(&instance("reviewer")).unwrap();
        self.store.upsert_grant(&grant("reviewer")).unwrap();
        for t in templates::find("review-only").unwrap().bots[0].triggers("p", 0) {
            if t.recipe == templates::HEADS_RECIPE {
                self.store.add_trigger(&t).unwrap();
            }
        }
    }
}

fn two_builds() -> Floor {
    let busy = |name: &str| FakeRecipe::new(name, vec![Script::UntilCancelled; 3]);
    let heads = busy(templates::HEADS_RECIPE);
    let plan = busy(templates::PLAN_RECIPE);
    let build = busy(templates::BUILD_BUG_RECIPE);
    let recipes = Recipes::new()
        .with(heads.clone())
        .with(plan.clone())
        .with(build.clone());
    let (store, dispatcher) = assemble(recipes, true);
    let powers = default_powers(writer_pick(), step_up_pick());
    store
        .set_grant_powers("builder", "p", "c1", &powers, 1)
        .unwrap();
    let floor = Floor {
        store,
        dispatcher,
        heads,
        plan,
        build,
    };
    floor.item("w-1", State::Building);
    floor.item("w-2", State::Building);
    assert_eq!(floor.dispatcher.tick().fired, 2);
    floor
}

#[test]
fn builds_that_only_wait_for_ci_leave_their_slots_to_the_other_bots() {
    let f = two_builds();
    f.goes_to("w-1", Detail::Ci);
    f.goes_to("w-2", Detail::Ci);
    f.reviewer_comes_in();
    f.item("w-3", State::Queued);
    assert_eq!(f.dispatcher.tick().fired, 2);
    assert_eq!(f.dispatcher.live_runs(), 4);
    f.dispatcher.close();
    assert_eq!(f.heads.runs().len(), 1);
    assert_eq!(f.plan.runs().len(), 1);
}

#[test]
fn a_build_that_still_works_keeps_its_slot() {
    for step in [None, Some(Detail::Publishing)] {
        let f = two_builds();
        if let Some(step) = step {
            f.goes_to("w-1", step);
            f.goes_to("w-2", step);
        }
        f.reviewer_comes_in();
        let report = f.dispatcher.tick();
        assert_eq!(report.fired, 0, "{step:?}");
        assert_eq!(report.skipped(Why::SessionsInProject), 1, "{step:?}");
        f.dispatcher.close();
        assert!(f.heads.runs().is_empty());
    }
}

#[test]
fn a_third_build_does_not_take_the_slot_of_one_that_waits_for_ci() {
    let f = two_builds();
    f.goes_to("w-1", Detail::Ci);
    f.goes_to("w-2", Detail::Ci);
    f.item("w-3", State::Building);
    let report = f.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::SessionsInProject), 1);
    f.dispatcher.close();
    assert_eq!(f.build.runs().len(), 2);
}
