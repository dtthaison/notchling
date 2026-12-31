use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::app_caller;
use crate::delivery_train::Notices;
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::release_ops::{
    beta_argv, smoke_command, stable_argv, Cards, Cut, Fan, Parts, ProcessRunner, ReleaseOps,
    Runner, SmokeRun, Smoker, NO_FEED, NO_RUNNER,
};
use notchling_engine::inbox::{ActionId, Item};
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_work::delivery::release_config::Release;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeRunner {
    cut: Mutex<Vec<String>>,
    promoted: Mutex<Vec<String>>,
}

impl Runner for FakeRunner {
    fn cut_beta(&self, release: &Release, version: &str) -> Result<String, String> {
        assert_eq!(release.repo.as_deref(), Some("/srv/notchling"));
        self.cut.lock().unwrap().push(version.to_string());
        Ok("opened".to_string())
    }

    fn promote(&self, _release: &Release, version: &str, beta: u32) -> Result<String, String> {
        assert_eq!(beta, 1);
        self.promoted.lock().unwrap().push(version.to_string());
        Ok("promoted".to_string())
    }
}

fn release() -> Release {
    let mut release = Release {
        repo: Some("/srv/notchling".into()),
        python: Some("/usr/bin/python3".into()),
        smoke_machine: Some("m1".into()),
        ..Release::default()
    };
    for (machine, root) in [("m1", "/Users/ci"), ("linux-1", "/home/ci")] {
        release
            .bundles
            .insert(machine.into(), format!("{root}/build/Notchling.app"));
        release
            .checkouts
            .insert(machine.into(), format!("{root}/notchling"));
    }
    release
}

fn make(
    data: std::path::PathBuf,
    runner: Arc<dyn Runner>,
    cards: Arc<dyn Cards>,
    smoker: Arc<dyn Smoker>,
) -> Arc<ReleaseOps> {
    ReleaseOps::new(
        data,
        Parts {
            runner,
            cards,
            smoker,
            configs: Arc::new(|_| Some(release())),
        },
        Arc::new(|| 5_000_000),
    )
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
    runs: Mutex<Vec<SmokeRun>>,
    exit: Mutex<Option<i64>>,
}

impl Smoker for FakeSmoker {
    fn start(&self, _caller: &Caller, run: &SmokeRun) -> Result<Value, ApiError> {
        self.started
            .lock()
            .unwrap()
            .push((run.machine.clone(), run.version.clone()));
        self.runs.lock().unwrap().push(run.clone());
        Ok(json!({"job": "j-1", "state": "running"}))
    }

    fn job_exit(&self, _caller: &Caller, _job: &str) -> Option<i64> {
        *self.exit.lock().unwrap()
    }
}

