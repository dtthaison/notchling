use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::{step_lines, ChecksAsks};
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
    tmp: TempDir,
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
        tmp,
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

fn steps(count: usize) -> Vec<Step> {
    (0..count)
        .map(|i| Step {
            id: format!("s{i}"),
            run: vec!["make".to_string(), format!("t{i}")],
            machines: None,
            layer: None,
            timeout_seconds: None,
        })
        .collect()
}

#[test]
fn step_lines_show_every_step() {
    let text = step_lines(&steps(20));
    assert!(text.starts_with("s0: make t0; s1: make t1"));
    assert!(text.ends_with("s19: make t19"));
    assert_eq!(text.split("; ").count(), 20);
    assert!(!text.contains('+'));
}

fn write_set(r: &Rig, set: Value, top: Value) {
    let mut file = json!({"version": 1, "sets": {"fast": set}, "env": {"pass": ["PATH", "HOME"]}});
    if let (Some(map), Some(extra)) = (file.as_object_mut(), top.as_object()) {
        map.extend(extra.clone());
    }
    std::fs::write(r.project.join(".notchling/checks.json"), file.to_string()).unwrap();
}

#[test]
fn the_card_fact_names_network_writes_env_and_each_file_with_its_hash() {
    let r = rig("fact");
    std::fs::create_dir_all(r.project.join("scripts")).unwrap();
    std::fs::write(r.project.join("scripts/check.sh"), b"echo ok\n").unwrap();
    write_set(
        &r,
        json!({"budgetSeconds": 20,
            "steps": [{"id": "ok", "run": ["/bin/sh", "scripts/check.sh"]}]}),
        json!({"network": true, "writes": ["target"]}),
    );
    let id = r.card();
    let row = r.consent.get_row(&id).unwrap();
    let args = &row.facts[0]["args"];
    let sha = notchling_engine::checks::config::sha256_hex(b"echo ok\n");
    assert_eq!(args["network"], true);
    assert_eq!(args["writes"], "target");
    assert_eq!(args["env"], "PATH, HOME");
    assert_eq!(
        args["files"],
        json!(format!(".notchling/checks.json, scripts/check.sh {sha}"))
    );
    assert_eq!(args["hash"], row.change["hash"]);
    assert_eq!(args["hash"].as_str().map(str::len), Some(64));
}

#[test]
fn a_set_too_long_for_a_card_is_refused_not_cut() {
    let r = rig("long");
    let many: Vec<Value> = (0..60)
        .map(|i| json!({"id": format!("step{i}"), "run": ["/bin/echo", "x".repeat(60)]}))
        .collect();
    write_set(&r, json!({"budgetSeconds": 20, "steps": many}), json!({}));
    let err = r
        .ask(json!({"path": r.path(), "set": "fast"}))
        .expect_err("too long");
    assert_eq!(reason(&err), "too_long");
    assert_eq!(err.data.as_ref().unwrap()["field"], "steps");
}

#[test]
fn the_same_key_returns_the_same_card() {
    let r = rig("replay");
    let args = json!({"path": r.path(), "set": "fast", "consent": {"key": "k1"}});
    let first = r.ask(args.clone()).expect("first");
    let again = r.ask(args).expect("again");
    assert_eq!(first["request"]["id"], again["request"]["id"]);
    assert_eq!(again["state"], "waiting");
}

#[test]
fn a_key_used_for_another_request_is_refused() {
    let r = rig("reused");
    r.ask(json!({"path": r.path(), "set": "fast", "consent": {"key": "k1"}}))
        .expect("first");
    std::fs::write(r.project.join(".notchling/checks.json"), CHANGED).unwrap();
    let err = r
        .ask(json!({"path": r.path(), "set": "fast", "consent": {"key": "k1"}}))
        .expect_err("reused");
    assert_eq!(reason(&err), "key_reused");
}

