use super::*;
use crate::cited::Cited;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::setup_testkit::{cards, reason_of, Cards};
use notchling_engine::bots::TriggerKind;
use notchling_local_api::ErrorCode;
use std::sync::atomic::{AtomicI64, Ordering};

pub(crate) struct Rig {
    pub c: Cards,
    pub ops: Arc<BotsOps>,
    pub store: Arc<BotStore>,
    pub switch: Arc<SwitchFlag>,
    pub clock: Arc<AtomicI64>,
    pub live: Arc<crate::bots_bind::FakeLive>,
}

pub(crate) fn rig(tag: &str, on: bool) -> Rig {
    let c = cards(tag);
    let store = Arc::new(BotStore::in_memory_for_tests());
    let switch = SwitchFlag::in_memory(crate::switches::BOTS, crate::switches::BOTS_OFF, on);
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let seen = clock.clone();
    let ops = BotsOps::new(
        store.clone(),
        c.consent.clone(),
        switch.clone(),
        Arc::new(move || seen.load(Ordering::SeqCst)),
    );
    let live = Arc::new(crate::bots_bind::FakeLive::default());
    ops.bind_live(live.clone());
    Rig {
        c,
        ops,
        store,
        switch,
        clock,
        live,
    }
}

impl Rig {
    pub(crate) fn app(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&app_caller(), op, &args)
    }

    pub(crate) fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&agent_caller(), op, &args)
    }

    pub(crate) fn install(&self, template: &str, project: &str) {
        self.app(
            ops::BOTS_INSTALL,
            json!({"template": template, "project": project}),
        )
        .unwrap();
    }

    pub(crate) fn propose(&self, project: &str, key: &str) -> Value {
        self.agent(
            ops::WORK_PROPOSE,
            json!({"project": project, "title": format!("Fix the thing {key}"), "kind": "bug", "key": key}),
        )
        .unwrap()
    }
}

pub(crate) fn reason(e: ApiError) -> String {
    reason_of(&e)
}