struct Rig {
    pub ops: Arc<ReleaseOps>,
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
    let ops = make(
        tmp.path("data"),
        runner.clone(),
        cards.clone(),
        smoker.clone(),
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
    if build == "beta" {
        args["beta"] = json!(1);
    }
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
    let status = call(
        &rig,
        ops::RELEASE_SMOKE_STATUS,
        json!({"version": "2.1.0", "beta": 1}),
    )
    .unwrap();
    assert_eq!(status["records"].as_array().unwrap().len(), 1);
    assert_eq!(status["canPromote"], true);
    let other = call(
        &rig,
        ops::RELEASE_SMOKE_STATUS,
        json!({"version": "2.2.0", "beta": 1}),
    )
    .unwrap();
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
    let none = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap_err();
    assert_eq!(reason(&none), Some("no_smoke_record"));
    record(&rig, "2.1.0", "pass", "main", None);
    let main_only = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap_err();
    assert_eq!(reason(&main_only), Some("no_smoke_record"));
    record(&rig, "2.1.0", "fail", "beta", None);
    let failed = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap_err();
    assert_eq!(reason(&failed), Some("smoke_failed"));
    assert!(rig.runner.promoted.lock().unwrap().is_empty());
    record(&rig, "2.1.0", "pass", "beta", None);
    let done = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap();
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
    let status = call(
        &rig,
        ops::RELEASE_SMOKE_STATUS,
        json!({"version": "2.1.0", "beta": 1}),
    )
    .unwrap();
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
        .call(
            &agent(),
            ops::RELEASE_PROMOTE,
            &json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
        )
        .unwrap_err();
    assert_eq!(reason(&none), Some("no_smoke_record"));
    record(&rig, "2.1.0", "pass", "beta", None);
    let asked = rig
        .ops
        .call(
            &agent(),
            ops::RELEASE_PROMOTE,
            &json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
        )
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
    let promote = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap_err();
    assert_eq!(reason(&promote), Some("switch_off"));
    assert!(rig.cards.offered.lock().unwrap().is_empty());
    assert!(rig.runner.cut.lock().unwrap().is_empty());
}

struct Shut;

impl notchling_engine::forge::permission::Gate for Shut {
    fn allows(&self, _: &str, _: notchling_engine::forge::permission::Permission) -> bool {
        false
    }
}

#[test]
fn cut_and_promote_also_need_the_release_permission_for_the_project() {
    let rig = rig("release-permission");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    let shut: Arc<dyn notchling_engine::forge::permission::Gate> = Arc::new(Shut);
    rig.ops.link_gate(shut.clone());
    record(&rig, "2.1.0", "pass", "beta", None);
    let cut = call(
        &rig,
        ops::RELEASE_CUT,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap_err();
    assert_eq!(reason(&cut), Some("switch_off"));
    assert!(cut.message.contains("release switch is off for octo/hello"));
    let promote = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap_err();
    assert!(promote.message.contains("release switch is off"));
    assert!(rig.cards.offered.lock().unwrap().is_empty());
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
    let release = make(
        tmp.path("data"),
        runner.clone(),
        crate::release_ops::InboxCards::new(inbox.clone()),
        Arc::new(FakeSmoker::default()),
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
        stable_argv("2.1.0", "feeds/appcast.xml", 3),
        [
            "tools/release/release.py",
            "2.1.0",
            "--channel",
            "stable",
            "--feed",
            "feeds/appcast.xml",
            "--beta",
            "3"
        ]
    );
    let runner = ProcessRunner::new(None);
    assert_eq!(runner.promote(&release(), "2.1.0", 1).unwrap_err(), NO_FEED);
    let feed = ProcessRunner::new(Some(std::path::PathBuf::from("feeds/appcast.xml")));
    assert_eq!(
        feed.cut_beta(&Release::default(), "2.1.0").unwrap_err(),
        NO_RUNNER
    );
}

#[test]
fn smoke_run_sends_the_target_machines_own_paths_and_needs_a_project() {
    let rig = rig("release-smoke-run");
    assert_eq!(
        smoke_command("2.1.0", "/Users/ci/build/Notchling.app"),
        "sh tools/release/smoke.sh 2.1.0 '/Users/ci/build/Notchling.app'"
    );
    let reply = call(
        &rig,
        ops::RELEASE_SMOKE_RUN,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap();
    assert_eq!(reply["job"], "j-1");
    call(
        &rig,
        ops::RELEASE_SMOKE_RUN,
        json!({"version": "2.1.0", "project": "octo/hello", "machine": "linux-1"}),
    )
    .unwrap();
    let runs = rig.smoker.runs.lock().unwrap().clone();
    assert_eq!(runs[0].machine, "m1");
    assert_eq!(runs[0].bundle, "/Users/ci/build/Notchling.app");
    assert_eq!(runs[0].cwd, "/Users/ci/notchling");
    assert_eq!(runs[1].bundle, "/home/ci/build/Notchling.app");
    assert_eq!(runs[1].cwd, "/home/ci/notchling");
    for bad in [
        json!({"version": "2.1", "project": "octo/hello"}),
        json!({"version": "2.1.0", "project": "octo/hello", "machine": "a b"}),
        json!({"version": "2.1.0", "project": "octo/hello", "machine": "m9"}),
        json!({"version": "2.1.0"}),
        json!({}),
    ] {
        assert!(call(&rig, ops::RELEASE_SMOKE_RUN, bad).is_err());
    }
    assert_eq!(rig.smoker.started.lock().unwrap().len(), 2);
}

#[test]
fn an_agent_records_a_pass_only_for_a_smoke_job_notchling_started_that_exited_zero() {
    let rig = rig("release-smoke-job");
    let pass = |job: &str| json!({"version": "2.1.0", "result": "pass", "machine": "m1", "build": "beta", "beta": 1, "job": job});
    let unknown = rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &pass("j-1"))
        .unwrap_err();
    assert_eq!(reason(&unknown), Some("needs_person"));
    call(
        &rig,
        ops::RELEASE_SMOKE_RUN,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 1}),
    )
    .unwrap();
    *rig.smoker.exit.lock().unwrap() = Some(1);
    let failed = rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &pass("j-1"))
        .unwrap_err();
    assert_eq!(reason(&failed), Some("needs_person"));
    *rig.smoker.exit.lock().unwrap() = None;
    assert!(rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &pass("j-1"))
        .is_err());
    *rig.smoker.exit.lock().unwrap() = Some(0);
    let kept = rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &pass("j-1"))
        .unwrap();
    assert_eq!(kept["recorded"]["job"], "j-1");
    assert_eq!(kept["recorded"]["beta"], 1);
    assert_eq!(kept["recorded"]["project"], "octo/hello");
    assert!(rig
        .ops
        .call(&agent(), ops::RELEASE_SMOKE_RECORD, &pass("j-1"))
        .is_err());
}

#[test]
fn promotion_needs_a_pass_for_that_exact_beta() {
    let rig = rig("release-promote-beta");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    record(&rig, "2.1.0", "pass", "beta", None);
    let other = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello", "beta": 2}),
    )
    .unwrap_err();
    assert_eq!(reason(&other), Some("no_smoke_record"));
    let no_beta = call(
        &rig,
        ops::RELEASE_PROMOTE,
        json!({"version": "2.1.0", "project": "octo/hello"}),
    )
    .unwrap_err();
    assert_eq!(reason(&no_beta), Some("bad_value"));
    assert!(rig.runner.promoted.lock().unwrap().is_empty());
}

#[test]
fn a_landing_survives_a_restart_and_is_offered_once() {
    let rig = rig("release-restart");
    call(&rig, ops::RELEASE_SWITCH_ON, json!({})).unwrap();
    rig.ops.landed("Octo/Hello", &[3], "0123456789abcdef");
    let again = make(
        rig._tmp.path("data"),
        rig.runner.clone(),
        rig.cards.clone(),
        rig.smoker.clone(),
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

#[test]
fn a_refused_release_press_says_why() {
    let tmp = TempDir::new("release-refused");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let item = Item {
        id: "release-refused".to_string(),
        actions: vec![notchling_engine::inbox::Action {
            id: ActionId::Continue,
            label: "Cut".to_string(),
            primary: true,
        }],
        ..Default::default()
    };
    crate::release_ops::InboxCards::new(inbox.clone()).offer(item, Arc::new(|| false));
    let press = |by: &str| {
        let out = inbox.decide("release-refused", ActionId::Continue, by);
        assert!(!out.unwrap().answered);
        let card = inbox.own_item("release-refused").unwrap();
        card.note.unwrap_or_default()
    };
    assert_eq!(press("phone"), notchling_locale::inbox::refused_mac_only());
    assert_eq!(press("mac"), notchling_locale::inbox::refused_release());
}
