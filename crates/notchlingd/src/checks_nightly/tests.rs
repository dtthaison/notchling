use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::checks::nightly::Finding;
use notchling_engine::inbox::ActionId;
use notchling_engine::providers::http::FakeHttp;
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const NODE: &str = "1111111111111111";
const INPUT: &[u8] = b"test-case-345";
const HOUR: i64 = 3_600_000;
const CONFIG: &str = r#"{"version":1,"sets":{"nightly":{"steps":[{"id":"mutants","run":["cargo","mutants"],"machines":"linux"}]}}}"#;

#[derive(Default)]
struct Fake {
    sent: Mutex<Vec<Task>>,
    other: AtomicBool,
    mismatch: AtomicBool,
    ack: AtomicBool,
    conditions: Mutex<Option<Value>>,
    refuse: AtomicBool,
    keys: Mutex<Vec<String>>,
    reply: Mutex<Option<Value>>,
}

impl remote::Fleet for Fake {
    fn status(&self) -> Value {
        json!({"me":"home","cluster":{"home":"home"},"members":[{"name":"oven","id":NODE,"online":true,"state":"active"}]})
    }
    fn organization(&self, _: &str) -> Option<String> {
        Some(
            if self.other.load(Ordering::SeqCst) {
                "away"
            } else {
                notchling_engine::organizations::PERSONAL_ID
            }
            .into(),
        )
    }
    fn verify(&self, name: &str, node: &str) -> bool {
        name == "oven" && node == NODE && !self.mismatch.load(Ordering::SeqCst)
    }
    fn dispatch(&self, node: &str, key: &str, task: &Task) -> Result<Value, String> {
        assert_eq!(node, NODE);
        self.keys.lock().unwrap().push(key.to_owned());
        if self.refuse.load(Ordering::SeqCst) {
            return Err("down".into());
        }
        self.sent.lock().unwrap().push(task.clone());
        Ok(json!({"job":job_id(key)}))
    }
    fn call(&self, node: &str, args: Value) -> Option<Value> {
        assert_eq!(node, NODE);
        if args["ack"] == true {
            self.ack.store(true, Ordering::SeqCst);
            return Some(json!({}));
        }
        if args["crash"].is_string() {
            return Some(json!({"data":base64(INPUT),"size":INPUT.len()}));
        }
        if let (true, Some(reply)) = (args["job"].is_string(), self.reply.lock().unwrap().clone()) {
            return Some(reply);
        }
        if args["job"].is_string() {
            let hash = self.sent.lock().unwrap()[0].hash.clone();
            return Some(
                json!({"state":"finished","result":{"at":"","hash":hash,"verdict":"fail","ms":22,
                "sandboxed":true,"steps":[{"id":"mutants","ms":22,"verdict":"fail"}]},
                "findings":[Finding::Mutant{file:"src/lib.rs".into(),function:"parse".into()},Finding::Fuzz{target:"parse".into(),hash:sha256_hex(INPUT)}]}),
            );
        }
        Some(
            self.conditions
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(json!({"localMs":2*HOUR,"os":"linux","idle":true,"onPower":true})),
        )
    }
}

fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ops: Arc<ChecksOps>,
    inbox: Arc<InboxOps>,
    fleet: Arc<Fake>,
    http: Arc<FakeHttp>,
}

fn answer(http: &FakeHttp) {
    http.ok(
        200,
        r#"{"full_name":"acme/demo","fork":false,"default_branch":"release"}"#,
    );
    http.ok(
        200,
        &json!({"ref":"refs/heads/release","object":{"type":"commit","sha":"a".repeat(40)}})
            .to_string(),
    );
}

fn rig() -> Rig {
    rig_with(answer)
}

