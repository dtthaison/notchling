use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::app_caller;
use crate::delivery_train::Notices;
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::release_ops::{
    beta_argv, smoke_command, stable_argv, Cards, Cut, Fan, ProcessRunner, ReleaseOps, Runner,
    Smoker, NO_FEED,
};
use notchling_engine::inbox::{ActionId, Item};
use notchling_local_api::{ops, ApiError, Caller, Tier};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeRunner {
    cut: Mutex<Vec<String>>,
    promoted: Mutex<Vec<String>>,
}

impl Runner for FakeRunner {
    fn cut_beta(&self, version: &str) -> Result<String, String> {
        self.cut.lock().unwrap().push(version.to_string());
        Ok("opened".to_string())
    }

    fn promote(&self, version: &str) -> Result<String, String> {
        self.promoted.lock().unwrap().push(version.to_string());
        Ok("promoted".to_string())
    }
}

#[derive(Default)]
struct FakeCards {
    offered: Mutex<Vec<(Item, Cut)>>,
}

impl Cards for FakeCards {
    fn offer(&self, item: Item, cut: Cut) {
        self.offered.lock().unwrap().push((item, cut));
    }
}

#[derive(Default)]
struct FakeSmoker {
    started: Mutex<Vec<(String, String)>>,
}

impl Smoker for FakeSmoker {
    fn start(&self, _caller: &Caller, machine: &str, version: &str) -> Result<Value, ApiError> {
        self.started
            .lock()
            .unwrap()
            .push((machine.to_string(), version.to_string()));
        Ok(json!({"job": "j-1", "state": "running"}))
    }
}

struct Rig {
    ops: Arc<ReleaseOps>,
    runner: Arc<FakeRunner>,
    cards: Arc<FakeCards>,
    smoker: Arc<FakeSmoker>,
    _tmp: TempDir,
}

fn rig(name: &str) -> Rig {
    let tmp = TempDir::new(name);
    let runner = Arc::new(FakeRunner::default());
    let cards = Arc::new(FakeCards::default());
    let smoker = Arc::new(FakeSmoker::default());
    let ops = ReleaseOps::new(
        tmp.path("data"),
        runner.clone(),
        cards.clone(),
        smoker.clone(),
        Arc::new(|| 5_000_000),
    );
    Rig {
        ops,
        runner,
        cards,
        smoker,
        _tmp: tmp,
    }
}

fn call(rig: &Rig, op: &str, args: Value) -> Result<Value, ApiError> {
    rig.ops.call(&app_caller(), op, &args)
}

fn record(rig: &Rig, version: &str, result: &str, build: &str, project: Option<&str>) -> Value {
    let mut args = json!({"version": version, "result": result, "machine": "m1", "build": build});
    if let Some(project) = project {
        args["project"] = json!(project);
    }
    call(rig, ops::RELEASE_SMOKE_RECORD, args).expect("record")
}

fn reason(error: &ApiError) -> Option<&str> {
    error.data.as_ref().and_then(|data| data["reason"].as_str())
}

#[test]
fn release_ops_have_the_right_tiers() {
    let rig = rig("release-specs");
    let tier = |op| rig.ops.spec(op).map(|s| s.tier);
    assert_eq!(tier(ops::RELEASE_SWITCH_ON), Some(Tier::App));
    for op in [
        ops::RELEASE_CUT,
        ops::RELEASE_PROMOTE,
        ops::RELEASE_SMOKE_RECORD,
        ops::RELEASE_SMOKE_STATUS,
        ops::RELEASE_SWITCH_OFF,
    ] {
        assert_eq!(tier(op), Some(Tier::Agent), "{op}");
    }
}

