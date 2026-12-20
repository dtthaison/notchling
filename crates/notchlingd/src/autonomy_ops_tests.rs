use super::{AutonomyOps, RepoFile, RepoReader};
use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::AUTONOMY;
use notchling_engine::delivery::autonomy::{self, Level};
use notchling_engine::delivery::earned;
use notchling_engine::delivery::tier::Tier;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct Rig {
    consent: Arc<ConsentOps>,
    ops: Arc<AutonomyOps>,
    phase: Arc<Mutex<Option<u8>>>,
    app: Arc<Mutex<bool>>,
    tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str, projects: Vec<(&str, &str)>) -> Rig {
    let tmp = TempDir::new(&format!("autonomy-{tag}"));
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let phase = Arc::new(Mutex::new(Some(3)));
    let read = phase.clone();
    let app = Arc::new(Mutex::new(true));
    let has_app = app.clone();
    let reader: RepoReader = Arc::new(move |_| match *read.lock().unwrap() {
        Some(phase) => Ok(RepoFile {
            state: json!("valid"),
            phase,
            app: *has_app.lock().unwrap(),
        }),
        None => Err(ApiError::bad_request("GitHub is down".to_string())),
    });
    let known: Vec<(String, String)> = projects
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    let ops = AutonomyOps::new(
        consent.clone(),
        tmp.path("data"),
        reader,
        Arc::new(move || known.clone()),
        Arc::new(|| 1_000),
    );
    Rig {
        consent,
        ops,
        phase,
        app,
        tmp,
    }
}

