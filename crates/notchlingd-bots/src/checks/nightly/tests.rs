use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::inbox::{ActionId, State};
use notchling_engine::providers::http::FakeHttp;
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use notchling_work::checks::nightly::Finding;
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
    pub ops: Arc<ChecksOps>,
    inbox: Arc<InboxOps>,
    fleet: Arc<Fake>,
    http: Arc<FakeHttp>,
    now: Arc<std::sync::atomic::AtomicI64>,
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
    let now = Arc::new(std::sync::atomic::AtomicI64::new(2 * HOUR));
    let tick = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || tick.load(Ordering::SeqCst));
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
        now,
    }
}

impl Rig {
    fn at(&self, mac: i64, local: i64) {
        self.now.store(mac, Ordering::SeqCst);
        *self.fleet.conditions.lock().unwrap() =
            Some(json!({"localMs":local,"os":"linux","idle":true,"onPower":true}));
    }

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
fn an_approval_a_night_used_is_the_newest_again() {
    let r = rig();
    r.approve();
    let approvals = r.ops.sets.approvals_ref().unwrap();
    let used = approvals.all()[0].clone();
    let mut other = used.clone();
    other.hash = "other".to_string();
    approvals.put(other).unwrap();
    r.ops.schedule(&r.root, false).unwrap();
    assert_eq!(approvals.all()[0], used);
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
    let backoff = backoff_ms(Window::default());
    assert_eq!(backoff, 75 * 60_000);
    let mut at = HOUR;
    for _ in 0..MAX_ATTEMPTS {
        r.at(at, at);
        assert_eq!(r.ops.schedule(&r.root, false).unwrap()["refused"], 1);
        r.at(at + backoff - 1, at + backoff - 1);
        assert_eq!(
            reason(r.ops.schedule(&r.root, false)),
            "no_eligible_machine"
        );
        at += backoff;
    }
    r.at(at, at);
    assert!(at < 6 * HOUR);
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
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        "no_eligible_machine"
    );
    let later = 2 * HOUR + backoff_ms(Window::default());
    r.at(later, later);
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
fn a_run_now_press_that_is_refused_says_why() {
    let r = rig();
    r.approve();
    let args = json!({"path":r.root});
    let pending = r.ops.nightly_run(&caller(Tier::Agent), &args).unwrap();
    r.ops.nightly_run(&caller(Tier::App), &args).unwrap();
    let card = pending["card"].as_str().unwrap();
    let out = r.inbox.decide(card, ActionId::Choice1, "mac").unwrap();
    assert!(!out.answered);
    assert_eq!(
        r.inbox.own_item(card).unwrap().note.as_deref(),
        Some(notchling_locale::inbox::refused_run_recent())
    );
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

fn wait_for(what: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if what() {
            return true;
        }
        std::thread::yield_now();
    }
    what()
}

#[test]
fn a_run_finishing_after_nine_gets_a_second_digest_the_same_day_once() {
    let r = rig();
    r.approve();
    r.ops.schedule(&r.root, false).unwrap();
    r.ops.gather(r.fleet.as_ref());
    r.ops.morning(6 * HOUR, 6 * HOUR);
    let first = r.inbox.items();
    assert_eq!(first.len(), 1);
    let store = r.ops.nightly.store().unwrap();
    let mut late = store
        .since(
            r.root.to_str().unwrap(),
            notchling_engine::organizations::PERSONAL_ID,
            0,
        )
        .unwrap()[0]
        .clone();
    late.job = "late".into();
    late.finished_ms = None;
    late.state = "running".into();
    assert!(store.reserve(&late).unwrap());
    r.ops.morning(9 * HOUR + 1, 9 * HOUR + 1);
    assert_eq!(r.inbox.items().len(), 1);
    late.state = "fail".into();
    late.finished_ms = Some(10 * HOUR);
    store.finish(&late).unwrap();
    for at in [10 * HOUR, 11 * HOUR] {
        r.ops.morning(at, at);
        let items = r.inbox.items();
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|i| i.id == first[0].id));
        assert!(items.iter().any(|i| i.id.ends_with(":late")));
    }
}