#[test]
fn every_op_has_the_tier_the_plan_names() {
    let r = rig("tiers", true);
    for op in [
        ops::BOTS_LIST,
        ops::BOTS_GET,
        ops::BOTS_TRIGGERS,
        ops::BOTS_RUNS,
        ops::BOTS_TEMPLATES,
        ops::BOTS_REVIEWS,
        ops::PROJECTS_LIST,
        ops::PROJECTS_GET,
        ops::WORK_LIST,
        ops::WORK_GET,
    ] {
        assert_eq!(r.ops.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    for op in [
        ops::BOTS_STOP,
        ops::BOTS_PROPOSE,
        ops::WORK_PROPOSE,
        ops::WORK_TASK_ADD,
        ops::WORK_TASK_UPDATE,
        ops::WORK_NOTE,
        ops::WORK_REPORT,
        ops::WORK_STOP,
        ops::WORK_PARK,
        ops::WORK_APPROVE,
        ops::WORK_REJECT,
        ops::WORK_RETRY,
        ops::WORK_PRIORITY_SET,
        ops::WORK_STEER,
        ops::PROJECTS_SET,
        ops::BOTS_TRIGGER_ADD,
        ops::BOTS_TRIGGER_UPDATE,
        ops::BOTS_TRIGGER_REMOVE,
        ops::BOTS_LEVEL_SET,
        ops::BOTS_CHECKS_PROBE,
    ] {
        assert_eq!(r.ops.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for op in [ops::BOTS_INSTALL, ops::BOTS_FEEDBACK] {
        assert_eq!(r.ops.spec(op), Some(OpSpec::APP), "{op}");
    }
    assert_eq!(r.ops.spec("bots.nothing"), None);
}

#[test]
fn install_records_the_instances_and_one_grant_each() {
    let r = rig("install", true);
    r.install("maintainer", "acme/app");
    let listed = r
        .agent(ops::BOTS_LIST, json!({"project": "acme/app"}))
        .unwrap();
    let names: Vec<&str> = listed["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["bot"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 5);
    assert!(names.contains(&"planner") && names.contains(&"scout"));
    assert!(names.contains(&"verifier"));
    let got = r
        .agent(
            ops::BOTS_GET,
            json!({"bot": "reviewer", "project": "acme/app"}),
        )
        .unwrap();
    assert_eq!(got["grants"].as_array().unwrap().len(), 1);
    assert_eq!(got["grants"][0]["card"], "app");
    r.install("review-only", "acme/other");
    let only = r
        .agent(ops::BOTS_LIST, json!({"project": "acme/other"}))
        .unwrap();
    assert_eq!(only["bots"].as_array().unwrap().len(), 1);
    assert_eq!(only["bots"][0]["level"], "review_only");
}

#[test]
fn install_validates_and_needs_the_switch_and_the_app() {
    let r = rig("install-bad", true);
    let bad = |args: Value| r.app(ops::BOTS_INSTALL, args).unwrap_err();
    assert_eq!(
        bad(json!({"template": "nope", "project": "p"})).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        reason(bad(
            json!({"template": "review-only", "project": "p", "only": ["builder"]})
        )),
        "no_bot"
    );
    assert_eq!(
        bad(json!({"template": "review-only", "project": "p", "schedule": "not a cron"})).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        r.agent(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": "p"})
        )
        .unwrap_err()
        .code,
        ErrorCode::Forbidden
    );
    r.switch.set(false);
    let e = bad(json!({"template": "review-only", "project": "p"}));
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(reason(e), "switch_off");
    assert!(r.store.list_instances(None, None).unwrap().is_empty());
}

#[test]
fn install_with_a_schedule_adds_a_cron_trigger_to_the_first_bot() {
    let r = rig("install-cron", true);
    let out = r
        .app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": "p", "schedule": "0 9 * * *"}),
        )
        .unwrap();
    assert_eq!(out["triggers"].as_array().unwrap().len(), 2);
    let list = r.store.list_triggers("reviewer", "p").unwrap();
    let heads = list.iter().find(|t| t.recipe == "review_heads").unwrap();
    assert!(matches!(&heads.kind, TriggerKind::Cron { expr, .. } if expr == "0 9 * * *"));
    let digest = list.iter().find(|t| t.recipe == "review_digest").unwrap();
    assert!(matches!(&digest.kind, TriggerKind::Cron { expr, .. } if expr == "0 9 * * 1-5"));
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "p", "schedule": {"expr": "0 9 * * *", "tz": "UTC"}}),
    )
    .unwrap();
    assert_eq!(r.store.list_triggers("reviewer", "p").unwrap().len(), 2);
}

#[test]
fn a_second_install_applies_the_schedule_of_its_card() {
    let r = rig("install-reschedule", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "p"}),
    )
    .unwrap();
    let before = r.store.list_triggers("reviewer", "p").unwrap();
    let heads = before.iter().find(|t| t.recipe == "review_heads").unwrap();
    assert!(!matches!(&heads.kind, TriggerKind::Cron { expr, .. } if expr == "0 9 * * *"));
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "p", "schedule": {"expr": "0 9 * * *", "tz": "UTC"}}),
    )
    .unwrap();
    let after = r.store.list_triggers("reviewer", "p").unwrap();
    assert_eq!(after.len(), 2);
    let slowed = after.iter().find(|t| t.recipe == "review_heads").unwrap();
    assert_eq!(slowed.id, heads.id);
    assert!(matches!(&slowed.kind, TriggerKind::Cron { expr, .. } if expr == "0 9 * * *"));
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "p"}),
    )
    .unwrap();
    let kept = r.store.list_triggers("reviewer", "p").unwrap();
    let still = kept.iter().find(|t| t.recipe == "review_heads").unwrap();
    assert_eq!(still.kind, slowed.kind);
}

#[test]
fn propose_stores_the_schedule_as_expr_and_tz() {
    let r = rig("propose-schedule", true);
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p", "schedule": "0 9 * * *"}),
        )
        .unwrap();
    assert_eq!(
        out["request"]["change"]["apply"]["args"]["schedule"],
        json!({"expr": "0 9 * * *", "tz": "UTC"})
    );
}