#[test]
fn a_smoke_record_is_kept_and_read_back() {
    let rig = rig("release-record");
    let reply = record(&rig, "2.1.0", "pass", "beta", None);
    assert_eq!(reply["recorded"]["result"], "pass");
    assert_eq!(reply["recorded"]["at"], 5000);
    let status = call(&rig, ops::RELEASE_SMOKE_STATUS, json!({"version": "2.1.0"})).unwrap();
    assert_eq!(status["records"].as_array().unwrap().len(), 1);
    assert_eq!(status["canPromote"], true);
    let other = call(&rig, ops::RELEASE_SMOKE_STATUS, json!({"version": "2.2.0"})).unwrap();
    assert_eq!(other["canPromote"], false);
    assert_eq!(other["why"], "no_smoke_record");
}

#[test]
fn a_bad_record_is_refused() {
    let rig = rig("release-record-bad");
    for args in [
        json!({"version": "2.1", "result": "pass", "machine": "m1"}),
        json!({"version": "2.1.0", "result": "maybe", "machine": "m1"}),
        json!({"version": "2.1.0", "result": "pass", "machine": "m 1"}),
        json!({"version": "2.1.0", "result": "pass"}),
        json!({"version": "2.1.0", "result": "pass", "machine": "m1", "build": "stable"}),
    ] {
        assert!(
            call(&rig, ops::RELEASE_SMOKE_RECORD, args.clone()).is_err(),
            "{args}"
        );
    }
}

#[test]
fn promotion_is_refused_without_a_passing_beta_smoke_record() {
    let rig = rig("release-promote");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    let none = call(&rig, ops::RELEASE_PROMOTE, json!({"version": "2.1.0"})).unwrap_err();
    assert_eq!(reason(&none), Some("no_smoke_record"));
    record(&rig, "2.1.0", "pass", "main", None);
    let main_only = call(&rig, ops::RELEASE_PROMOTE, json!({"version": "2.1.0"})).unwrap_err();
    assert_eq!(reason(&main_only), Some("no_smoke_record"));
    record(&rig, "2.1.0", "fail", "beta", None);
    let failed = call(&rig, ops::RELEASE_PROMOTE, json!({"version": "2.1.0"})).unwrap_err();
    assert_eq!(reason(&failed), Some("smoke_failed"));
    assert!(rig.runner.promoted.lock().unwrap().is_empty());
    record(&rig, "2.1.0", "pass", "beta", None);
    let done = call(&rig, ops::RELEASE_PROMOTE, json!({"version": "2.1.0"})).unwrap();
    assert_eq!(done["promoted"], true);
    assert_eq!(
        *rig.runner.promoted.lock().unwrap(),
        vec!["2.1.0".to_string()]
    );
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: notchling_local_api::ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

#[test]
fn an_agent_cannot_record_a_passing_smoke_run_by_hand() {
    let rig = rig("release-agent-pass");
    let args = json!({"version": "2.1.0", "result": "pass", "machine": "m1", "build": "beta"});
    let refused = rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &args)
        .unwrap_err();
    assert_eq!(reason(&refused), Some("needs_person"));
    let status = call(&rig, ops::RELEASE_SMOKE_STATUS, json!({"version": "2.1.0"})).unwrap();
    assert_eq!(status["canPromote"], false);
    let fail = json!({"version": "2.1.0", "result": "fail", "machine": "m1", "build": "beta"});
    assert!(rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &fail)
        .is_ok());
}

#[test]
fn an_agent_promote_asks_on_a_card_and_promotes_only_when_the_user_presses_it() {
    let rig = rig("release-agent-promote");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    let none = rig
        .ops
        .call(&agent(), ops::RELEASE_PROMOTE, &json!({"version": "2.1.0"}))
        .unwrap_err();
    assert_eq!(reason(&none), Some("no_smoke_record"));
    record(&rig, "2.1.0", "pass", "beta", None);
    let asked = rig
        .ops
        .call(&agent(), ops::RELEASE_PROMOTE, &json!({"version": "2.1.0"}))
        .unwrap();
    assert_eq!(asked["asked"], true);
    assert!(rig.runner.promoted.lock().unwrap().is_empty());
    let offered = rig.cards.offered.lock().unwrap();
    assert_eq!(offered.len(), 1);
    assert!((offered[0].1)());
    assert_eq!(
        *rig.runner.promoted.lock().unwrap(),
        vec!["2.1.0".to_string()]
    );
}

