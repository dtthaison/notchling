use crate::bots_ops::tests::{reason, rig, run_apply, Rig};
use notchling_local_api::ops;
use notchling_work::bots::templates::{self, TEMPLATES};
use notchling_work::bots::Level;
use serde_json::{json, Value};

const SAYS: &str = "This version of Notchling doesn't run the bot scout yet.";

fn scout_from_an_older_version(r: &Rig, project: &str) {
    let (mut instance, mut grant) = templates::find("maintainer")
        .unwrap()
        .instances(project, "personal", &["scout".to_string()])
        .remove(0);
    instance.level = Level::Active;
    grant.card_id = "c1".to_string();
    grant.expires_at = i64::MAX;
    r.store.upsert_instance(&instance).unwrap();
    r.store.upsert_grant(&grant).unwrap();
}

fn names(reply: &Value) -> Vec<String> {
    reply["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["bot"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_proposal_for_a_bot_that_cannot_run_is_refused_before_a_card_opens() {
    let r = rig("locked-propose", true);
    for only in [json!(["scout"]), json!(["planner", "scout"])] {
        let e = r
            .agent(
                ops::BOTS_PROPOSE,
                json!({"template": "maintainer", "project": "p", "only": only}),
            )
            .unwrap_err();
        assert_eq!(e.message, SAYS);
        assert_eq!(reason(e), "bot_off");
    }
    assert!(r.c.consent.store().open_rows().unwrap().is_empty());
}

#[test]
fn a_whole_template_leaves_the_bots_out_that_cannot_run_and_says_which() {
    let r = rig("locked-template", true);
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "maintainer", "project": "p"}),
        )
        .unwrap();
    assert_eq!(out["cannotRun"], json!(["scout"]));
    let change = &out["request"]["change"];
    let running = json!(["planner", "builder", "reviewer", "verifier"]);
    assert_eq!(change["apply"]["args"]["only"], running);
    let id = out["request"]["id"].as_str().unwrap();
    let done = run_apply(&r, id, |_| {}).unwrap();
    assert_eq!(done["installed"], running);
    let listed = r.agent(ops::BOTS_LIST, json!({"project": "p"})).unwrap();
    assert!(!names(&listed).contains(&"scout".to_string()));
}

#[test]
fn an_install_without_a_choice_leaves_the_same_bots_out() {
    let r = rig("locked-install", true);
    let done = r
        .app(
            ops::BOTS_INSTALL,
            json!({"template": "maintainer", "project": "p"}),
        )
        .unwrap();
    assert_eq!(done["cannotRun"], json!(["scout"]));
    assert_eq!(done["installed"].as_array().unwrap().len(), 4);
    let e = r
        .app(
            ops::BOTS_INSTALL,
            json!({"template": "maintainer", "project": "p", "only": ["scout"]}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "bot_off");
    let review = r
        .app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": "q"}),
        )
        .unwrap();
    assert!(review.get("cannotRun").is_none());
}

#[test]
fn a_grant_a_renewal_and_a_trigger_say_that_the_bot_cannot_run() {
    let r = rig("locked-grant", true);
    scout_from_an_older_version(&r, "p");
    for (op, args) in [
        (
            ops::BOTS_GRANT_REQUEST,
            json!({"bot": "scout", "project": "p"}),
        ),
        (
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "scout", "project": "p"}),
        ),
        (
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "scout", "project": "p", "recipe": "scout", "kind": "manual"}),
        ),
    ] {
        let e = r.agent(op, args).unwrap_err();
        assert_eq!(e.message, SAYS, "{op}");
        assert_eq!(reason(e), "bot_off", "{op}");
    }
    assert!(r.c.consent.store().open_rows().unwrap().is_empty());
}

#[test]
fn the_reads_say_which_installed_bot_cannot_run() {
    let r = rig("locked-reads", true);
    r.install("maintainer", "p");
    scout_from_an_older_version(&r, "p");
    let listed = r.agent(ops::BOTS_LIST, json!({"project": "p"})).unwrap();
    for bot in listed["bots"].as_array().unwrap() {
        let scout = bot["bot"] == "scout";
        assert_eq!(bot["canRun"], json!(!scout), "{bot}");
        assert_eq!(bot.get("cannotRunReason").is_some(), scout, "{bot}");
    }
    let got = r
        .agent(ops::BOTS_GET, json!({"bot": "scout", "project": "p"}))
        .unwrap();
    assert_eq!(got["canRun"], false);
    assert_eq!(got["cannotRunReason"], SAYS);
    let project = r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    let rows = project["bots"].as_array().unwrap();
    assert!(rows
        .iter()
        .all(|b| b["canRun"] == json!(b["bot"] != "scout")));
}

#[test]
fn the_templates_say_which_bots_cannot_run() {
    let r = rig("locked-templates", true);
    let out = r.agent(ops::BOTS_TEMPLATES, json!({})).unwrap();
    let rows = out["templates"].as_array().unwrap();
    assert_eq!(rows.len(), TEMPLATES.len());
    for (row, template) in rows.iter().zip(TEMPLATES) {
        let locked: Vec<&str> = template
            .bots
            .iter()
            .filter(|b| !b.enabled)
            .map(|b| b.bot)
            .collect();
        assert_eq!(row["cannotRun"], json!(locked), "{}", template.id);
    }
}

#[test]
fn a_planner_installed_with_a_schedule_looks_at_the_queue_on_that_schedule() {
    let r = rig("locked-schedule", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["planner"], "schedule": "0 9 * * *"}),
    )
    .unwrap();
    let triggers = r.store.list_triggers("planner", "p").unwrap();
    assert_eq!(triggers.len(), 3);
    assert_eq!(triggers[0].recipe, templates::PLAN_QUEUE_RECIPE);
    assert_eq!(
        triggers[0].kind,
        notchling_work::bots::TriggerKind::Cron {
            expr: "0 9 * * *".to_string(),
            tz: "UTC".to_string()
        }
    );
}

#[path = "locked_raise_tests.rs"]
mod raise;
