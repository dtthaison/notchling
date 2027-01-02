use super::model::{Instance, Level, Trigger};
use super::store::BotStore;
use super::templates;

fn install(s: &BotStore, bot: &str, project: &str) -> Instance {
    let template = templates::find("maintainer").unwrap();
    let (instance, _) = template
        .instances(project, "personal", &[bot.to_string()])
        .remove(0);
    s.upsert_instance(&instance).unwrap();
    instance
}

fn ids(s: &BotStore, bot: &str) -> Vec<String> {
    s.list_triggers(bot, "p")
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

const PLANNER: [&str; 3] = [
    "p:planner:plan_queue",
    "p:planner:plan:queued",
    "p:planner:plan:planning",
];

#[test]
fn a_bot_installed_while_it_was_locked_gets_its_triggers_once() {
    let s = BotStore::in_memory_for_tests();
    install(&s, "planner", "p");
    install(&s, "builder", "p");
    let given = s.give_first_triggers(7_000).unwrap();
    assert_eq!(
        given,
        [
            ("p".to_string(), "builder".to_string()),
            ("p".to_string(), "planner".to_string())
        ]
    );
    assert_eq!(ids(&s, "planner"), PLANNER);
    assert_eq!(ids(&s, "builder").len(), 3);
    let queue: Vec<Trigger> = s.list_triggers("planner", "p").unwrap();
    assert!(queue.iter().all(|t| t.on && t.since == 7_000));
    assert!(s.give_first_triggers(8_000).unwrap().is_empty());
    assert_eq!(ids(&s, "planner"), PLANNER);
}

#[test]
fn a_trigger_the_user_removed_is_never_added_again() {
    let s = BotStore::in_memory_for_tests();
    install(&s, "planner", "p");
    s.give_first_triggers(1).unwrap();
    assert!(s.remove_trigger("p:planner:plan_queue").unwrap());
    assert!(s.give_first_triggers(2).unwrap().is_empty());
    assert_eq!(ids(&s, "planner"), PLANNER[1..]);
    for id in &PLANNER[1..] {
        assert!(s.remove_trigger(id).unwrap());
    }
    assert!(s.give_first_triggers(3).unwrap().is_empty());
    assert!(ids(&s, "planner").is_empty());
}

#[test]
fn a_bot_installed_with_its_triggers_and_then_stripped_stays_stripped() {
    let s = BotStore::in_memory_for_tests();
    install(&s, "planner", "p");
    for t in templates::planner().triggers("p", 1) {
        s.add_trigger(&t).unwrap();
    }
    for id in PLANNER {
        assert!(s.remove_trigger(id).unwrap());
    }
    install(&s, "planner", "p");
    assert!(s.give_first_triggers(2).unwrap().is_empty());
    assert!(ids(&s, "planner").is_empty());
}

#[test]
fn a_bot_that_could_always_run_lost_its_triggers_to_the_user() {
    let s = BotStore::in_memory_for_tests();
    install(&s, "reviewer", "p");
    install(&s, "verifier", "p");
    assert!(s.give_first_triggers(1).unwrap().is_empty());
    assert!(ids(&s, "reviewer").is_empty());
    assert!(ids(&s, "verifier").is_empty());
}

#[test]
fn a_bot_that_still_cannot_run_gets_nothing() {
    let s = BotStore::in_memory_for_tests();
    install(&s, "scout", "p");
    assert!(s.give_first_triggers(1).unwrap().is_empty());
    assert!(ids(&s, "scout").is_empty());
}

#[test]
fn the_first_triggers_leave_the_level_as_it_is() {
    let s = BotStore::in_memory_for_tests();
    let mut instance = install(&s, "planner", "p");
    instance.level = Level::Off;
    s.upsert_instance(&instance).unwrap();
    assert_eq!(s.give_first_triggers(1).unwrap().len(), 1);
    assert_eq!(
        s.list_instances(Some("p"), None).unwrap()[0].level,
        Level::Off
    );
}

#[test]
fn every_locked_bot_is_marked_as_one_that_was_installed_without_triggers() {
    for spec in templates::TEMPLATES.iter().flat_map(|t| t.bots.iter()) {
        assert!(spec.enabled || spec.was_locked, "{}", spec.bot);
    }
}
