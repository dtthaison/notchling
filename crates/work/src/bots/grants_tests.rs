use super::*;
use crate::bots::{Grant, Instance, Level, TemplateRef};
use serde_json::json;

fn pick(model: &str) -> BotModelPick {
    BotModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

fn seeded() -> BotStore {
    let s = BotStore::in_memory_for_tests();
    s.upsert_instance(&Instance {
        bot: "builder".into(),
        project: "p".into(),
        organization: "personal".into(),
        level: Level::Active,
        follow: crate::bots::Follow::Follow,
        template: TemplateRef {
            id: "maintainer".into(),
            version: 1,
            hash: "h".into(),
        },
    })
    .unwrap();
    s.upsert_grant(&Grant {
        bot: "builder".into(),
        project: "p".into(),
        tools: vec![],
        paths: vec![],
        network: vec![],
        commands: vec![],
        card_id: "c1".into(),
        expires_at: 1_000,
    })
    .unwrap();
    s
}

#[test]
fn the_default_powers_cover_a_build_and_less_does_not() {
    let mut powers = default_powers(pick("carbon"), pick("fable"));
    assert!(covers(&powers));
    powers.publish.retain(|a| a != "draft_pr");
    assert!(!covers(&powers));
    let mut powers = default_powers(pick("carbon"), pick("fable"));
    powers.checks = false;
    assert!(!covers(&powers));
    assert!(valid_actions(&["push".to_string()]));
    assert!(!valid_actions(&["merge".to_string()]));
    assert!(!valid_actions(&[]));
}

#[test]
fn powers_follow_a_live_grant_only() {
    let s = seeded();
    assert_eq!(s.grant_powers("builder", "p", 10).unwrap(), None);
    let powers = default_powers(pick("carbon"), pick("fable"));
    assert!(s
        .set_grant_powers("builder", "p", "c1", &powers, 20)
        .unwrap());
    assert!(!s
        .set_grant_powers("builder", "p", "none", &powers, 20)
        .unwrap());
    let got = s.grant_powers("builder", "p", 30).unwrap().expect("powers");
    assert_eq!(got.powers, powers);
    assert_eq!(got.renewed_ms, Some(20));
    assert_eq!(s.grant_powers("builder", "p", 1_000).unwrap(), None);
}

#[test]
fn renewal_opens_two_days_before_the_end_and_not_after() {
    let day = 86_400_000;
    assert!(!renewal_due(10 * day, 7 * day));
    assert!(renewal_due(10 * day, 8 * day));
    assert!(renewal_due(10 * day, 10 * day - 1));
    assert!(!renewal_due(10 * day, 10 * day));
    assert_eq!(card_key("builder", "p", 5), "grant:builder:p:5");
}

#[test]
fn the_shortcut_is_a_project_setting_and_off_by_default() {
    let s = seeded();
    assert!(!s.plan_shortcut("p").unwrap());
    assert!(s.set_plan_shortcut("p", true).unwrap());
    assert!(s.plan_shortcut("p").unwrap());
    assert!(s.set_plan_shortcut("p", false).unwrap());
    assert!(!s.plan_shortcut("p").unwrap());
    assert!(!s.set_plan_shortcut("nope", true).unwrap());
    assert!(!s.plan_shortcut("nope").unwrap());
}

#[test]
fn the_shortcut_skips_the_card_only_for_a_small_zone_only_plan_of_his_own() {
    let plan = json!({"size": "S", "outside": false, "protected": [], "split": []});
    assert!(plan_shortcut_applies(true, &plan));
    assert!(!plan_shortcut_applies(false, &plan));
    for (key, value) in [
        ("size", json!("M")),
        ("outside", json!(true)),
        ("protected", json!(["crates/x"])),
        ("split", json!([{"title": "a"}])),
    ] {
        let mut changed = plan.clone();
        changed[key] = value;
        assert!(!plan_shortcut_applies(true, &changed), "{key}");
    }
    assert!(!plan_shortcut_applies(true, &json!({"size": "S"})));
}

#[test]
fn the_builder_template_has_three_recipes_on_building_and_runs() {
    use crate::bots::templates;
    let builder = templates::builder();
    assert!(builder.enabled);
    assert!(templates::bot_runs("builder"));
    let recipes: Vec<&str> = builder.items.iter().map(|i| i.recipe).collect();
    assert_eq!(recipes, ["build_bug", "build_feature", "build_docs"]);
    assert!(builder.items.iter().all(|i| i.state == "building"));
    let triggers = builder.triggers("p", 0);
    assert_eq!(triggers.len(), 3);
    assert_eq!(triggers[0].id, "p:builder:build_bug:building");
    assert!(builder.commands.iter().all(|c| !c.contains("git push")));
}

#[test]
fn the_planner_and_the_builder_run_and_the_scout_stays_locked() {
    use crate::bots::templates;
    for bot in ["planner", "builder", "reviewer", "verifier"] {
        assert!(templates::bot_runs(bot), "{bot}");
    }
    assert!(!templates::bot_runs("scout"));
}