#[test]
fn a_dry_run_shows_the_card_and_opens_none() {
    let r = rig("dry");
    let reply = r
        .ask(json!({"path": r.path(), "set": "fast", "dryRun": true, "consent": {"key": "k1"}}))
        .expect("dry run");
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert_eq!(reply["change"]["set"], "fast");
    assert_eq!(reply["change"]["apply"]["op"], ops::CHECKS_CONFIG_APPROVE);
    let real = r
        .ask(json!({"path": r.path(), "set": "fast", "consent": {"key": "k1"}}))
        .expect("real ask after a dry run");
    assert_eq!(real["state"], "waiting");
    let row = r
        .consent
        .get_row(real["request"]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(row.kind, CHECKS_APPROVE);
}

fn hooked(r: &Rig) -> Arc<std::sync::atomic::AtomicUsize> {
    let settings = r.project.parent().unwrap().join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    r.checks.link_claude_settings(settings);
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    r.checks.link_install_hook(Arc::new(move || {
        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(json!({"installed": true}))
    }));
    calls
}

impl Rig {
    fn setup_card(&self) -> String {
        let reply = self
            .asks
            .call(
                &agent_caller(),
                ops::CHECKS_SETUP_REQUEST,
                &json!({"path": self.path(), "retries": 2, "reason": "keep main green"}),
            )
            .expect("setup");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn cite(&self, id: &str, op: &'static str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        assert_eq!(row.change["apply"]["op"], op);
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let asks = self.asks.clone();
        let checks = self.checks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            op,
            &args,
            &move |given| match op {
                ops::CHECKS_SETUP_APPLY => asks.call(&app_caller(), op, given),
                _ => checks.call(&app_caller(), op, given),
            },
        )
    }

    fn gate_on(&self) -> bool {
        self.checks.gate_settings_of(&self.path()).unwrap().on
    }
}

#[test]
fn setup_and_request_off_are_agent_acts_and_only_a_card_claims_their_apply() {
    let r = rig("setup-tiers");
    for op in [ops::CHECKS_SETUP_REQUEST, ops::CHECKS_GATE_REQUEST_OFF] {
        assert_eq!(r.asks.spec(op), Some(OpSpec::AGENT_ACTS));
    }
    assert_eq!(r.asks.spec(ops::CHECKS_SETUP_APPLY), Some(OpSpec::APP));
    assert_eq!(r.checks.spec(ops::CHECKS_GATE_SET), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_SETUP_APPLY, &json!({"consentId": "c1"})));
    assert!(cited.claims(ops::CHECKS_GATE_SET, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::CHECKS_GATE_SET, &json!({"on": false})));
}

#[test]
fn the_setup_card_lists_every_missing_step() {
    let r = rig("setup-all");
    hooked(&r);
    let id = r.setup_card();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "setup");
    assert_eq!(row.change["sets"][0]["set"], "fast");
    assert_eq!(row.change["gate"]["maxRetries"], 2);
    assert_eq!(row.change["hook"], true);
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "consent-checks-approve",
            "consent-checks-setup-gate",
            "consent-checks-setup-hook"
        ]
    );
    assert!(!r.gate_on());
    assert_eq!(r.state()["state"], "not_approved");
}

#[test]
fn the_setup_card_lists_only_what_is_missing() {
    let r = rig("setup-some");
    let id = r.card();
    r.apply(&id).expect("approve");
    let id = r.setup_card();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["sets"], json!([]));
    assert_eq!(row.change["hook"], false);
    assert_eq!(row.facts.as_array().map(Vec::len), Some(1));
    assert_eq!(row.facts[0]["line"], "consent-checks-setup-gate");
    r.cite(&id, ops::CHECKS_SETUP_APPLY).expect("apply");
    let again = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": r.path(), "reason": "again"}),
        )
        .expect_err("nothing to ask");
    assert_eq!(reason(&again), "already_set_up");
}

#[test]
fn allow_does_every_step_in_order() {
    let r = rig("setup-allow");
    let calls = hooked(&r);
    let id = r.setup_card();
    let done = r.cite(&id, ops::CHECKS_SETUP_APPLY).expect("apply");
    assert_eq!(done["done"], true, "{done}");
    let steps: Vec<&str> = done["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["step"].as_str())
        .collect();
    assert_eq!(steps, ["approve", "gate", "hook"]);
    assert_eq!(r.state()["state"], "approved");
    assert!(r.gate_on());
    assert_eq!(r.checks.gate_settings_of(&r.path()).unwrap().retries(), 2);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(r.cite(&id, ops::CHECKS_SETUP_APPLY).is_err());
}

#[test]
fn deny_changes_nothing() {
    let r = rig("setup-deny");
    let calls = hooked(&r);
    let id = r.setup_card();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id, ops::CHECKS_SETUP_APPLY).is_err());
    assert_eq!(r.state()["state"], "not_approved");
    assert!(!r.gate_on());
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_set_changed_after_the_setup_card_changes_nothing() {
    let r = rig("setup-stale");
    let id = r.setup_card();
    std::fs::write(r.project.join(".notchling/checks.json"), CHANGED).unwrap();
    let err = r.cite(&id, ops::CHECKS_SETUP_APPLY).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert!(!r.gate_on());
}