fn rig_with(answers: fn(&FakeHttp)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("project");
    std::fs::create_dir_all(root.join(".notchling")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(
        root.join(".git/config"),
        "[remote \"origin\"]\nurl = https://github.com/acme/demo.git\n",
    )
    .unwrap();
    std::fs::write(root.join(".notchling/checks.json"), CONFIG).unwrap();
    let clock: crate::checks_ops::Clock = Arc::new(|| 2 * HOUR);
    let ops = ChecksOps::build(clock.clone(), Some(&base.join("data")), None, Some(&base));
    let inbox = InboxOps::with_clock(base.join("inbox"), Arc::new(FakeRoom::default()), clock);
    ops.link_inbox(inbox.clone());
    let fleet = Arc::new(Fake::default());
    let http = Arc::new(FakeHttp::new());
    answers(&http);
    assert!(ops
        .nightly
        .runtime
        .set(Runtime {
            fleet: fleet.clone(),
            http: http.clone(),
            enabled: Arc::new(|| true)
        })
        .is_ok());
    Rig {
        _dir: dir,
        root,
        ops,
        inbox,
        fleet,
        http,
    }
}

impl Rig {
    fn approve(&self) {
        let reply = self.ops.config_op(&json!({"path":self.root})).unwrap();
        self.ops
            .approve_op(
                &caller(Tier::App),
                &json!({"path":self.root,"set":SET,"hash":reply["sets"][0]["hash"]}),
            )
            .unwrap();
    }
}

#[test]
fn dispatch_and_receive_without_a_branch_or_crash_in_status_and_digest_once_per_morning() {
    let r = rig();
    let args = json!({"path":r.root});
    assert!(r.ops.schedule(&r.root, false).is_err());
    r.approve();
    assert!(r
        .ops
        .run_op(&json!({"path":r.root,"set":"nightly"}))
        .is_err());
    assert!(r
        .ops
        .nightly_run(
            &caller(Tier::App),
            &json!({"path":r.root,"ref":"refs/pull/22/head"})
        )
        .is_err());
    let response = r.ops.schedule(&r.root, false).unwrap();
    let job = response["jobs"][0].as_str().unwrap();
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(r.http.calls(), 2);
    assert!(r.http.requests()[1].url.ends_with("/git/ref/heads/release"));
    let sent = r.fleet.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].pin.commit, "a".repeat(40));
    assert!(!json!(sent).to_string().contains("release"));
    r.ops.gather(r.fleet.as_ref());
    r.ops.gather(r.fleet.as_ref());
    assert!(r.fleet.ack.load(Ordering::SeqCst));
    let status = r.ops.nightly_status(&args).unwrap();
    assert_eq!(status["runs"][0]["trigger"], "nightly");
    assert_eq!(status["runs"][0]["result"]["steps"][0]["ms"], 22);
    assert_eq!(status["runs"][0]["machine"], "oven");
    assert!(!status.to_string().contains(&base64(INPUT)));
    let store = r.ops.nightly.store().unwrap();
    let hash = sha256_hex(INPUT);
    assert_eq!(
        std::fs::read(
            store
                .data
                .join("checks/runs")
                .join(job)
                .join("crashes")
                .join(&hash)
        )
        .unwrap(),
        INPUT
    );
    let ledger = r.ops.mistakes.ledger.as_ref().unwrap();
    let path = r.root.to_str().unwrap();
    for key in ["mutant:src/lib.rs:parse", &format!("fuzz:parse:{hash}")] {
        assert_eq!(ledger.get(path, key).unwrap().hits.len(), 1);
    }
    r.ops.morning(5 * HOUR, 5 * HOUR);
    assert!(r.inbox.items().is_empty());
    r.ops.morning(6 * HOUR, 6 * HOUR);
    let items = r.inbox.items();
    assert_eq!(items.len(), 1);
    assert!(items[0].detail.contains("acme/demo"));
    assert!(items[0]
        .title
        .contains(notchling_engine::organizations::PERSONAL_NAME));
    assert!(!items[0].detail.contains(&hash));
    assert!(Store::new(&store.data)
        .morning(0, false)
        .unwrap()
        .is_empty());
    r.ops.morning(7 * HOUR, 7 * HOUR);
    assert_eq!(r.inbox.items()[0].created_ms, 6 * HOUR);
}

#[test]
fn window_idle_and_power_rules_on_a_fake_clock() {
    let r = rig();
    r.approve();
    let at = |local: i64, idle: bool, power: bool| {
        *r.fleet.conditions.lock().unwrap() =
            Some(json!({"localMs":local,"os":"linux","idle":idle,"onPower":power}));
    };
    let sent = || r.fleet.sent.lock().unwrap().clone();
    for (local, idle, power, manual) in [
        (12 * HOUR, true, true, false),
        (HOUR - 1, true, true, false),
        (6 * HOUR, true, true, false),
        (2 * HOUR, false, true, false),
        (2 * HOUR, true, false, false),
        (12 * HOUR, false, true, true),
        (12 * HOUR, true, false, true),
    ] {
        at(local, idle, power);
        assert_eq!(
            r.ops.schedule(&r.root, manual).unwrap()["reason"],
            "no_eligible_machine"
        );
    }
    assert_eq!(r.http.calls(), 0);
    at(12 * HOUR, true, true);
    r.ops.schedule(&r.root, true).unwrap();
    assert!(sent()[0].manual);
    answer(&r.http);
    at(HOUR, true, true);
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(sent().len(), 2);
    assert!(!sent()[1].manual);
    at(5 * HOUR, true, true);
    assert_eq!(
        r.ops.schedule(&r.root, false).unwrap()["reason"],
        "no_eligible_machine"
    );
    answer(&r.http);
    at(24 * HOUR + HOUR, true, true);
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(sent().len(), 3);
    assert_eq!(r.http.calls(), 6);
}