#[test]
fn the_list_says_when_the_grant_of_each_instance_ends() {
    let r = rig("grant-ends", true);
    r.install("maintainer", "p");
    let listed = r.agent(ops::BOTS_LIST, json!({"project": "p"})).unwrap();
    let ends: Vec<i64> = listed["bots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["grantEnds"].as_i64())
        .collect();
    assert!(!ends.is_empty());
    assert!(ends.contains(&(1_000_000 + 14 * 86_400_000)));
}

#[test]
fn install_adds_the_reviewer_triggers_a_grant_with_no_tools_and_does_it_once() {
    let r = rig("install-defaults", true);
    r.install("maintainer", "p");
    r.install("maintainer", "p");
    let triggers = r.store.list_triggers("reviewer", "p").unwrap();
    let mut recipes: Vec<&str> = triggers.iter().map(|t| t.recipe.as_str()).collect();
    recipes.sort();
    assert_eq!(recipes, vec!["review_digest", "review_heads"]);
    assert!(r.store.list_triggers("builder", "p").unwrap().is_empty());
    let grants = r.store.live_grants("reviewer", "p", 0).unwrap();
    assert_eq!(grants.len(), 1);
    let grant = &grants[0];
    assert!(grant.tools.is_empty() && grant.commands.is_empty());
    assert!(grant.paths.is_empty() && grant.network.is_empty());
    assert_eq!(grant.expires_at, 1_000_000 + 14 * 86_400_000);
}

#[test]
fn propose_opens_a_bot_change_card_and_installs_nothing() {
    let r = rig("propose", true);
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p", "purpose": "review my PRs"}),
        )
        .unwrap();
    assert_eq!(out["state"], "waiting", "{out}");
    assert_eq!(out["request"]["kind"], "bot_change");
    assert_eq!(out["request"]["change"]["apply"]["op"], ops::BOTS_INSTALL);
    assert_eq!(out["request"]["reason"], "review my PRs");
    assert!(r.store.list_instances(None, None).unwrap().is_empty());
}

#[test]
fn propose_validates_the_template_the_purpose_and_the_schedule() {
    let r = rig("propose-bad", true);
    let bad = |args: Value| r.agent(ops::BOTS_PROPOSE, args).unwrap_err();
    assert_eq!(
        bad(json!({"template": "x", "project": "p"})).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        bad(json!({"template": "maintainer"})).code,
        ErrorCode::BadRequest
    );
    let long = "x".repeat(201);
    assert_eq!(
        reason(bad(
            json!({"template": "maintainer", "project": "p", "purpose": long})
        )),
        "bad_value"
    );
    assert_eq!(
        reason(bad(
            json!({"template": "maintainer", "project": "p", "schedule": "nope"})
        )),
        "bad_trigger"
    );
    assert_eq!(
        reason(bad(
            json!({"template": "maintainer", "project": "p", "only": ["ghost"]})
        )),
        "no_bot"
    );
}

#[test]
fn propose_needs_the_switch_and_a_verified_session() {
    let r = rig("propose-gate", false);
    let args = json!({"template": "review-only", "project": "p"});
    assert_eq!(
        reason(r.agent(ops::BOTS_PROPOSE, args.clone()).unwrap_err()),
        "switch_off"
    );
    r.switch.set(true);
    *r.c.who.lock().unwrap() = crate::consent_testkit::shell("/tmp");
    assert_eq!(
        r.agent(ops::BOTS_PROPOSE, args).unwrap_err().code,
        ErrorCode::Forbidden
    );
}

#[test]
fn propose_is_capped_at_five_a_day_and_dry_run_costs_nothing() {
    let r = rig("propose-cap", true);
    for _ in 0..5 {
        assert!(r
            .store
            .take_quota("session:parent", "propose", 5, 1_000_000)
            .unwrap());
    }
    let dry = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p9", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(dry["dryRun"], true);
    let e = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p9"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "cap");
    r.clock.fetch_add(86_400_000, Ordering::SeqCst);
    r.agent(
        ops::BOTS_PROPOSE,
        json!({"template": "review-only", "project": "p9"}),
    )
    .unwrap();
}

#[test]
fn a_card_with_the_same_key_is_returned_not_opened_twice() {
    let r = rig("propose-key", true);
    let args = json!({"template": "review-only", "project": "p", "consent": {"key": "k1"}});
    let a = r.agent(ops::BOTS_PROPOSE, args.clone()).unwrap();
    let b = r.agent(ops::BOTS_PROPOSE, args).unwrap();
    assert_eq!(a["request"]["id"], b["request"]["id"]);
    let other = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "maintainer", "project": "p", "consent": {"key": "k1"}}),
        )
        .unwrap_err();
    assert_eq!(reason(other), "key_reused");
}