#[test]
fn cut_and_promote_need_the_release_switch() {
    let rig = rig("release-switch");
    record(&rig, "2.1.0", "pass", "beta", None);
    let cut = call(
        &rig,
        ops::RELEASE_CUT,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap_err();
    assert_eq!(reason(&cut), Some("switch_off"));
    let promote = call(&rig, ops::RELEASE_PROMOTE, json!({"version": "2.1.0"})).unwrap_err();
    assert_eq!(reason(&promote), Some("switch_off"));
    assert!(rig.cards.offered.lock().unwrap().is_empty());
    assert!(rig.runner.cut.lock().unwrap().is_empty());
}

#[test]
fn a_cut_asks_on_a_card_and_runs_only_when_the_user_presses_it() {
    let rig = rig("release-cut");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    let reply = call(
        &rig,
        ops::RELEASE_CUT,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap();
    assert_eq!(reply["asked"], true);
    assert!(
        rig.runner.cut.lock().unwrap().is_empty(),
        "asking cuts nothing"
    );
    let offered = rig.cards.offered.lock().unwrap();
    assert_eq!(offered.len(), 1);
    let (item, cut) = &offered[0];
    assert!(item.title.contains("2.1.0"), "{}", item.title);
    assert!(item
        .actions
        .iter()
        .any(|a| a.id == ActionId::Continue && a.primary));
    assert!(cut());
    assert_eq!(*rig.runner.cut.lock().unwrap(), vec!["2.1.0".to_string()]);
}

#[test]
fn turning_the_switch_off_stops_a_card_already_open() {
    let rig = rig("release-switch-off");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    call(
        &rig,
        ops::RELEASE_CUT,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap();
    let off = call(&rig, ops::RELEASE_SWITCH_OFF, json!({})).unwrap();
    assert_eq!(off["changed"], true);
    let offered = rig.cards.offered.lock().unwrap();
    assert!(!(offered[0].1)());
    assert!(rig.runner.cut.lock().unwrap().is_empty());
}

#[test]
fn a_landed_batch_then_a_passing_smoke_run_offers_cut_beta() {
    let rig = rig("release-landed");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    let fan = Fan(vec![rig.ops.clone() as Arc<dyn Notices>]);
    let before = record(&rig, "2.1.0", "pass", "main", Some("octo/hello"));
    assert_eq!(before["offered"], false, "nothing landed yet");
    fan.landed("octo/hello", &[3, 4], "0123456789abcdef");
    let failed = record(&rig, "2.1.0", "fail", "main", Some("octo/hello"));
    assert_eq!(
        failed["offered"], false,
        "a failed smoke run offers nothing"
    );
    let beta = record(&rig, "2.1.0", "pass", "beta", Some("octo/hello"));
    assert_eq!(
        beta["offered"], false,
        "only the main build's smoke run offers a cut"
    );
    let passed = record(&rig, "2.1.0", "pass", "main", Some("octo/hello"));
    assert_eq!(passed["offered"], true);
    let offered = rig.cards.offered.lock().unwrap();
    assert_eq!(offered.len(), 1);
    assert!(
        offered[0].0.title.contains("Cut Beta 2.1.0"),
        "{}",
        offered[0].0.title
    );
    drop(offered);
    let again = record(&rig, "2.1.0", "pass", "main", Some("octo/hello"));
    assert_eq!(again["offered"], false, "one landing is offered once");
}

#[test]
fn the_card_goes_into_the_inbox_and_pressing_it_cuts() {
    let tmp = TempDir::new("release-inbox");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let runner = Arc::new(FakeRunner::default());
    let release = ReleaseOps::new(
        tmp.path("data"),
        runner.clone(),
        crate::release_ops::InboxCards::new(inbox.clone()),
        Arc::new(FakeSmoker::default()),
        Arc::new(|| 5_000_000),
    );
    release
        .call(&app_caller(), ops::RELEASE_SWITCH_ON, &json!({}))
        .unwrap();
    release
        .call(
            &app_caller(),
            ops::RELEASE_CUT,
            &json!({"version": "2.1.0", "project": "octo/hello"}),
        )
        .unwrap();
    let items = inbox.items();
    assert_eq!(items.len(), 1);
    let id = items[0].id.clone();
    inbox
        .call(
            &app_caller(),
            ops::INBOX_ANSWER,
            &json!({"id": id, "action": "continue"}),
        )
        .expect("answer");
    assert_eq!(*runner.cut.lock().unwrap(), vec!["2.1.0".to_string()]);
}

#[test]
fn the_beta_cut_runs_the_beta_channel_and_promotion_the_stable_one() {
    assert_eq!(
        beta_argv("2.1.0"),
        [
            "tools/release/release.py",
            "2.1.0",
            "--channel",
            "beta",
            "--push",
            "--open-pr"
        ]
    );
    assert_eq!(
        stable_argv("2.1.0", "feeds/appcast.xml"),
        [
            "tools/release/release.py",
            "2.1.0",
            "--channel",
            "stable",
            "--feed",
            "feeds/appcast.xml"
        ]
    );
    let runner = ProcessRunner::new(std::path::PathBuf::from("."), None);
    assert_eq!(runner.promote("2.1.0").unwrap_err(), NO_FEED);
}

#[test]
fn smoke_run_starts_the_fixed_script_on_m1_unless_told_a_machine() {
    let rig = rig("release-smoke-run");
    assert_eq!(smoke_command("2.1.0"), "sh tools/release/smoke.sh 2.1.0");
    let reply = call(&rig, ops::RELEASE_SMOKE_RUN, json!({"version": "2.1.0"})).unwrap();
    assert_eq!(reply["job"], "j-1");
    call(
        &rig,
        ops::RELEASE_SMOKE_RUN,
        json!({"version": "2.1.0", "machine": "linux-1"}),
    )
    .unwrap();
    assert_eq!(
        *rig.smoker.started.lock().unwrap(),
        vec![
            ("m1".to_string(), "2.1.0".to_string()),
            ("linux-1".to_string(), "2.1.0".to_string())
        ]
    );
    for bad in [
        json!({"version": "2.1"}),
        json!({"version": "2.1.0", "machine": "a b"}),
        json!({}),
    ] {
        assert!(call(&rig, ops::RELEASE_SMOKE_RUN, bad).is_err());
    }
    assert_eq!(rig.smoker.started.lock().unwrap().len(), 2);
}

#[test]
fn a_landing_survives_a_restart_and_is_offered_once() {
    let rig = rig("release-restart");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    rig.ops.landed("Octo/Hello", &[3], "0123456789abcdef");
    let again = ReleaseOps::new(
        rig._tmp.path("data"),
        rig.runner.clone(),
        rig.cards.clone(),
        rig.smoker.clone(),
        Arc::new(|| 6_000_000),
    );
    again
        .call(&app_caller(), ops::RELEASE_SWITCH_ON, &json!({}))
        .unwrap();
    let kept = again
        .call(
            &app_caller(),
            ops::RELEASE_SMOKE_RECORD,
            &json!({"version": "2.1.0", "result": "pass", "machine": "m1", "build": "main", "project": "octo/hello"}),
        )
        .unwrap();
    assert_eq!(kept["offered"], true);
    assert_eq!(rig.cards.offered.lock().unwrap().len(), 1);
    let twice = again
        .call(
            &app_caller(),
            ops::RELEASE_SMOKE_RECORD,
            &json!({"version": "2.1.0", "result": "pass", "machine": "m1", "build": "main", "project": "octo/hello"}),
        )
        .unwrap();
    assert_eq!(twice["offered"], false);
}