#[test]
fn turning_the_gate_off_needs_the_card() {
    let r = rig("gate-off");
    let id = r.setup_card();
    r.cite(&id, ops::CHECKS_SETUP_APPLY).expect("set up");
    assert!(r.gate_on());
    let reply = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": r.path(), "reason": "too slow today"}),
        )
        .expect("request off");
    assert_eq!(reply["state"], "waiting");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.facts[0]["line"], "consent-checks-gate-off");
    assert!(r.gate_on());
    r.cite(&id, ops::CHECKS_GATE_SET).expect("off");
    assert!(!r.gate_on());
    let again = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": r.path(), "reason": "again"}),
        )
        .expect_err("off already");
    assert_eq!(reason(&again), "already_off");
}

impl Rig {
    fn gate_on_at_two(&self) {
        let id = self.setup_card();
        self.cite(&id, ops::CHECKS_SETUP_APPLY).expect("set up");
        assert_eq!(self.gate().retries(), 2);
    }

    fn gate(&self) -> notchling_engine::checks::gate::ProjectGate {
        self.checks.gate_settings_of(&self.path()).unwrap()
    }

    fn open_cards(&self, mark: &str) -> usize {
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE && r.target.contains(mark) && r.state.open())
            .count()
    }

    fn set_gate(&self, mut args: Value) -> Result<Value, ApiError> {
        args["path"] = json!(self.path());
        args["reason"] = json!("tune the gate");
        self.asks
            .call(&agent_caller(), ops::CHECKS_GATE_REQUEST_SET, &args)
    }

    fn pause_gate(&self, mut args: Value) -> Result<Value, ApiError> {
        args["reason"] = json!("flaky test");
        self.asks
            .call(&agent_caller(), ops::CHECKS_GATE_REQUEST_PAUSE, &args)
    }

    fn me(&self) -> notchling_local_api::Bound {
        self.as_root(&self.path())
    }

    fn as_root(&self, root: &str) -> notchling_local_api::Bound {
        notchling_local_api::bind_identity(Some(notchling_local_api::AgentIdentity {
            root: Some("/usr/bin/claude:1734000000".to_string()),
            folder: Some(root.to_string()),
            ..crate::consent_testkit::verified("s-test")
        }))
    }

    fn chain_of(&self, session: &str) -> Option<Value> {
        let status = self
            .checks
            .call(
                &agent_caller(),
                ops::CHECKS_GATE_STATUS,
                &json!({"session": session}),
            )
            .expect("status");
        status.get("chain").cloned()
    }
}

#[test]
fn gate_set_and_pause_are_agent_acts_and_only_a_card_claims_pause() {
    let r = rig("gate-ask-tiers");
    for op in [ops::CHECKS_GATE_REQUEST_SET, ops::CHECKS_GATE_REQUEST_PAUSE] {
        assert_eq!(r.asks.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    assert_eq!(r.checks.spec(ops::CHECKS_GATE_PAUSE), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_GATE_PAUSE, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::CHECKS_GATE_PAUSE, &json!({"session": "s1"})));
}

#[test]
fn a_stricter_gate_change_from_an_agent_applies_with_no_card() {
    use notchling_engine::checks::gate::OnTimeout;
    let r = rig("gate-set-strict");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r
        .set_gate(json!({"maxRetries": 4, "onTimeout": "block"}))
        .expect("stricter");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["state"], "applied");
    assert_eq!(reply["changes"].as_array().map(Vec::len), Some(2));
    let gate = r.gate();
    assert!(gate.on);
    assert_eq!(gate.retries(), 4);
    assert_eq!(gate.on_timeout, OnTimeout::Block);
    assert_eq!(r.open_cards("#gate-set"), 0);
}

#[test]
fn feedback_on_and_warm_start_on_ask_on_a_card() {
    use notchling_engine::checks::turn_end::TurnTool;
    let r = rig("gate-set-neutral");
    r.gate_on_at_two();
    let _me = r.me();
    for args in [
        json!({"feedback": {"codex": true}}),
        json!({"warmStart": true}),
    ] {
        let reply = r.set_gate(args.clone()).expect("asks");
        assert_eq!(reply["state"], "waiting", "{args} {reply}");
    }
    assert_eq!(r.open_cards("#gate-set"), 2);
    assert!(!r.gate().feedback.contains(&TurnTool::Codex));
    assert!(!r.gate().warm);
}