#[test]
fn digest_waits_for_pending_runs_until_nine_then_once() {
    let r = rig();
    r.approve();
    r.ops.schedule(&r.root, false).unwrap();
    let store = r.ops.nightly.store().unwrap();
    let mut done = store.pending().unwrap()[0].clone();
    done.job = "older".into();
    assert!(store.reserve(&done).unwrap());
    done.state = "pass".into();
    done.finished_ms = Some(3 * HOUR);
    store.finish(&done).unwrap();
    r.ops.morning(6 * HOUR, 6 * HOUR);
    r.ops.morning(8 * HOUR, 8 * HOUR);
    assert!(r.inbox.items().is_empty());
    for _ in 0..2 {
        assert_eq!(store.morning(0, false).unwrap().len(), 1);
    }
    r.ops.morning(9 * HOUR, 9 * HOUR);
    assert_eq!(r.inbox.items().len(), 1);
    r.ops.morning(10 * HOUR, 10 * HOUR);
    assert_eq!(r.inbox.items().len(), 1);
}

#[test]
fn reject_another_organization_spoofed_node_or_changed_origin() {
    let r = rig();
    r.approve();
    r.fleet.other.store(true, Ordering::SeqCst);
    r.ops.schedule(&r.root, true).unwrap();
    assert_eq!(r.http.calls(), 0);
    r.fleet.other.store(false, Ordering::SeqCst);
    r.fleet.mismatch.store(true, Ordering::SeqCst);
    r.ops.schedule(&r.root, true).unwrap();
    assert!(r.fleet.sent.lock().unwrap().is_empty());
    std::fs::write(
        r.root.join(".git/config"),
        "[remote \"origin\"]\nurl = https://github.com/outsider/demo.git\n",
    )
    .unwrap();
    assert!(r.ops.approved_nightly(&r.root).is_err());
}

#[test]
fn agent_window_needs_the_inbox_answer() {
    let r = rig();
    assert_eq!(
        r.ops.spec(ops::CHECKS_NIGHTLY_STATUS),
        Some(OpSpec::AGENT_READ)
    );
    for op in [ops::CHECKS_NIGHTLY_RUN_NOW, ops::CHECKS_NIGHTLY_WINDOW] {
        assert_eq!(r.ops.spec(op), Some(OpSpec::AGENT_ACTS))
    }
    let args = json!({"path":r.root,"start":"22:30","end":"05:00"});
    let pending = r.ops.nightly_window(&caller(Tier::Agent), &args).unwrap();
    assert_eq!(pending["window"]["start"], "01:00");
    r.inbox
        .decide(pending["card"].as_str().unwrap(), ActionId::Choice1, "mac")
        .unwrap();
    assert_eq!(
        r.ops.nightly_status(&args).unwrap()["window"]["start"],
        "22:30"
    );
}

#[test]
fn remote_metadata_must_not_be_a_fork() {
    let http = FakeHttp::new();
    http.ok(
        200,
        r#"{"full_name":"acme/demo","fork":true,"default_branch":"main"}"#,
    );
    assert_eq!(
        remote::resolve(&http, "acme/demo").err(),
        Some(remote::FORK)
    );
    assert_eq!(http.calls(), 1);
}

fn reason(result: Result<Value, ApiError>) -> String {
    match result {
        Ok(v) => v["reason"].as_str().unwrap_or_default().to_owned(),
        Err(e) => format!("{e:?}"),
    }
}

fn answers_for(times: usize) -> impl Fn(&FakeHttp) {
    move |http| (0..times).for_each(|_| answer(http))
}

#[test]
fn a_failed_attempt_is_retried_the_same_night_up_to_the_cap() {
    let r = rig();
    answers_for(3)(&r.http);
    r.approve();
    r.fleet.refuse.store(true, Ordering::SeqCst);
    for _ in 0..MAX_ATTEMPTS {
        assert_eq!(r.ops.schedule(&r.root, false).unwrap()["refused"], 1);
    }
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        "no_eligible_machine"
    );
    let keys = r.fleet.keys.lock().unwrap().clone();
    assert_eq!(keys.len(), MAX_ATTEMPTS);
    assert_eq!(
        keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
        MAX_ATTEMPTS
    );
}