pub(crate) fn run_apply(r: &Rig, id: &str, mutate: impl Fn(&mut Value)) -> Result<Value, ApiError> {
    let row = r.c.consent.get_row(id).unwrap();
    let op = row.change["apply"]["op"].as_str().unwrap().to_string();
    let mut args = row.change["apply"]["args"].clone();
    mutate(&mut args);
    args["consentId"] = json!(id);
    assert!(r.ops.claims(&op, &args));
    let ops_ = r.ops.clone();
    let name = op.clone();
    r.ops.apply(&app_caller(), &op, &args, &move |a| {
        ops_.call(&app_caller(), &name, a)
    })
}

#[test]
fn an_allowed_card_installs_with_the_card_id_in_the_grant() {
    let r = rig("apply", true);
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p"}),
        )
        .unwrap();
    let id = out["request"]["id"].as_str().unwrap().to_string();
    let done = run_apply(&r, &id, |_| {}).unwrap();
    assert_eq!(done["installed"], json!(["reviewer"]));
    let got = r
        .agent(ops::BOTS_GET, json!({"bot": "reviewer", "project": "p"}))
        .unwrap();
    assert_eq!(got["grants"][0]["card"], json!(id));
}

#[test]
fn a_card_applied_with_changed_arguments_installs_nothing() {
    let r = rig("apply-changed", true);
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"template": "review-only", "project": "p"}),
        )
        .unwrap();
    let id = out["request"]["id"].as_str().unwrap().to_string();
    let e = run_apply(&r, &id, |a| a["project"] = json!("other")).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(r.store.list_instances(None, None).unwrap().is_empty());
}

