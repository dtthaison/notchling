use super::{AutonomyOps, RepoFile, RepoReader};
use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::AUTONOMY;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use notchling_work::delivery::autonomy::{self, Conditions, Level};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct Rig {
    consent: Arc<ConsentOps>,
    pub ops: Arc<AutonomyOps>,
    phase: Arc<Mutex<Option<u8>>>,
    conditions: Arc<Mutex<Conditions>>,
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
    let conditions = Arc::new(Mutex::new(MET));
    let met = conditions.clone();
    let reader: RepoReader = Arc::new(move |_| match *read.lock().unwrap() {
        Some(phase) => Ok(RepoFile {
            state: json!("valid"),
            phase,
            conditions: *met.lock().unwrap(),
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
        conditions,
        tmp,
    }
}

const MET: Conditions = Conditions {
    gate_pinned: true,
    merge_switch_on: true,
    shadow_compared: true,
};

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

#[test]
fn until_the_point_five_conditions_are_met_the_file_gives_ask_and_says_which() {
    let r = one("conditions");
    r.app_set("full");
    *r.conditions.lock().unwrap() = Conditions {
        merge_switch_on: false,
        ..MET
    };
    let read = r.read();
    assert_eq!(read["repo"], "ask");
    assert_eq!(read["level"], "ask");
    assert_eq!(read["repoWhy"][0]["blocker"], "mergeSwitchOn");
    assert_eq!(read["repoWhy"].as_array().unwrap().len(), 1);
    assert_eq!(read["conditions"]["mergeSwitchOn"], false);
    *r.conditions.lock().unwrap() = MET;
    *r.phase.lock().unwrap() = Some(2);
    let read = r.read();
    assert_eq!(read["repoWhy"][0]["blocker"], "phase");
    assert_eq!(read["repoWhy"].as_array().unwrap().len(), 1);
}

#[test]
fn the_daemon_meets_no_condition_until_it_is_built() {
    assert_eq!(super::conditions_now(), Conditions::default());
    assert_eq!(super::conditions_now().missing().len(), 3);
}

#[test]
fn a_revert_drops_the_project_one_level_at_once_with_no_card() {
    let r = one("revert");
    r.app_set("full");
    assert_eq!(r.read()["level"], "tiered");
    let reply = r.ask(json!({"revert": 12})).expect("revert");
    assert_eq!(reply["free"], true);
    assert_eq!(reply["recorded"], true);
    assert_eq!(reply["state"], "applied");
    assert_eq!(
        reply["change"],
        json!({"project": "octo/hello", "pr": 12, "from": "tiered", "to": "ask"})
    );
    assert_eq!(r.local(), Level::Ask);
    let read = r.read();
    assert_eq!(read["level"], "ask");
    assert_eq!(read["changedBy"], "s-test, revert #12");
    assert_eq!(read["history"][0]["from"], "full");
    assert_eq!(read["history"][0]["to"], "ask");
    let again = r.ask(json!({"revert": 13})).expect("at ask");
    assert_eq!(again["change"]["to"], "ask");
    assert_eq!(r.read()["history"][0]["by"], "s-test, revert #13");
}

#[test]
fn a_revert_at_full_goes_to_tiered_and_only_the_user_raises_it_again() {
    let r = one("revert-full");
    r.app_set("full");
    *r.phase.lock().unwrap() = None;
    let reply = r.ask(json!({"revert": 7})).expect("revert");
    assert_eq!(reply["change"]["from"], "full");
    assert_eq!(reply["change"]["to"], "tiered");
    assert_eq!(r.local(), Level::Tiered);
    let raise = r.ask(json!({"level": "full"})).expect("raise");
    assert_eq!(raise["state"], "waiting", "{raise}");
    assert_eq!(r.local(), Level::Tiered);
}

#[test]
fn a_revert_dry_run_records_nothing_and_a_bad_number_is_refused() {
    let r = one("revert-dry");
    r.app_set("full");
    let dry = r.ask(json!({"revert": 4, "dryRun": true})).expect("dry");
    assert_eq!(dry["would"], "apply");
    assert_eq!(dry["change"]["to"], "ask");
    assert_eq!(r.local(), Level::Full);
    for wrong in [json!("T1"), json!(0), json!(-3), json!([4])] {
        let error = r.ask(json!({"revert": wrong})).expect_err("bad pr");
        assert_eq!(reason(&error), "bad_value");
    }
    assert_eq!(r.local(), Level::Full);
}
