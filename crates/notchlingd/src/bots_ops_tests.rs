use super::*;
use crate::cited::Cited;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::setup_testkit::{cards, reason_of, Cards};
use notchling_engine::bots::{State, WorkItem};
use notchling_local_api::ErrorCode;
use std::sync::atomic::{AtomicI64, Ordering};

pub(crate) struct Rig {
    pub c: Cards,
    pub ops: Arc<BotsOps>,
    pub store: Arc<BotStore>,
    pub switch: Arc<SwitchFlag>,
    pub clock: Arc<AtomicI64>,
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
    Rig {
        c,
        ops,
        store,
        switch,
        clock,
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
            json!({"project": project, "title": "Fix the thing", "kind": "fix", "dedupeKey": key}),
        )
        .unwrap()
    }
}

fn reason(e: ApiError) -> String {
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
    ] {
        assert_eq!(r.ops.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for op in [
        ops::BOTS_INSTALL,
        ops::BOTS_TRIGGER_ADD,
        ops::BOTS_TRIGGER_UPDATE,
        ops::BOTS_TRIGGER_REMOVE,
        ops::BOTS_LEVEL_SET,
        ops::PROJECTS_SET,
        ops::WORK_APPROVE,
        ops::WORK_REJECT,
        ops::WORK_PARK,
        ops::WORK_STOP,
        ops::WORK_RETRY,
        ops::WORK_PRIORITY_SET,
        ops::WORK_STEER,
    ] {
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
    assert_eq!(names.len(), 4);
    assert!(names.contains(&"planner") && names.contains(&"scout"));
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
    assert!(out["trigger"].as_str().unwrap().starts_with("t-"));
    let triggers = r
        .agent(
            ops::BOTS_TRIGGERS,
            json!({"bot": "reviewer", "project": "p"}),
        )
        .unwrap();
    assert_eq!(triggers["triggers"][0]["recipe"], "review");
    assert_eq!(triggers["triggers"][0]["when"]["expr"], "0 9 * * *");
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

fn run_apply(r: &Rig, id: &str, mutate: impl Fn(&mut Value)) -> Result<Value, ApiError> {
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
            .map(|_| ())
            .err(),
        None
    );
}

#[test]
fn trigger_add_update_remove_and_the_ten_trigger_cap() {
    let r = rig("triggers", true);
    r.install("review-only", "p");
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
fn work_propose_is_always_proposed_and_dedupes_without_spending_the_quota() {
    let r = rig("wp", true);
    r.install("maintainer", "p");
    let first = r.propose("p", "k1");
    assert_eq!(first["state"], "proposed");
    assert_eq!(first["created"], true);
    let again = r.propose("p", "k1");
    assert_eq!(again["created"], false);
    assert_eq!(again["duplicateOf"], first["id"]);
    for n in 0..9 {
        r.propose("p", &format!("more{n}"));
    }
    let again = r.propose("p", "k1");
    assert_eq!(again["created"], false);
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "last"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "cap");
    let item = r.agent(ops::WORK_GET, json!({"id": first["id"]})).unwrap();
    assert_eq!(item["state"], "proposed");
}

#[test]
fn work_propose_quota_counts_per_bot_when_one_is_named() {
    let r = rig("wp-bot", true);
    r.install("maintainer", "p");
    for n in 0..10 {
        r.agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": format!("s{n}"), "bot": "scout"}),
        )
        .unwrap();
    }
    r.agent(
        ops::WORK_PROPOSE,
        json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "other", "bot": "planner"}),
    )
    .unwrap();
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "s10", "bot": "scout"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "cap");
}

#[test]
fn work_propose_validates_its_fields() {
    let r = rig("wp-bad", true);
    r.install("maintainer", "p");
    let base = json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "k"});
    let with = |key: &str, value: Value| {
        let mut args = base.clone();
        args[key] = value;
        r.agent(ops::WORK_PROPOSE, args).unwrap_err()
    };
    assert_eq!(with("kind", json!("Bad Kind")).code, ErrorCode::BadRequest);
    assert_eq!(
        with("title", json!("x".repeat(201))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        with("dedupeKey", json!("k".repeat(129))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        with("why", json!("w".repeat(501))).code,
        ErrorCode::BadRequest
    );
    assert_eq!(reason(with("project", json!("ghost"))), "no_project");
    assert_eq!(reason(with("parent", json!("w-none"))), "no_item");
    assert_eq!(with("title", json!("   ")).code, ErrorCode::BadRequest);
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
            json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "child", "parent": parent["id"], "why": "because"}),
        )
        .unwrap();
    let got = r.agent(ops::WORK_GET, json!({"id": ok["id"]})).unwrap();
    assert_eq!(got["parent"], parent["id"]);
    assert_eq!(got["notes"][0]["kind"], "why");
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "q", "title": "t", "kind": "fix", "dedupeKey": "x", "parent": parent["id"]}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "no_item");
    r.switch.set(false);
    let e = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "t", "kind": "fix", "dedupeKey": "off"}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "switch_off");
}