#[test]
fn stop_pauses_one_project_or_turns_the_switch_off() {
    let r = rig("stop", true);
    r.install("review-only", "a");
    r.install("review-only", "b");
    r.agent(ops::BOTS_STOP, json!({"project": "a"})).unwrap();
    let listed = r.agent(ops::BOTS_LIST, json!({})).unwrap();
    let paused: Vec<(String, bool)> = listed["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["project"].as_str().unwrap().to_string(),
                b["paused"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(paused.contains(&("a".to_string(), true)));
    assert!(paused.contains(&("b".to_string(), false)));
    r.agent(ops::BOTS_STOP, json!({"all": true})).unwrap();
    assert!(!r.switch.is_on());
    assert_eq!(
        r.agent(ops::BOTS_STOP, json!({})).unwrap_err().code,
        ErrorCode::BadRequest
    );
    assert!(r.agent(ops::BOTS_LIST, json!({})).unwrap()["bots"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b["paused"] == true));
}

#[test]
fn a_paused_project_is_resumed_by_the_app_only_while_the_switch_is_on() {
    let r = rig("resume", true);
    r.install("review-only", "a");
    r.agent(ops::BOTS_STOP, json!({"project": "a"})).unwrap();
    assert_eq!(
        r.agent(ops::PROJECTS_SET, json!({"project": "a", "paused": false}))
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    r.app(ops::PROJECTS_SET, json!({"project": "a", "paused": false}))
        .unwrap();
}

#[test]
fn plan_shortcut_needs_the_switch() {
    let args = json!({"project": "p", "planShortcut": true});
    let r = rig("shortcut-off", false);
    let err = r.agent(ops::PROJECTS_SET, args).unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(reason(err), "switch_off");
}

#[test]
fn trigger_add_update_remove_and_the_ten_trigger_cap() {
    let r = rig("triggers", true);
    r.install("review-only", "p");
    for t in r.store.list_triggers("reviewer", "p").unwrap() {
        r.store.remove_trigger(&t.id).unwrap();
    }
    let added = r
        .app(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": "review", "kind": "cron", "expr": "0 * * * *"}),
        )
        .unwrap();
    let id = added["id"].as_str().unwrap().to_string();
    r.app(ops::BOTS_TRIGGER_UPDATE, json!({"id": id, "on": false}))
        .unwrap();
    let listed = r
        .agent(
            ops::BOTS_TRIGGERS,
            json!({"bot": "reviewer", "project": "p"}),
        )
        .unwrap();
    assert_eq!(listed["triggers"][0]["on"], false);
    assert_eq!(listed["triggers"][0]["nextMs"], Value::Null);
    r.app(ops::BOTS_TRIGGER_REMOVE, json!({"id": id})).unwrap();
    assert_eq!(
        reason(
            r.app(ops::BOTS_TRIGGER_REMOVE, json!({"id": id}))
                .unwrap_err()
        ),
        "no_trigger"
    );
    for n in 0..10 {
        r.clock.fetch_add(1, Ordering::SeqCst);
        r.app(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": format!("r{n}"), "kind": "manual"}),
        )
        .unwrap();
    }
    let e = r
        .app(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "reviewer", "project": "p", "recipe": "extra", "kind": "manual"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "bad_trigger");
}

#[test]
fn trigger_add_validates_the_bot_and_the_expression() {
    let r = rig("trigger-bad", true);
    r.install("review-only", "p");
    let add = |args: Value| r.app(ops::BOTS_TRIGGER_ADD, args).unwrap_err();
    assert_eq!(
        reason(add(
            json!({"bot": "ghost", "project": "p", "recipe": "x", "kind": "manual"})
        )),
        "no_bot"
    );
    assert_eq!(
        reason(add(
            json!({"bot": "reviewer", "project": "p", "recipe": "x", "kind": "cron", "expr": "bad"})
        )),
        "bad_trigger"
    );
    assert_eq!(
        add(json!({"bot": "reviewer", "project": "p", "recipe": "x", "kind": "weekly"})).code,
        ErrorCode::BadRequest
    );
}

#[test]
fn level_set_changes_one_bot_or_all_and_refuses_an_unknown_one() {
    let r = rig("level", true);
    r.install("maintainer", "p");
    r.app(
        ops::BOTS_LEVEL_SET,
        json!({"project": "p", "bot": "builder", "level": "watch"}),
    )
    .unwrap();
    let got = r
        .agent(ops::BOTS_GET, json!({"bot": "builder", "project": "p"}))
        .unwrap();
    assert_eq!(got["level"], "watch");
    let other = r
        .agent(ops::BOTS_GET, json!({"bot": "planner", "project": "p"}))
        .unwrap();
    assert_eq!(other["level"], "active");
    r.app(ops::BOTS_LEVEL_SET, json!({"project": "p", "level": "off"}))
        .unwrap();
    assert_eq!(
        reason(
            r.app(
                ops::BOTS_LEVEL_SET,
                json!({"project": "p", "bot": "ghost", "level": "off"})
            )
            .unwrap_err()
        ),
        "no_bot"
    );
    assert_eq!(
        r.app(
            ops::BOTS_LEVEL_SET,
            json!({"project": "p", "level": "wild"})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn projects_list_get_and_set() {
    let r = rig("projects", true);
    r.install("maintainer", "p");
    let listed = r.agent(ops::PROJECTS_LIST, json!({})).unwrap();
    assert_eq!(listed["projects"].as_array().unwrap().len(), 1);
    assert_eq!(listed["projects"][0]["priority"], "normal");
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "p", "priority": "high", "level": "review_only"}),
    )
    .unwrap();
    let got = r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    assert_eq!(got["priority"], "high");
    assert!(got["bots"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b["level"] == "review_only"));
    assert_eq!(
        reason(
            r.agent(ops::PROJECTS_GET, json!({"project": "ghost"}))
                .unwrap_err()
        ),
        "no_project"
    );
    assert_eq!(
        r.app(ops::PROJECTS_SET, json!({"project": "p"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        r.app(
            ops::PROJECTS_SET,
            json!({"project": "p", "priority": "urgent"})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn an_agent_in_one_organization_sees_only_its_own_projects() {
    let r = rig("orgs", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "mine", "organization": "org-a"}),
    )
    .unwrap();
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "review-only", "project": "theirs", "organization": "org-b"}),
    )
    .unwrap();
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    let listed = r.agent(ops::BOTS_LIST, json!({})).unwrap();
    assert_eq!(listed["bots"].as_array().unwrap().len(), 1);
    assert_eq!(listed["bots"][0]["project"], "mine");
    assert_eq!(
        reason(
            r.agent(ops::PROJECTS_GET, json!({"project": "theirs"}))
                .unwrap_err()
        ),
        "no_project"
    );
    assert_eq!(
        r.agent(
            ops::BOTS_GET,
            json!({"bot": "reviewer", "project": "theirs"})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({"project": "theirs"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        r.app(ops::BOTS_LIST, json!({})).unwrap()["bots"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn runs_default_and_cap_their_limit() {
    let r = rig("runs", true);
    r.install("review-only", "p");
    let out = r.agent(ops::BOTS_RUNS, json!({"limit": 100000})).unwrap();
    assert_eq!(out["runs"], json!([]));
    assert_eq!(
        r.agent(ops::BOTS_RUNS, json!({"project": "ghost"}))
            .map(|_| ())
            .err(),
        None
    );
}

#[test]
fn work_propose_is_always_proposed_and_a_repeat_answers_the_first() {
    let r = rig("wp", true);
    r.install("maintainer", "p");
    let first = r.propose("p", "k1");
    assert_eq!(first["state"], "proposed");
    assert_eq!(first["created"], true);
    let again = r.propose("p", "k1");
    assert_eq!(again, first);
    let same = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "Fix the thing k1", "kind": "bug", "key": "k2"}),
        )
        .unwrap();
    assert_eq!(same["created"], false);
    assert_eq!(same["duplicateOf"], first["id"]);
    let item = r.agent(ops::WORK_GET, json!({"id": first["id"]})).unwrap();
    assert_eq!(item["state"], "proposed");
    assert!(item.get("dedupeKey").is_none());
}

#[test]
fn work_propose_is_capped_per_session_whatever_bot_is_named() {
    let r = rig("wp-bot", true);
    r.install("maintainer", "p");
    for n in 0..10 {
        r.agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": format!("t{n}"), "kind": "bug", "key": format!("s{n}"), "bot": "scout"}),
        )
        .unwrap();
    }
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t-last", "kind": "bug", "key": "other", "bot": "planner"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "cap");
}

#[test]
fn work_propose_validates_its_fields() {
    let r = rig("wp-bad", true);
    r.install("maintainer", "p");
    let base = json!({"project": "p", "title": "t", "kind": "bug", "key": "k"});
    let with = |key: &str, value: Value| {
        let mut args = base.clone();
        args[key] = value;
        r.agent(ops::WORK_PROPOSE, args).unwrap_err()
    };
    assert_eq!(with("kind", json!("Bad Kind")).code, ErrorCode::BadRequest);
    assert_eq!(with("kind", json!("fix")).code, ErrorCode::BadRequest);
    assert_eq!(
        with("title", json!("x".repeat(81))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        with("key", json!("k".repeat(129))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        with("why", json!("w".repeat(401))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(reason(with("project", json!("ghost"))), "no_project");
    assert_eq!(reason(with("parent", json!("w-none"))), "no_item");
    assert_eq!(with("title", json!("   ")).code, ErrorCode::BadRequest);
    let mut no_key = base.clone();
    no_key.as_object_mut().unwrap().remove("key");
    assert_eq!(
        r.agent(ops::WORK_PROPOSE, no_key).unwrap_err().code,
        ErrorCode::BadRequest
    );
}

#[test]
fn work_propose_needs_the_switch_and_a_parent_in_the_same_project() {
    let r = rig("wp-gate", true);
    r.install("maintainer", "p");
    r.install("maintainer", "q");
    let parent = r.propose("p", "root");
    let ok = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "child", "kind": "bug", "key": "child", "parent": parent["id"], "why": "because"}),
        )
        .unwrap();
    let got = r.agent(ops::WORK_GET, json!({"id": ok["id"]})).unwrap();
    assert_eq!(got["parent"], parent["id"]);
    assert_eq!(got["notes"][0]["kind"], "why");
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "q", "title": "t", "kind": "bug", "key": "x", "parent": parent["id"]}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "no_item");
    r.switch.set(false);
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t", "kind": "bug", "key": "off"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "switch_off");
}

fn repo_root(path: &str) -> String {
    let drive = if cfg!(windows) { "C:" } else { "" };
    let path = path.replace('/', std::path::MAIN_SEPARATOR_STR);
    format!("{drive}{path}")
}

#[test]
fn projects_set_maps_the_repo_and_the_folder_for_the_reviewer() {
    let r = rig("project-repo", true);
    let root = repo_root("/work/p");
    r.install("review-only", "p");
    let list = || r.agent(ops::BOTS_LIST, json!({"project": "p"})).unwrap();
    assert_eq!(list()["bots"][0]["hasRepository"], false);
    let got = r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    assert_eq!(got["repo"], Value::Null);
    assert_eq!(got["root"], Value::Null);
    let bad_args = |args: Value| r.app(ops::PROJECTS_SET, args).unwrap_err().code;
    assert_eq!(
        bad_args(json!({"project": "p", "repo": "octo/hello"})),
        ErrorCode::BadRequest
    );
    assert_eq!(
        bad_args(json!({"project": "p", "repo": "no-slash", "root": root})),
        ErrorCode::BadRequest
    );
    assert_eq!(
        bad_args(json!({"project": "p", "repo": "octo/hello", "root": "relative/p"})),
        ErrorCode::BadRequest
    );
    for root in [
        repo_root("/work/../etc"),
        repo_root("/work/p\nx"),
        repo_root(&format!("/{}", "x".repeat(1024))),
    ] {
        assert_eq!(
            bad_args(json!({"project": "p", "repo": "octo/hello", "root": root})),
            ErrorCode::BadRequest,
            "{root:?}"
        );
    }
    assert_eq!(r.store.project_repo("p").unwrap(), None);
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "p", "repo": "octo/hello", "root": root}),
    )
    .unwrap();
    let got = r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    assert_eq!(got["repo"], "octo/hello");
    assert_eq!(got["root"], root);
    assert_eq!(list()["bots"][0]["hasRepository"], true);
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "p", "repo": "octo/other"}),
    )
    .unwrap();
    let kept = r.store.project_repo("p").unwrap().unwrap();
    assert_eq!(
        (kept.repo.as_str(), kept.root.as_str()),
        ("octo/other", root.as_str())
    );
}