#[test]
fn a_stricter_change_to_another_project_asks_on_a_card() {
    for (i, terminal) in [false, true].into_iter().enumerate() {
        let r = rig(&format!("gate-set-other-{i}"));
        r.gate_on_at_two();
        let elsewhere = r.tmp.path("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let root = if terminal {
            "Terminal".to_string()
        } else {
            elsewhere.display().to_string()
        };
        let _them = r.as_root(&root);
        let reply = r.set_gate(json!({"maxRetries": 3})).expect("asks");
        assert_eq!(reply["state"], "waiting", "{root} {reply}");
        let id = reply["request"]["id"].as_str().unwrap().to_string();
        assert!(r.consent.deny_by_app(&id));
        assert_eq!(r.gate().retries(), 2);
    }
}

#[test]
fn a_gate_that_is_off_is_set_through_setup() {
    let r = rig("gate-set-off");
    let _me = r.me();
    let err = r.set_gate(json!({"maxRetries": 4})).expect_err("off");
    assert_eq!(reason(&err), "gate_off");
    assert!(
        err.message.contains("checks.setup.request"),
        "{}",
        err.message
    );
    assert!(!r.gate_on());
    assert_eq!(r.open_cards("#gate"), 0);
}

#[test]
fn the_free_write_refuses_a_gate_that_changed_since_it_was_read() {
    let r = rig("gate-set-race");
    r.gate_on_at_two();
    let read = r.gate();
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "onTimeout": "block"}),
        )
        .expect("user");
    let err = r
        .checks
        .gate_set_if(&r.path(), &read, &json!({"maxRetries": 4}))
        .expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.gate().retries(), 2);
    let now = r.gate();
    r.checks
        .gate_set_if(&r.path(), &now, &json!({"maxRetries": 4}))
        .expect("fresh");
    assert_eq!(r.gate().retries(), 4);
}

#[test]
fn a_looser_gate_change_makes_one_card_and_changes_nothing_until_yes() {
    let r = rig("gate-set-loose");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r
        .set_gate(json!({"maxRetries": 1, "warmStart": true}))
        .expect("looser");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards("#gate-set"), 1);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "gate_set");
    assert_eq!(
        row.change["changes"],
        json!([
            {"field": "maxRetries", "from": "2", "to": "1", "stricter": false},
            {"field": "warmStart", "from": "off", "to": "on", "stricter": false},
        ])
    );
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect();
    assert_eq!(
        lines,
        [
            "consent-checks-gate-set-retries",
            "consent-checks-gate-set-warm-on"
        ]
    );
    assert_eq!(row.facts[0]["args"]["from"], "2");
    assert_eq!(row.facts[0]["args"]["to"], "1");
    assert_eq!(r.gate().retries(), 2);
    assert!(!r.gate().warm);
    r.cite(&id, ops::CHECKS_GATE_SET).expect("yes");
    assert_eq!(r.gate().retries(), 1);
    assert!(r.gate().warm);
    assert!(r.gate().on);
    assert!(r.cite(&id, ops::CHECKS_GATE_SET).is_err());
}

#[test]
fn no_to_a_looser_gate_change_leaves_the_gate() {
    let r = rig("gate-set-deny");
    r.gate_on_at_two();
    let _me = r.me();
    let reply = r.set_gate(json!({"onTimeout": "block"})).expect("stricter");
    assert_eq!(reply["free"], true);
    let reply = r.set_gate(json!({"onTimeout": "pass"})).expect("looser");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id, ops::CHECKS_GATE_SET).is_err());
    assert_eq!(
        r.gate().on_timeout,
        notchling_engine::checks::gate::OnTimeout::Block
    );
}

#[test]
fn a_gate_changed_after_its_card_is_stale() {
    let r = rig("gate-set-stale");
    r.gate_on_at_two();
    let reply = r.set_gate(json!({"maxRetries": 1})).expect("looser");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "maxRetries": 5}),
        )
        .expect("user");
    let err = r.cite(&id, ops::CHECKS_GATE_SET).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.gate().retries(), 5);
}

#[test]
fn gate_set_refuses_on_off_and_no_change() {
    let r = rig("gate-set-refuse");
    r.gate_on_at_two();
    let err = r.set_gate(json!({"on": false})).expect_err("off");
    assert_eq!(reason(&err), "use_setup_or_off");
    let err = r.set_gate(json!({"maxRetries": 2})).expect_err("same");
    assert_eq!(reason(&err), "no_change");
    assert_eq!(r.open_cards("#gate"), 0);
}

