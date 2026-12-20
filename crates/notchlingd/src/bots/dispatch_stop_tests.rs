use super::*;
use crate::bots_dispatch::TickReport;

#[test]
fn a_switch_flipped_between_the_tick_and_the_launch_starts_nothing() {
    let recipe = FakeRecipe::on_item("r", "w1", vec![Script::UntilCancelled]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    *r.limits.flip.lock().expect("flip") = Some(r.switches.bots.clone());
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(r.dispatcher.live_runs(), 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert!(recipe.runs().is_empty());
    assert!(r.store.lease("w1").expect("lease").is_none());
}

#[test]
fn a_stop_all_between_the_tick_and_the_launch_starts_nothing() {
    let recipe = FakeRecipe::new("r", vec![Script::UntilCancelled]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    let generation = r.dispatcher.generation.load(Ordering::SeqCst);
    r.dispatcher.stop_all();
    let run = Run {
        id: "late".to_string(),
        item: None,
        trigger: Some("t1".to_string()),
        machine: "local".to_string(),
        tool: "claude".to_string(),
        model: String::new(),
        idem_key: "late".to_string(),
        started: 0,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&run).expect("run");
    let trigger = r.store.list_triggers("reviewer", "p").expect("t").remove(0);
    let launched = r.dispatcher.launch(
        &instance("p"),
        &trigger,
        recipe.clone(),
        run,
        Vec::new(),
        (10 * HOUR, generation),
    );
    assert!(!launched);
    assert_eq!(r.dispatcher.live_runs(), 0);
    assert!(recipe.runs().is_empty());
}

#[test]
fn stopping_a_project_cancels_its_live_runs_and_only_its_own() {
    let recipe = FakeRecipe::new("r", vec![Script::UntilCancelled; 2]);
    let r = rig(Recipes::new().with(recipe.clone()));
    for project in ["p", "q"] {
        r.store
            .upsert_instance(&instance(project))
            .expect("instance");
        r.store.upsert_grant(&grant(project)).expect("grant");
        r.store
            .add_trigger(&one_off(&format!("t-{project}"), project, "r", HOUR))
            .expect("trigger");
    }
    r.switches.bots.set(true);
    assert_eq!(r.dispatcher.tick().fired, 2);
    assert_eq!(r.dispatcher.live_runs(), 2);
    assert_eq!(r.dispatcher.stop_project("p"), 1);
    assert_eq!(r.dispatcher.live_runs(), 1);
    assert_eq!(
        runs_of(&r, "t-p")[0].outcome,
        Some(Outcome::Interrupted),
        "the stopped project's run is interrupted"
    );
    assert_eq!(runs_of(&r, "t-q")[0].outcome, None);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn a_paused_project_does_not_resume_until_it_is_resumed() {
    let recipe = FakeRecipe::on_item(
        "r",
        "w1",
        vec![Script::Finish(RecipeOutcome::LimitHit {
            resets_at: 11 * HOUR,
        })],
    );
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.dispatcher.holds(), 1);
    r.store.set_paused(Some("p"), true).expect("pause");
    r.dispatcher.stop_project("p");
    r.clock.set(12 * HOUR);
    assert_eq!(r.dispatcher.tick().resumed, 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(recipe.runs().len(), 1);
    assert_eq!(r.dispatcher.holds(), 1);
    r.store.set_paused(Some("p"), false).expect("resume");
    assert_eq!(r.dispatcher.tick().resumed, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(recipe.runs().len(), 2);
}

#[test]
fn a_panicking_recipe_ends_its_run_and_frees_its_slot() {
    struct Panics;
    impl crate::bots_recipe::Recipe for Panics {
        fn name(&self) -> &str {
            "r"
        }
        fn run(
            &self,
            _ctx: crate::bots_recipe::RunCtx,
            _cancel: crate::bots_recipe::CancelToken,
        ) -> RecipeOutcome {
            panic!("recipe bug");
        }
    }
    let r = rig(Recipes::new().with(Arc::new(Panics)));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.dispatcher.live_runs(), 0);
    assert_eq!(runs_of(&r, "t1")[0].outcome, Some(Outcome::Failed));
}

#[test]
fn an_unchanged_set_of_skips_is_logged_once() {
    let r = rig(Recipes::new());
    let mut report = TickReport::default();
    report.skip(Why::NoGrant);
    assert_eq!(r.dispatcher.fresh_skips(&report).len(), 1);
    assert!(r.dispatcher.fresh_skips(&report).is_empty());
    report.skip(Why::Cards);
    assert_eq!(r.dispatcher.fresh_skips(&report).len(), 2);
}

#[test]
fn run_ids_do_not_carry_the_project_name() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("secret-project:reviewer:r", "p", "r", HOUR)]);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let id = runs_of(&r, "secret-project:reviewer:r")[0].id.clone();
    assert!(!id.contains("secret"));
}

#[test]
fn project_stop_reaches_the_verifier_before_its_job_runs() {
    use crate::bots_verify::tests::{rig_with, PROJECT};
    let r = rig(Recipes::new());
    let v = rig_with("verify-stop", "maintainer", true);
    r.dispatcher.bind_verifier(&v.verifier);
    v.put(7, "reproduction");
    v.verifier.start(&v.target(), 7).unwrap();
    assert_eq!(r.dispatcher.stop_project("elsewhere"), 0);
    assert_eq!(r.dispatcher.stop_project(PROJECT), 1);
    assert!(v.verifier.flying(&v.target().repo, 7));
    v.run_jobs();
    assert!(v.stored(7).is_none());
    assert!(!v.verifier.flying(&v.target().repo, 7));
}
