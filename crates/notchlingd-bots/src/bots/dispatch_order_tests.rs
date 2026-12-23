use super::*;

fn six_projects(r: &Rig, at: i64) {
    for n in 0..6 {
        let project = format!("p{n}");
        r.store
            .upsert_instance(&instance(&project))
            .expect("instance");
        r.store.upsert_grant(&grant(&project)).expect("grant");
        r.store
            .add_trigger(&one_off(&format!("t{n}"), &project, "r", at))
            .expect("trigger");
    }
    r.switches.bots.set(true);
}

fn six_recipes() -> Recipes {
    Recipes::new().with(FakeRecipe::new("r", vec![Script::UntilCancelled; 6]))
}

#[test]
fn a_paused_instance_does_not_fire() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.set_paused(Some("p"), true).expect("pause");
    assert_eq!(r.dispatcher.tick().fired, 0);
    assert!(recipe.runs().is_empty());
    r.store.set_paused(Some("p"), false).expect("resume");
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn a_low_priority_project_waits_when_there_is_no_room() {
    let r = rig(six_recipes());
    six_projects(&r, HOUR);
    r.store.set_project_priority("p0", "low").expect("priority");
    r.store
        .set_project_priority("p5", "high")
        .expect("priority");
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 5);
    assert_eq!(report.skipped(Why::Sessions), 1);
    assert!(runs_of(&r, "t0").is_empty());
    assert_eq!(runs_of(&r, "t5").len(), 1);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn the_oldest_fire_goes_first_among_equal_projects() {
    let r = rig(six_recipes());
    r.store.upsert_instance(&instance("p")).expect("instance");
    r.store.upsert_grant(&grant("p")).expect("grant");
    six_projects(&r, 2 * HOUR);
    r.store
        .add_trigger(&one_off("old", "p", "r", HOUR))
        .expect("trigger");
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 5);
    assert_eq!(runs_of(&r, "old").len(), 1);
    assert_eq!(report.skipped(Why::Sessions), 2);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn the_project_served_longest_ago_goes_first() {
    let r = rig(six_recipes());
    r.store.upsert_instance(&instance("p0")).expect("instance");
    r.store.upsert_grant(&grant("p0")).expect("grant");
    r.store
        .add_trigger(&one_off("first", "p0", "r", HOUR))
        .expect("trigger");
    r.switches.bots.set(true);
    assert_eq!(r.dispatcher.tick().fired, 1);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
    six_projects(&r, HOUR);
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 5);
    assert!(runs_of(&r, "t0").is_empty());
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
}