fn one(tag: &str) -> Rig {
    rig(tag, vec![("hello", "octo/hello")])
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl Rig {
    fn read(&self) -> Value {
        self.ops
            .call(&agent_caller(), ops::PROJECTS_AUTONOMY, &json!({}))
            .expect("read")
    }

    fn ask(&self, args: Value) -> Result<Value, ApiError> {
        self.ops
            .call(&agent_caller(), ops::PROJECTS_AUTONOMY_REQUEST_SET, &args)
    }

    fn app_set(&self, level: &str) -> Value {
        self.ops
            .call(
                &app_caller(),
                ops::PROJECTS_AUTONOMY_SET,
                &json!({"project": "octo/hello", "level": level}),
            )
            .expect("set")
    }

    fn local(&self) -> Level {
        autonomy::local_level(&self.tmp.path("data"), "octo/hello").unwrap()
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let ops = self.ops.clone();
        let run_op = op.clone();
        Cited::apply(&*self.ops, &app_caller(), &op, &args, &move |given| {
            ops.call(&app_caller(), &run_op, given)
        })
    }
}

#[test]
fn the_read_is_an_agent_read_and_only_the_app_sets() {
    let r = one("tiers");
    assert_eq!(r.ops.spec(ops::PROJECTS_AUTONOMY), Some(OpSpec::AGENT_READ));
    assert_eq!(
        r.ops.spec(ops::PROJECTS_AUTONOMY_REQUEST_SET),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(r.ops.spec(ops::PROJECTS_AUTONOMY_SET), Some(OpSpec::APP));
    let refused = r
        .ops
        .call(
            &agent_caller(),
            ops::PROJECTS_AUTONOMY_SET,
            &json!({"project": "octo/hello", "level": "full"}),
        )
        .expect_err("agent");
    assert_eq!(reason(&refused), "app_only");
    let cited: &dyn Cited = &*r.ops;
    assert!(cited.claims(ops::PROJECTS_AUTONOMY_SET, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::PROJECTS_AUTONOMY_SET, &json!({"level": "full"})));
}

#[test]
fn a_new_project_is_ask_and_shadow() {
    let r = one("new");
    let read = r.read();
    assert_eq!(read["project"], "octo/hello");
    assert_eq!(read["level"], "ask");
    assert_eq!(read["local"], "ask");
    assert_eq!(read["repo"], "tiered");
    assert_eq!(read["phase"], 3);
    assert_eq!(read["shadow"], true);
    assert_eq!(read["levels"], json!(["ask", "tiered", "full"]));
}

#[test]
fn the_effective_level_is_the_lower_of_this_mac_and_the_file() {
    let r = one("lower-of");
    r.app_set("full");
    assert_eq!(r.read()["level"], "tiered");
    *r.phase.lock().unwrap() = Some(1);
    assert_eq!(r.read()["level"], "ask");
    *r.phase.lock().unwrap() = None;
    let read = r.read();
    assert_eq!(read["level"], "ask");
    assert_eq!(read["local"], "full");
    assert!(read["repo"].is_null());
    assert_eq!(read["repoProblem"], "GitHub is down");
}

#[test]
fn the_app_changes_the_level_at_once_and_it_is_logged() {
    let r = one("app");
    let reply = r.app_set("tiered");
    assert_eq!(reply["change"], json!({"from": "ask", "to": "tiered"}));
    assert_eq!(r.local(), Level::Tiered);
    let read = r.read();
    assert_eq!(read["changedBy"], "app");
    assert_eq!(read["history"][0]["to"], "tiered");
}

#[test]
fn an_agent_lowers_at_once_without_a_card() {
    let r = one("lower");
    r.app_set("full");
    let reply = r.ask(json!({"level": "tiered"})).expect("lower");
    assert_eq!(reply["free"], true);
    assert_eq!(reply["state"], "applied");
    assert_eq!(r.local(), Level::Tiered);
    assert_eq!(r.read()["changedBy"], "s-test");
}

#[test]
fn an_agent_raising_gets_a_card_and_nothing_changes() {
    let r = one("raise");
    let reply = r
        .ask(json!({"level": "tiered", "consent": {"reason": "the evidence is in"}}))
        .expect("raise");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.local(), Level::Ask);
    let id = reply["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    assert_eq!(row.kind, AUTONOMY);
    assert_eq!(row.change["from"], "ask");
    assert_eq!(row.change["to"], "tiered");
    assert_eq!(row.change["apply"]["op"], ops::PROJECTS_AUTONOMY_SET);
    r.apply(id).expect("allowed");
    assert_eq!(r.local(), Level::Tiered);
    let again = r.apply(id).expect_err("spent");
    assert_eq!(reason(&again), "needs_consent");
}

#[test]
fn a_level_that_moved_since_the_card_makes_it_stale() {
    let r = one("stale");
    let reply = r.ask(json!({"level": "full"})).expect("raise");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.app_set("tiered");
    let late = r.apply(&id).expect_err("stale");
    assert_eq!(reason(&late), "stale");
    assert_eq!(r.local(), Level::Tiered);
}

#[test]
fn the_same_level_unknown_levels_and_projects_are_refused() {
    let r = one("refuse");
    assert_eq!(
        reason(&r.ask(json!({"level": "ask"})).expect_err("same")),
        "no_change"
    );
    assert_eq!(
        reason(&r.ask(json!({"level": "auto"})).expect_err("level")),
        "bad_value"
    );
    assert_eq!(
        reason(
            &r.ask(json!({"level": "full", "project": "nothing"}))
                .expect_err("project")
        ),
        "no_project"
    );
    let several = rig("several", vec![("a", "octo/a"), ("b", "octo/b")]);
    let error = several
        .ops
        .call(&agent_caller(), ops::PROJECTS_AUTONOMY, &json!({}))
        .expect_err("several");
    assert_eq!(reason(&error), "no_project");
    let named = several
        .ops
        .call(
            &agent_caller(),
            ops::PROJECTS_AUTONOMY,
            &json!({"project": "b"}),
        )
        .expect("named");
    assert_eq!(named["project"], "octo/b");
}

#[test]
fn a_dry_run_changes_nothing_and_opens_no_card() {
    let r = one("dry");
    let raise = r
        .ask(json!({"level": "full", "dryRun": true}))
        .expect("dry raise");
    assert_eq!(raise["would"], "ask");
    r.app_set("full");
    let lower = r
        .ask(json!({"level": "ask", "dryRun": true}))
        .expect("dry lower");
    assert_eq!(lower["would"], "apply");
    assert_eq!(r.local(), Level::Full);
}

fn held(r: &Rig) -> Vec<Tier> {
    earned::holds(&r.tmp.path("data"), "octo/hello")
        .unwrap()
        .into_iter()
        .map(|h| h.tier)
        .collect()
}

#[test]
fn without_the_delivery_app_the_file_gives_ask_and_says_why() {
    let r = one("no-app");
    r.app_set("full");
    *r.app.lock().unwrap() = false;
    let read = r.read();
    assert_eq!(read["repo"], "ask");
    assert_eq!(read["level"], "ask");
    assert_eq!(read["repoApp"], false);
    assert_eq!(read["repoWhy"][0]["blocker"], "noApp");
    *r.app.lock().unwrap() = true;
    *r.phase.lock().unwrap() = Some(2);
    let read = r.read();
    assert_eq!(read["repoWhy"][0]["blocker"], "phase");
    assert_eq!(read["repoWhy"].as_array().unwrap().len(), 1);
}

#[test]
fn an_agent_records_a_revert_at_once_and_the_tier_needs_a_person() {
    let r = one("revert");
    let reply = r.ask(json!({"revert": "T1", "pr": 12})).expect("revert");
    assert_eq!(reply["free"], true);
    assert_eq!(reply["recorded"], true);
    assert_eq!(reply["tier"], "T1");
    assert_eq!(reply["needsPerson"], json!(["T1"]));
    assert_eq!(reply["holds"][0]["pull"], 12);
    assert_eq!(reply["holds"][0]["by"], "s-test");
    assert_eq!(held(&r), vec![Tier::T1]);
    let again = r.ask(json!({"revert": "t1"})).expect("again");
    assert_eq!(again["recorded"], false);
    let dry = r.ask(json!({"revert": "T0", "dryRun": true})).expect("dry");
    assert_eq!(dry["would"], "apply");
    assert_eq!(held(&r), vec![Tier::T1]);
    for wrong in [json!("T2"), json!("T9"), json!(["T0", "T1"])] {
        let error = r.ask(json!({"revert": wrong})).expect_err("bad tier");
        assert_eq!(reason(&error), "bad_value");
    }
}

#[test]
fn reset_asks_on_a_card_and_only_allow_lifts_the_hold() {
    let r = one("reset");
    let none = r.ask(json!({"reset": true})).expect_err("nothing held");
    assert_eq!(reason(&none), "no_change");
    r.ask(json!({"revert": "T0"})).expect("t0");
    r.ask(json!({"revert": "T1"})).expect("t1");
    let reply = r
        .ask(json!({"reset": true, "tiers": ["T1"], "consent": {"reason": "fixed"}}))
        .expect("card");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(held(&r), vec![Tier::T0, Tier::T1]);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, AUTONOMY);
    assert_eq!(row.change["action"], "reset");
    assert_eq!(row.change["tiers"], json!(["T1"]));
    r.apply(&id).expect("allowed");
    assert_eq!(held(&r), vec![Tier::T0]);
    let spent = r.apply(&id).expect_err("spent");
    assert_eq!(reason(&spent), "needs_consent");
}

#[test]
fn a_reset_card_goes_stale_once_the_tier_was_reset_another_way() {
    let r = one("reset-stale");
    r.ask(json!({"revert": "T0"})).expect("t0");
    let reply = r.ask(json!({"reset": true})).expect("card");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.ops
        .call(
            &app_caller(),
            ops::PROJECTS_AUTONOMY_SET,
            &json!({"project": "octo/hello", "reset": ["T0"]}),
        )
        .expect("app reset");
    assert!(held(&r).is_empty());
    let late = r.apply(&id).expect_err("stale");
    assert_eq!(reason(&late), "stale");
}