#[test]
fn one_repository_is_refused_for_projects_in_two_organizations() {
    let r = rig("repo-two-orgs", true);
    let root = repo_root("/work/p");
    for (project, organization) in [("a", "org-a"), ("b", "org-b"), ("c", "org-a")] {
        r.app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": project, "organization": organization}),
        )
        .unwrap();
    }
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "a", "repo": "octo/hello", "root": root}),
    )
    .unwrap();
    let e = r
        .app(
            ops::PROJECTS_SET,
            json!({"project": "b", "repo": "Octo/Hello", "root": root}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "repo_in_other_organization");
    assert_eq!(r.store.project_repo("b").unwrap(), None);
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "c", "repo": "octo/hello", "root": root}),
    )
    .unwrap();
}

#[test]
fn a_repository_proposal_opens_a_card_and_the_app_applies_it_once() {
    let r = rig("propose-repository", true);
    let root = repo_root("/work/p");
    r.install("review-only", "p");
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"project": "p", "repo": "octo/hello", "root": root}),
        )
        .unwrap();
    assert_eq!(out["state"], "waiting", "{out}");
    assert_eq!(out["request"]["change"]["action"], "repository");
    assert_eq!(out["request"]["change"]["apply"]["op"], ops::PROJECTS_SET);
    assert_eq!(r.store.project_repo("p").unwrap(), None);
    let id = out["request"]["id"].as_str().unwrap().to_string();
    run_apply(&r, &id, |_| {}).unwrap();
    let got = r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    assert_eq!(got["repo"], "octo/hello");
    assert_eq!(got["root"], root);
    assert!(run_apply(&r, &id, |_| {}).is_err());
}

