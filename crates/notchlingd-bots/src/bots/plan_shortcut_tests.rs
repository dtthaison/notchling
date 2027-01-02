use super::*;

const ZONES: &str = include_str!("../../../work/tests/fixtures/bots/zones.json");

fn shortcut_run(tag: &str, on: bool, author: &'static str, spec: Value) -> Rig {
    let r = rig(
        tag,
        Setup {
            author,
            script: vec![Step::Pass(spec)],
            ..setup()
        },
    );
    let zones = r
        ._dir
        .0
        .join("project")
        .join(notchling_work::bots::zone::ZONES_FILE);
    std::fs::create_dir_all(zones.parent().unwrap()).unwrap();
    std::fs::write(zones, ZONES).unwrap();
    r.store.set_plan_shortcut("p", on).unwrap();
    seed(&r, "w-1", State::Queued);
    go(&r);
    r
}

#[test]
fn the_shortcut_skips_the_card_only_for_a_small_zone_only_plan_from_his_own_issue() {
    let r = shortcut_run("shortcut-on", true, OWNER, good());
    assert_eq!(state(&r, "w-1"), State::Building);
    assert!(r.cards.opened().is_empty());
    assert_eq!(detail(&r, "w-1").as_deref(), Some("shortcut"));

    let r = shortcut_run("shortcut-off", false, OWNER, good());
    assert_eq!(state(&r, "w-1"), State::WaitingForYou(Ask::Plan));
    assert_eq!(r.cards.opened().len(), 1);

    let r = shortcut_run("shortcut-outside", true, "reporter", good());
    assert_eq!(state(&r, "w-1"), State::WaitingForYou(Ask::Plan));
    assert_eq!(r.cards.opened().len(), 1);

    let mut medium = good();
    medium["size"] = json!("M");
    let r = shortcut_run("shortcut-medium", true, OWNER, medium);
    assert_eq!(state(&r, "w-1").as_text(), "blocked:planning");
    assert!(r.cards.opened().is_empty());

    let mut outside_zone = good();
    outside_zone["adds"] = json!([".github/workflows/new.yml"]);
    let r = shortcut_run("shortcut-protected", true, OWNER, outside_zone);
    assert_eq!(state(&r, "w-1"), State::WaitingForYou(Ask::Plan));
}
