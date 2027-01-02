use super::*;

fn scout_level(r: &Rig) -> Level {
    let found = r.store.list_instances(Some("p"), None).unwrap();
    found.iter().find(|i| i.bot == "scout").unwrap().level
}

fn cards(r: &Rig) -> usize {
    r.c.consent.store().open_rows().unwrap().len()
}

#[test]
fn raising_a_bot_that_cannot_run_is_refused_before_a_card_opens() {
    let r = rig("locked-raise", true);
    scout_from_an_older_version(&r, "p");
    r.store.set_level(None, "p", Level::Watch).unwrap();
    for args in [
        json!({"bot": "scout", "project": "p", "level": "active"}),
        json!({"project": "p", "level": "active"}),
    ] {
        for asked in [
            r.agent(ops::BOTS_LEVEL_SET, args.clone()),
            r.app(ops::BOTS_LEVEL_SET, args.clone()),
        ] {
            let e = asked.unwrap_err();
            assert_eq!(e.message, SAYS, "{args}");
            assert_eq!(reason(e), "bot_off", "{args}");
        }
    }
    assert_eq!(cards(&r), 0);
    assert_eq!(scout_level(&r), Level::Watch);
    let off = json!({"bot": "scout", "project": "p", "level": "off"});
    r.app(ops::BOTS_LEVEL_SET, off).unwrap();
    assert_eq!(scout_level(&r), Level::Off);
}

#[test]
fn raising_a_whole_project_leaves_the_bot_that_cannot_run_where_it_was() {
    let r = rig("locked-raise-all", true);
    r.install("maintainer", "p");
    scout_from_an_older_version(&r, "p");
    r.store.set_level(None, "p", Level::Watch).unwrap();
    let all = json!({"project": "p", "level": "active"});
    let asked = r.agent(ops::BOTS_LEVEL_SET, all).unwrap();
    assert_eq!(asked["cannotRun"], json!(["scout"]), "{asked}");
    let change = &asked["request"]["change"];
    assert!(change["apply"]["args"]["was"].get("planner").is_some());
    assert!(!change.to_string().contains("scout"), "{change}");
    let id = asked["request"]["id"].as_str().unwrap();
    let done = run_apply(&r, id, |_| {}).unwrap();
    assert_eq!(done["updated"], 4);
    assert_eq!(scout_level(&r), Level::Watch);

    let less = json!({"project": "p", "level": "review_only"});
    r.app(ops::PROJECTS_SET, less).unwrap();
    assert_eq!(scout_level(&r), Level::Watch);
    let off = json!({"project": "p", "level": "off"});
    r.app(ops::PROJECTS_SET, off).unwrap();
    for bot in r.store.list_instances(Some("p"), None).unwrap() {
        assert_eq!(bot.level, Level::Off, "{}", bot.bot);
    }
}

#[test]
fn a_trigger_of_a_bot_that_cannot_run_is_not_turned_on() {
    let r = rig("locked-turn-on", true);
    scout_from_an_older_version(&r, "p");
    let mut trigger = templates::planner().triggers("p", 1).remove(0);
    trigger.id = "p:scout:old".to_string();
    trigger.bot = "scout".to_string();
    trigger.on = false;
    r.store.add_trigger(&trigger).unwrap();
    let turn = |on: bool| json!({"id": "p:scout:old", "on": on});
    for asked in [
        r.agent(ops::BOTS_TRIGGER_UPDATE, turn(true)),
        r.app(ops::BOTS_TRIGGER_UPDATE, turn(true)),
    ] {
        let e = asked.unwrap_err();
        assert_eq!(e.message, SAYS);
        assert_eq!(reason(e), "bot_off");
    }
    assert_eq!(cards(&r), 0);
    assert!(!r.store.list_triggers("scout", "p").unwrap()[0].on);
    r.app(ops::BOTS_TRIGGER_UPDATE, turn(false)).unwrap();
}