#[test]
fn a_repository_proposal_needs_a_known_project_and_a_valid_name() {
    let r = rig("propose-repository-bad", true);
    let root = repo_root("/work/p");
    r.install("review-only", "p");
    let unknown = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"project": "nope", "repo": "octo/hello", "root": root}),
        )
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::BadRequest);
    let bad = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"project": "p", "repo": "no-slash", "root": root}),
        )
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadRequest);
}

#[test]
fn a_repository_proposal_checks_the_folder_as_the_form_does_and_as_the_card_shows_it() {
    let r = rig("propose-repository-root", true);
    r.install("review-only", "p");
    let prefix = repo_root("/");
    let short = format!("{prefix}{}", "x".repeat(200 - prefix.len()));
    let long = format!("{short}x");
    for root in [
        "relative/p".to_string(),
        repo_root("/work/../etc"),
        repo_root("/work/p\nx"),
        long,
    ] {
        let e = r
            .agent(
                ops::BOTS_PROPOSE,
                json!({"project": "p", "repo": "octo/hello", "root": root}),
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{root:?}");
        assert_eq!(reason(e), "bad_value", "{root:?}");
    }
    let out = r
        .agent(
            ops::BOTS_PROPOSE,
            json!({"project": "p", "repo": "octo/hello", "root": short}),
        )
        .unwrap();
    assert_eq!(out["state"], "waiting", "{out}");
}

#[path = "bots_ops_ownership_tests.rs"]
mod ownership;