#[test]
fn only_running_or_a_verdict_counts_as_done_for_the_night() {
    let r = rig();
    answers_for(2)(&r.http);
    r.approve();
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        "no_eligible_machine"
    );
    *r.fleet.reply.lock().unwrap() = Some(json!({"state":"no_sandbox"}));
    r.ops.gather(r.fleet.as_ref());
    assert_eq!(
        r.ops
            .nightly
            .store()
            .unwrap()
            .recent(
                r.root.to_str().unwrap(),
                notchling_engine::organizations::PERSONAL_ID
            )
            .unwrap()[0]
            .state,
        "no_sandbox"
    );
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(r.fleet.sent.lock().unwrap().len(), 2);
    *r.fleet.reply.lock().unwrap() = None;
    r.ops.gather(r.fleet.as_ref());
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        "no_eligible_machine"
    );
    assert_eq!(r.fleet.sent.lock().unwrap().len(), 2);
}

#[test]
fn gather_reads_only_from_the_node_the_machine_still_is() {
    let r = rig();
    r.approve();
    r.ops.schedule(&r.root, false).unwrap();
    let store = r.ops.nightly.store().unwrap();
    r.fleet.mismatch.store(true, Ordering::SeqCst);
    r.ops.gather(r.fleet.as_ref());
    assert_eq!(store.pending().unwrap().len(), 1);
    assert!(!r.fleet.ack.load(Ordering::SeqCst));
    r.fleet.mismatch.store(false, Ordering::SeqCst);
    r.ops.gather(r.fleet.as_ref());
    assert!(store.pending().unwrap().is_empty());
}

#[test]
fn an_agent_run_now_asks_first_and_then_cools_down_with_a_key_without_time() {
    let r = rig();
    r.approve();
    let args = json!({"path":r.root});
    let pending = r.ops.nightly_run(&caller(Tier::Agent), &args).unwrap();
    assert_eq!(pending["pending"], true);
    let again = r.ops.nightly_run(&caller(Tier::Agent), &args).unwrap();
    assert_eq!(again["card"], pending["card"]);
    assert_eq!(r.inbox.items().len(), 1);
    assert!(r.fleet.sent.lock().unwrap().is_empty());
    r.inbox
        .decide(pending["card"].as_str().unwrap(), ActionId::Choice1, "mac")
        .unwrap();
    let sent = r.fleet.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].manual);
    let project = r.ops.approved_nightly(&r.root).unwrap();
    let night = project.window.night(2 * HOUR);
    assert_eq!(
        r.fleet.keys.lock().unwrap()[0],
        job_key(&project, night, NODE, &[0], true, 0)
    );
    for tier in [Tier::Agent, Tier::App] {
        assert!(reason(r.ops.nightly_run(&caller(tier), &args)).contains("cooldown"));
    }
}

#[test]
fn the_window_card_is_one_per_project_organization_and_window() {
    let r = rig();
    let args = json!({"path":r.root,"start":"22:30","end":"05:00"});
    let one = r.ops.nightly_window(&caller(Tier::Agent), &args).unwrap();
    let two = r.ops.nightly_window(&caller(Tier::Agent), &args).unwrap();
    assert_eq!(one["card"], two["card"]);
    assert_eq!(r.inbox.items().len(), 1);
    let other = json!({"path":r.root,"start":"23:00","end":"05:00"});
    let three = r.ops.nightly_window(&caller(Tier::Agent), &other).unwrap();
    assert_ne!(three["card"], one["card"]);
}

#[test]
fn a_private_repo_is_shown_in_status_and_digest_without_asking_github_again() {
    let r = rig_with(|http| http.ok(404, "{}"));
    r.approve();
    assert!(reason(r.ops.schedule(&r.root, false)).contains(remote::PRIVATE));
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        remote::PRIVATE.to_string()
    );
    assert_eq!(r.http.calls(), 1);
    let status = r.ops.nightly_status(&json!({"path":r.root})).unwrap();
    assert_eq!(status["problem"], remote::PRIVATE);
    r.ops.morning(9 * HOUR, 9 * HOUR);
    let items = r.inbox.items();
    assert_eq!(items.len(), 1);
    assert!(items[0].detail.contains("acme/demo"));
    assert!(items[0].detail.contains("Not checked"));
}