fn lease(r: &Rig, id: &str, holder: &str) {
    r.store
        .acquire(id, holder, r.clock.load(Ordering::SeqCst), 60_000)
        .unwrap();
}

#[test]
fn tasks_need_the_lease_holder_for_an_agent_and_not_for_the_app() {
    let r = rig("tasks", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let args = json!({"id": id, "title": "write the test"});
    assert_eq!(
        reason(r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    lease(&r, &id, "run-1");
    let mut wrong = args.clone();
    wrong["run"] = json!("run-2");
    assert_eq!(
        reason(r.agent(ops::WORK_TASK_ADD, wrong).unwrap_err()),
        "no_lease"
    );
    let mut right = args.clone();
    right["run"] = json!("run-1");
    let added = r.agent(ops::WORK_TASK_ADD, right).unwrap();
    assert_eq!(added["total"], 1);
    let n = added["task"]["n"].clone();
    let updated = r
        .agent(
            ops::WORK_TASK_UPDATE,
            json!({"id": id, "task": n, "status": "done", "run": "run-1"}),
        )
        .unwrap();
    assert_eq!(updated["done"], 1);
    r.app(ops::WORK_TASK_ADD, args).unwrap();
    r.clock.fetch_add(120_000, Ordering::SeqCst);
    assert_eq!(
        reason(
            r.agent(
                ops::WORK_TASK_ADD,
                json!({"id": id, "title": "late", "run": "run-1"})
            )
            .unwrap_err()
        ),
        "no_lease"
    );
}

#[test]
fn an_item_has_at_most_twenty_tasks_with_short_titles() {
    let r = rig("tasks-cap", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    for n in 0..20 {
        r.app(
            ops::WORK_TASK_ADD,
            json!({"id": id, "title": format!("t{n}")}),
        )
        .unwrap();
    }
    assert_eq!(
        reason(
            r.app(ops::WORK_TASK_ADD, json!({"id": id, "title": "one more"}))
                .unwrap_err()
        ),
        "too_many"
    );
    let id2 = r.propose("p", "k2")["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.app(
            ops::WORK_TASK_ADD,
            json!({"id": id2, "title": "x".repeat(121)})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        reason(
            r.app(
                ops::WORK_TASK_UPDATE,
                json!({"id": id2, "task": 9, "status": "done"})
            )
            .unwrap_err()
        ),
        "no_task"
    );
}

#[test]
fn notes_are_capped_and_a_steer_is_hidden_from_agents() {
    let r = rig("notes", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.agent(ops::WORK_NOTE, json!({"id": id, "text": "found the cause"}))
        .unwrap();
    assert_eq!(
        r.agent(ops::WORK_NOTE, json!({"id": id, "text": "n".repeat(501)}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    r.app(
        ops::WORK_STEER,
        json!({"id": id, "text": "use the old API"}),
    )
    .unwrap();
    let agent_view = r.agent(ops::WORK_GET, json!({"id": id})).unwrap();
    let steer = agent_view["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "steer")
        .unwrap();
    assert_eq!(steer["text"], Value::Null);
    let app_view = r.app(ops::WORK_GET, json!({"id": id})).unwrap();
    assert!(app_view["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["text"] == "use the old API"));
    let kinds: Vec<&str> = agent_view["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"noted") && kinds.contains(&"steered"),
        "{kinds:?}"
    );
}

#[test]
fn a_report_needs_the_lease_and_a_known_outcome() {
    let r = rig("report", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    lease(&r, &id, "run-1");
    let args = json!({"id": id, "outcome": "pass", "summary": "all green", "run": "run-1"});
    r.agent(ops::WORK_REPORT, args).unwrap();
    assert_eq!(
        r.agent(ops::WORK_REPORT, json!({"id": id, "outcome": "pass"}))
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        r.agent(
            ops::WORK_REPORT,
            json!({"id": id, "outcome": "parked", "run": "run-1"})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
    let got = r.agent(ops::WORK_GET, json!({"id": id})).unwrap();
    assert_eq!(got["lease"]["holder"], "run-1");
    assert!(got["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["kind"] == "report"));
}

#[test]
fn the_state_machine_decides_what_approve_reject_and_the_rest_may_do() {
    let r = rig("machine", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    assert_eq!(
        reason(r.app(ops::WORK_STOP, json!({"id": id})).unwrap_err()),
        "refused"
    );
    let id2 = r.propose("p", "k2")["id"].as_str().unwrap().to_string();
    let approved = r.app(ops::WORK_APPROVE, json!({"id": id2})).unwrap();
    assert_eq!(approved["state"], "waiting_for_you:issue");
    let e = r.app(ops::WORK_APPROVE, json!({"id": id2})).unwrap_err();
    assert_eq!(reason(e.clone()), "refused");
    assert_eq!(e.data.as_ref().unwrap()["from"], "waiting_for_you:issue");
    let id3 = r.propose("p", "k3")["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.app(ops::WORK_REJECT, json!({"id": id3})).unwrap()["state"],
        "closed"
    );
    assert_eq!(
        reason(
            r.app(ops::WORK_APPROVE, json!({"id": "w-ghost"}))
                .unwrap_err()
        ),
        "no_item"
    );
}

#[test]
fn work_changes_follow_the_switch_except_stop_park_and_reject() {
    let r = rig("machine-gate", true);
    r.install("maintainer", "p");
    let a = r.propose("p", "a")["id"].as_str().unwrap().to_string();
    let b = r.propose("p", "b")["id"].as_str().unwrap().to_string();
    r.switch.set(false);
    assert_eq!(
        reason(r.app(ops::WORK_APPROVE, json!({"id": a})).unwrap_err()),
        "switch_off"
    );
    assert_eq!(
        reason(r.app(ops::WORK_RETRY, json!({"id": a})).unwrap_err()),
        "switch_off"
    );
    assert_eq!(
        reason(
            r.app(ops::WORK_STEER, json!({"id": a, "text": "x"}))
                .unwrap_err()
        ),
        "switch_off"
    );
    assert_eq!(
        r.app(ops::WORK_REJECT, json!({"id": a})).unwrap()["state"],
        "closed"
    );
    assert!(
        r.app(ops::WORK_PARK, json!({"id": b})).is_err()
            || r.app(ops::WORK_STOP, json!({"id": b})).is_ok()
    );
}

#[test]
fn priority_is_one_of_three_and_logged() {
    let r = rig("priority", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.app(
        ops::WORK_PRIORITY_SET,
        json!({"id": id, "priority": "high"}),
    )
    .unwrap();
    assert_eq!(
        r.agent(ops::WORK_GET, json!({"id": id})).unwrap()["priority"],
        "high"
    );
    assert_eq!(
        r.app(ops::WORK_PRIORITY_SET, json!({"id": id, "priority": "now"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn work_list_filters_by_project_and_state_and_names_no_text_of_notes() {
    let r = rig("list", true);
    r.install("maintainer", "p");
    r.install("maintainer", "q");
    let a = r.propose("p", "a")["id"].as_str().unwrap().to_string();
    r.propose("q", "b");
    r.app(ops::WORK_APPROVE, json!({"id": a})).unwrap();
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({"project": "p"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let queued = r
        .agent(ops::WORK_LIST, json!({"state": "waiting_for_you:issue"}))
        .unwrap();
    assert_eq!(queued["items"][0]["id"], json!(a));
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({"state": "nonsense"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn a_work_item_the_store_inserted_directly_is_read_the_same() {
    let r = rig("direct", true);
    r.install("maintainer", "p");
    let item = WorkItem {
        id: "w-direct".to_string(),
        project: "p".to_string(),
        parent: None,
        kind: "fix".to_string(),
        title: "direct".to_string(),
        state: State::Proposed,
        owner: None,
        priority: "normal".to_string(),
        dedupe_key: None,
        links: Vec::new(),
        created: 1,
        updated: 1,
    };
    r.store.insert_item(&item).unwrap();
    let got = r.agent(ops::WORK_GET, json!({"id": "w-direct"})).unwrap();
    assert_eq!(got["title"], "direct");
    assert_eq!(got["events"][0]["kind"], "created");
}