#[test]
fn resuming_is_free_and_pausing_makes_a_card() {
    let r = rig("gate-pause");
    let _me = r.me();
    let reply = r.pause_gate(json!({})).expect("pause");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards("#gate-pause:"), 1);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "gate_pause");
    assert_eq!(row.facts[0]["line"], "consent-checks-gate-pause");
    assert_eq!(row.facts[0]["args"]["project"], json!(r.path()));
    let session = row.change["session"].as_str().unwrap().to_string();
    assert!(!session.is_empty());
    assert!(!r.checks.gate_paused(&session));
    r.cite(&id, ops::CHECKS_GATE_PAUSE).expect("yes");
    assert!(r.checks.gate_paused(&session));
    let again = r.pause_gate(json!({})).expect_err("paused already");
    assert_eq!(reason(&again), "already_paused");
    let reply = r.pause_gate(json!({"paused": false})).expect("resume");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["paused"], false);
    assert!(!r.checks.gate_paused(&session));
    assert_eq!(r.open_cards("#gate-pause:"), 0);
}

#[test]
fn no_to_a_pause_leaves_the_gate_holding() {
    let r = rig("gate-pause-deny");
    let _me = r.me();
    let reply = r.pause_gate(json!({})).expect("pause");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let session = r.consent.get_row(&id).unwrap().change["session"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id, ops::CHECKS_GATE_PAUSE).is_err());
    assert!(!r.checks.gate_paused(&session));
}

#[test]
fn an_agent_pauses_only_its_own_session_in_its_own_project() {
    let r = rig("gate-pause-own");
    let elsewhere = r.tmp.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = std::fs::canonicalize(&elsewhere).unwrap();
    {
        let _me = r.me();
        let err = r
            .pause_gate(json!({"session": "someone-else"}))
            .expect_err("other session");
        assert_eq!(reason(&err), "not_own_session");
        let err = r
            .pause_gate(json!({"session": "someone-else", "paused": false}))
            .expect_err("other session");
        assert_eq!(reason(&err), "not_own_session");
        let err = r
            .pause_gate(json!({"path": elsewhere.display().to_string()}))
            .expect_err("other project");
        assert_eq!(reason(&err), "not_own_project");
        let reply = r
            .pause_gate(json!({"session": "s-test", "path": r.path()}))
            .expect("own");
        assert_eq!(reply["state"], "waiting", "{reply}");
    }
    let _shell = r.as_root("Terminal");
    let err = r.pause_gate(json!({})).expect_err("no project");
    assert_eq!(reason(&err), "not_own_project");
    assert_eq!(r.open_cards("#gate-pause:"), 1);
    assert!(r.chain_of("someone-else").is_none());
}

#[test]
fn resuming_a_session_that_is_not_paused_makes_no_chain() {
    let r = rig("gate-resume-unknown");
    let _me = r.me();
    let err = r
        .pause_gate(json!({"paused": false}))
        .expect_err("not paused");
    assert_eq!(reason(&err), "not_paused");
    assert!(r.chain_of("s-test").is_none());
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_PAUSE,
            &json!({"session": "never-seen", "paused": false}),
        )
        .expect("app resume");
    assert!(r.chain_of("never-seen").is_none());
}

fn wire_install_off(r: &Rig) {
    use crate::install_ops::{InstallOps, InstallSetup};
    use crate::switches::{SwitchFlag, INSTALL, INSTALL_OFF};
    let claude = r.tmp.path("claude");
    std::fs::create_dir_all(&claude).unwrap();
    let settings = claude.join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    r.checks.link_claude_settings(settings.clone());
    let setup = InstallSetup {
        settings,
        tools: notchling_engine::install::ToolRoots {
            claude,
            codex: r.tmp.path("codex"),
            antigravity: r.tmp.path("gemini"),
        },
        binary: Some(PathBuf::from("/opt/notchling/bin/notchling")),
        os: notchling_platform::paths::Os::Mac,
        skills: Vec::new(),
        guard_data: Some(r.tmp.path("data")),
    };
    let switch = SwitchFlag::off(INSTALL, INSTALL_OFF);
    let install = Arc::new(InstallOps::new(setup, switch));
    r.checks.link_install_hook(Arc::new(move || {
        install.run(
            ops::INSTALL_APPLY,
            &json!({"what": [notchling_engine::install::GATE_HOOKS]}),
        )
    }));
}

