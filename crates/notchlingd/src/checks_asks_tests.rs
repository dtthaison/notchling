use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::{step_lines, ChecksAsks, MAX_STEPS_SHOWN};
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::checks::config::Step;
use notchling_engine::consent::CHECKS_APPROVE;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;
const CHANGED: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","bye"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    project: PathBuf,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("checks-asks-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(project.join(".notchling")).ok();
    std::fs::write(project.join(".notchling/checks.json"), FILE).ok();
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).ok();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        project,
        _tmp: tmp,
    }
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
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn ask(&self, args: Value) -> Result<Value, ApiError> {
        self.asks
            .call(&agent_caller(), ops::CHECKS_APPROVAL_REQUEST, &args)
    }

    fn card(&self) -> String {
        let reply = self
            .ask(json!({"path": self.path(), "set": "fast", "reason": "the gate needs it"}))
            .expect("ask");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn state(&self) -> Value {
        let config = self
            .checks
            .call(
                &agent_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": self.path()}),
            )
            .expect("config");
        config["sets"][0].clone()
    }

    fn apply_with(&self, id: &str, args: Value) -> Result<Value, ApiError> {
        let mut args = args;
        args["consentId"] = json!(id);
        let checks = self.checks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_CONFIG_APPROVE,
            &args,
            &move |given| checks.call(&app_caller(), ops::CHECKS_CONFIG_APPROVE, given),
        )
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        self.apply_with(id, row.change["apply"]["args"].clone())
    }
}

#[test]
fn the_request_is_an_agent_act_and_only_a_card_claims_approve() {
    let r = rig("tiers");
    assert_eq!(
        r.asks.spec(ops::CHECKS_APPROVAL_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert!(r.asks.spec(ops::CHECKS_CONFIG_APPROVE).is_none());
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_CONFIG_APPROVE, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::CHECKS_CONFIG_APPROVE, &json!({"set": "fast"})));
    assert!(!cited.claims(ops::CHECKS_RUN, &json!({"consentId": "c1"})));
}

#[test]
fn the_card_shows_the_set_its_steps_and_the_files_hashed_and_approves_nothing() {
    let r = rig("card");
    let id = r.card();
    let row = r.consent.get_row(&id).unwrap();
    let hash = r.state()["hash"].as_str().unwrap().to_string();
    assert_eq!(row.kind, CHECKS_APPROVE);
    assert_eq!(row.change["set"], "fast");
    assert_eq!(row.change["hash"], json!(hash));
    assert_eq!(row.change["state"], "not_approved");
    assert_eq!(row.change["steps"][0]["run"], json!(["/bin/echo", "hi"]));
    assert_eq!(row.change["files"][0]["path"], ".notchling/checks.json");
    assert_eq!(row.change["apply"]["op"], ops::CHECKS_CONFIG_APPROVE);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"path": r.path(), "set": "fast", "hash": hash})
    );
    assert_eq!(row.facts[0]["line"], "consent-checks-approve");
    assert_eq!(r.state()["state"], "not_approved");
}

#[test]
fn approving_on_the_card_approves_the_hash_shown_once() {
    let r = rig("allow");
    let id = r.card();
    let done = r.apply(&id).expect("apply");
    assert_eq!(done["approved"]["set"], "fast");
    assert_eq!(r.state()["state"], "approved");
    let again = r.apply(&id).expect_err("spent");
    assert!(!reason(&again).is_empty());
}

#[test]
fn a_set_changed_after_the_card_was_shown_is_not_approved() {
    let r = rig("stale");
    let id = r.card();
    std::fs::write(r.project.join(".notchling/checks.json"), CHANGED).unwrap();
    let err = r.apply(&id).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.state()["state"], "not_approved");
}

#[test]
fn a_card_cannot_approve_another_hash_than_it_shows() {
    let r = rig("other");
    let id = r.card();
    let args = json!({"path": r.path(), "set": "fast", "hash": "0".repeat(64)});
    let err = r.apply_with(&id, args).expect_err("other hash");
    assert_eq!(reason(&err), "needs_consent");
    assert_eq!(r.state()["state"], "not_approved");
}

#[test]
fn an_approved_set_is_not_asked_again_and_an_agent_cannot_approve() {
    let r = rig("again");
    let id = r.card();
    r.apply(&id).expect("apply");
    let err = r
        .ask(json!({"path": r.path(), "set": "fast"}))
        .expect_err("approved");
    assert_eq!(reason(&err), "already_approved");
    let unknown = r
        .ask(json!({"path": r.path(), "set": "nope"}))
        .expect_err("no set");
    assert_eq!(reason(&unknown), "no_set");
    let hash = r.state()["hash"].as_str().unwrap().to_string();
    let direct = Cited::apply(
        &*r.asks,
        &agent_caller(),
        ops::CHECKS_CONFIG_APPROVE,
        &json!({"path": r.path(), "set": "fast", "hash": hash, "consentId": id}),
        &|_| Ok(json!({})),
    );
    assert!(direct.is_err());
}

#[test]
fn step_lines_are_capped() {
    let steps: Vec<Step> = (0..MAX_STEPS_SHOWN + 2)
        .map(|i| Step {
            id: format!("s{i}"),
            run: vec!["make".to_string(), format!("t{i}")],
            layer: None,
            timeout_seconds: None,
        })
        .collect();
    let text = step_lines(&steps);
    assert!(text.starts_with("s0: make t0; s1: make t1"));
    assert!(text.ends_with("; +2"));
    assert_eq!(text.split("; ").count(), MAX_STEPS_SHOWN + 1);
}