#[test]
fn a_failed_mark_is_shown_and_the_next_morning_pass_updates_the_same_card() {
    let r = rig();
    r.approve();
    r.ops.schedule(&r.root, false).unwrap();
    r.ops.gather(r.fleet.as_ref());
    let store = r.ops.nightly.store().unwrap();
    let db = notchling_engine::store::open(&store.data).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_mark BEFORE UPDATE OF digest_day ON checks_runs BEGIN SELECT RAISE(ABORT,'locked'); END;",
    )
    .unwrap();
    let args = json!({"path":r.root});
    for at in [6 * HOUR, 7 * HOUR] {
        r.ops.morning(at, at);
        assert_eq!(r.inbox.items().len(), 1);
        assert!(r.ops.nightly_status(&args).unwrap()["digestError"]
            .as_str()
            .is_some_and(|e| e.contains("locked")));
    }
    db.execute_batch("DROP TRIGGER no_mark;").unwrap();
    r.ops.morning(8 * HOUR, 8 * HOUR);
    assert!(r.ops.nightly_status(&args).unwrap()["digestError"].is_null());
    r.ops.morning(10 * HOUR, 10 * HOUR);
    assert_eq!(r.inbox.items().len(), 1);
}

#[test]
fn run_now_with_no_eligible_machine_keeps_the_card_open_and_says_so() {
    let r = rig();
    r.approve();
    let args = json!({"path":r.root});
    let pending = r.ops.nightly_run(&caller(Tier::Agent), &args).unwrap();
    let card = pending["card"].as_str().unwrap().to_owned();
    *r.fleet.conditions.lock().unwrap() =
        Some(json!({"localMs":12*HOUR,"os":"linux","idle":false,"onPower":true}));
    r.inbox
        .note_item(&card, notchling_locale::inbox::refused_run_recent());
    let _ = r.inbox.decide(&card, ActionId::Choice1, "mac");
    assert!(r.fleet.sent.lock().unwrap().is_empty());
    let none = notchling_locale::inbox::nightly_run_none();
    assert!(wait_for(|| r.inbox.items().iter().any(|i| i.id == card
        && i.state == State::Open
        && i.detail == none)));
    assert_eq!(r.inbox.own_item(&card).unwrap().note, None);
    r.at(12 * HOUR, 12 * HOUR);
    r.inbox.decide(&card, ActionId::Choice1, "mac").unwrap();
    assert_eq!(r.fleet.sent.lock().unwrap().len(), 1);
}

#[test]
fn the_cooldown_counts_only_runs_that_started() {
    let r = rig();
    answer(&r.http);
    r.approve();
    let args = json!({"path":r.root});
    r.fleet.refuse.store(true, Ordering::SeqCst);
    assert_eq!(
        r.ops.nightly_run(&caller(Tier::App), &args).unwrap()["refused"],
        1
    );
    r.fleet.refuse.store(false, Ordering::SeqCst);
    r.ops.nightly_run(&caller(Tier::App), &args).unwrap();
    assert_eq!(r.fleet.sent.lock().unwrap().len(), 1);
    assert!(reason(r.ops.nightly_run(&caller(Tier::App), &args)).contains("cooldown"));
}

#[test]
fn a_decided_window_card_does_not_block_a_new_request() {
    let r = rig();
    let args = json!({"path":r.root,"start":"22:30","end":"05:00"});
    let one = r.ops.nightly_window(&caller(Tier::Agent), &args).unwrap();
    r.inbox
        .decide(one["card"].as_str().unwrap(), ActionId::Choice2, "mac")
        .unwrap();
    let two = r.ops.nightly_window(&caller(Tier::Agent), &args).unwrap();
    assert_ne!(two["card"], one["card"]);
    let open: Vec<_> = r
        .inbox
        .items()
        .into_iter()
        .filter(|i| i.state == State::Open)
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(json!(open[0].id), two["card"]);
}

#[test]
fn the_attempt_cap_counts_every_row_of_the_night_not_only_the_latest() {
    let r = rig();
    r.approve();
    r.fleet.refuse.store(true, Ordering::SeqCst);
    r.at(HOUR, HOUR);
    assert_eq!(r.ops.schedule(&r.root, false).unwrap()["refused"], 1);
    let store = r.ops.nightly.store().unwrap();
    let path = r.root.to_str().unwrap();
    let org = notchling_engine::organizations::PERSONAL_ID;
    let first = store.since(path, org, 0).unwrap()[0].clone();
    for n in 1..MAX_ATTEMPTS {
        let mut row = first.clone();
        row.job = format!("attempt-{n}");
        assert!(store.reserve(&row).unwrap());
    }
    for n in 0..130 {
        let mut row = first.clone();
        row.job = format!("manual-{n}");
        row.manual = true;
        row.started_ms = HOUR + 1 + n;
        assert!(store.reserve(&row).unwrap());
    }
    assert!(!store
        .recent(path, org)
        .unwrap()
        .iter()
        .any(|run| !run.manual));
    r.at(5 * HOUR, 5 * HOUR);
    assert_eq!(
        reason(r.ops.schedule(&r.root, false)),
        "no_eligible_machine"
    );
    assert_eq!(r.fleet.keys.lock().unwrap().len(), 1);
}