#[test]
fn install_switch_off_fails_the_card_and_restores_the_gate() {
    let r = rig("setup-switch-off");
    wire_install_off(&r);
    let id = r.setup_card();
    let err = r.cite(&id, ops::CHECKS_SETUP_APPLY).expect_err("off");
    assert_eq!(reason(&err), "switch_off");
    assert!(err.message.contains("hook"), "{}", err.message);
    let steps = err.data.as_ref().unwrap()["steps"].as_array().unwrap();
    let hook = steps.iter().find(|s| s["step"] == "hook").expect("hook");
    assert_eq!(hook["ok"], false);
    assert_eq!(hook["reason"], "switch_off");
    assert_eq!(hook["error"], crate::switches::INSTALL_OFF);
    assert_eq!(r.consent.get_row(&id).unwrap().state.as_str(), "failed");
    assert!(!r.gate_on());
    assert_eq!(r.checks.gate_settings_of(&r.path()).unwrap().retries(), 3);
    assert_eq!(r.checks.gate_slot(), Some(false));
}

#[test]
fn a_hook_install_error_restores_the_gate_and_fails_the_card() {
    let r = rig("setup-hook-error");
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "on": false, "maxRetries": 4, "warmStart": true}),
        )
        .expect("prior gate");
    let settings = r.tmp.path("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    r.checks.link_claude_settings(settings);
    r.checks.link_install_hook(Arc::new(|| {
        Err(ApiError::new(
            notchling_local_api::ErrorCode::Failed,
            "settings.json is read-only",
        ))
    }));
    let id = r.setup_card();
    let err = r.cite(&id, ops::CHECKS_SETUP_APPLY).expect_err("hook");
    assert!(err.message.contains("hook"), "{}", err.message);
    assert_eq!(r.consent.get_row(&id).unwrap().state.as_str(), "failed");
    let gate = r.checks.gate_settings_of(&r.path()).unwrap();
    assert!(!gate.on);
    assert_eq!(gate.retries(), 4);
    assert!(gate.warm);
}

#[test]
fn setup_apply_without_a_consent_id_is_refused_and_changes_nothing() {
    use notchling_local_api::Handler;
    let r = rig("setup-no-consent");
    let calls = hooked(&r);
    let id = r.setup_card();
    let row = r.consent.get_row(&id).unwrap();
    let inner = row.change["apply"]["args"].clone();
    let mut with_null = inner.clone();
    with_null["consentId"] = Value::Null;
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_SETUP_APPLY, &inner));
    assert!(cited.claims(ops::CHECKS_SETUP_APPLY, &with_null));
    let sessions = Arc::new(std::sync::Mutex::new(json!([])));
    let wired = crate::checks_asks::wire(
        crate::daemon_wiring::Ops::new(sessions),
        r.consent.clone(),
        r.checks.clone(),
    );
    for bad in [&inner, &with_null] {
        let err = wired
            .call(&app_caller(), ops::CHECKS_SETUP_APPLY, bad)
            .expect_err("wired");
        assert_eq!(reason(&err), "needs_consent");
        let direct = r
            .asks
            .call(&app_caller(), ops::CHECKS_SETUP_APPLY, bad)
            .expect_err("direct");
        assert_eq!(reason(&direct), "needs_consent");
    }
    let card = r.card();
    let mut wrong = inner;
    wrong["consentId"] = json!(card);
    let err = wired
        .call(&app_caller(), ops::CHECKS_SETUP_APPLY, &wrong)
        .expect_err("wrong card");
    assert_eq!(reason(&err), "needs_consent");
    assert_eq!(r.state()["state"], "not_approved");
    assert!(!r.gate_on());
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(r.consent.get_row(&id).unwrap().state.as_str(), "waiting");
    assert_eq!(r.consent.get_row(&card).unwrap().state.as_str(), "waiting");
}

#[test]
fn a_session_in_a_subfolder_owns_its_project_and_a_parent_folder_does_not() {
    let r = rig("gate-set-sub");
    r.gate_on_at_two();
    let sub = r.project.join("crates").join("x");
    std::fs::create_dir_all(&sub).unwrap();
    {
        let _me = r.as_root(&sub.display().to_string());
        let reply = r.set_gate(json!({"maxRetries": 3})).expect("free");
        assert_eq!(reply["state"], "applied", "{reply}");
    }
    assert_eq!(r.gate().retries(), 3);
    let parent = r.project.parent().unwrap().display().to_string();
    let _up = r.as_root(&parent);
    let reply = r.set_gate(json!({"maxRetries": 4})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.gate().retries(), 3);
}
