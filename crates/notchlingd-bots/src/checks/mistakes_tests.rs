use crate::acting_ops_tests::FakeRoom;
use crate::bots_first_asks::tests::{set_up, taken_meanwhile, Waiting};
use crate::checks_mistakes::card_id;
use crate::checks_mistakes_build::{build_of, Picker};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::RealDelegate;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::{to_json, Outcome};
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use notchling_work::checks::ledger::{DAY_MS, DECLINE_DAYS};
use notchling_work::checks::runner::{RunResult, StepResult, Verdict};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const T0: i64 = 1_800_000_000_000;

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nl-checks-mistakes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    std::fs::create_dir_all(dir.join("inbox")).ok();
    std::fs::create_dir_all(dir.join("project").join(".git")).ok();
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

struct Rig {
    pub dir: PathBuf,
    checks: Arc<ChecksOps>,
    inbox: Arc<InboxOps>,
    now: Arc<AtomicI64>,
}

impl Rig {
    fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    fn call(&self, op: &str, args: Value) -> Value {
        self.checks.call(&agent(), op, &args).unwrap()
    }

    fn record(&self, session: &str) -> Value {
        self.now.fetch_add(1, Ordering::SeqCst);
        self.call(
            ops::CHECKS_MISTAKES_RECORD,
            json!({"path": self.project(), "source": "ci", "tool": "clippy", "code": "needless_borrow", "session": session}),
        )
    }
}

fn rig(name: &str) -> Rig {
    let dir = temp(name);
    let now = Arc::new(AtomicI64::new(T0));
    let n = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || n.load(Ordering::SeqCst));
    let checks = ChecksOps::with_data(clock.clone(), Some(&dir.join("data")), None);
    checks.offers.set_temp_roots(Vec::new());
    let inbox = InboxOps::with_clock(dir.join("inbox"), Arc::new(FakeRoom::default()), clock);
    checks.link_inbox(inbox.clone());
    Rig {
        dir,
        checks,
        inbox,
        now,
    }
}

fn open_card(rig: &Rig, id: &str) -> bool {
    rig.inbox
        .items()
        .iter()
        .any(|i| i.id == id && i.state == State::Open)
}

#[test]
fn ops_have_their_tiers() {
    let r = rig("tiers");
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_PROPOSE),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_RECORD),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_ANSWER),
        Some(OpSpec::APP)
    );
}

#[test]
fn the_third_hit_in_two_sessions_raises_one_card() {
    let r = rig("raise");
    assert_eq!(r.record("a")["card"], Value::Null);
    assert_eq!(r.record("a")["card"], Value::Null);
    let third = r.record("b");
    let id = card_id(&r.project(), "clippy:needless_borrow");
    assert_eq!(third["card"], json!(id));
    assert!(open_card(&r, &id));
    assert_eq!(r.record("c")["card"], Value::Null);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(list["mistakes"][0]["state"], "proposed");
    assert_eq!(list["mistakes"][0]["count"], 4);
    assert_eq!(list["mistakes"][0]["card"], json!(id));
}

#[test]
fn not_now_on_the_card_waits_thirty_days() {
    let r = rig("notnow");
    r.record("a");
    r.record("b");
    r.record("a");
    let id = card_id(&r.project(), "clippy:needless_borrow");
    r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["state"], "declined");
    r.now.store(T0 + DECLINE_DAYS * DAY_MS, Ordering::SeqCst);
    r.record("a");
    assert_eq!(r.record("b")["card"], Value::Null);
    r.now
        .store(T0 + DECLINE_DAYS * DAY_MS + 2, Ordering::SeqCst);
    assert_eq!(r.record("a")["card"], json!(id));
}

#[test]
fn write_it_saves_the_brief() {
    let r = rig("write");
    r.record("a");
    let reply = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_MISTAKES_ANSWER,
            &json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"}),
        )
        .unwrap();
    assert_eq!(reply["mistake"]["state"], "accepted");
    let path = reply["brief"].as_str().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("clippy:needless_borrow"));
    assert!(text.contains("-D clippy::needless_borrow"));
}

struct FakeDelegate {
    seen: std::sync::Mutex<Vec<Vec<String>>>,
    code: i32,
}

impl crate::cluster_dispatch_delegate::DelegateRunner for FakeDelegate {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.seen.lock().unwrap().push(args.to_vec());
        (self.code, String::new(), "it broke\n".to_string())
    }
}

#[derive(Default)]
struct FakeWorktrees {
    added: std::sync::Mutex<Vec<(PathBuf, String, PathBuf)>>,
    bases: std::sync::Mutex<Vec<String>>,
}

impl crate::checks_mistakes_build::Worktrees for FakeWorktrees {
    fn add(
        &self,
        project: &std::path::Path,
        branch: &str,
        folder: &std::path::Path,
        base: &str,
    ) -> Result<(), crate::checks_mistakes_build::AddError> {
        std::fs::create_dir_all(folder).unwrap();
        self.bases.lock().unwrap().push(base.to_string());
        self.added.lock().unwrap().push((
            project.to_path_buf(),
            branch.to_string(),
            folder.to_path_buf(),
        ));
        Ok(())
    }

    fn head(&self, _folder: &std::path::Path) -> Option<String> {
        Some(HEAD.to_string())
    }
}

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

struct FakePool;

impl crate::checks_mistakes_build::Picker for FakePool {
    fn picks(&self, role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        assert_eq!(role, "code");
        [
            ("antigravity-x", "m0", "high"),
            ("agy", "gemini-4-carbon", "high"),
            ("codex", "gpt-6.2-sol", "high"),
            ("claude", "opus", ""),
        ]
        .iter()
        .map(|(t, m, e)| (t.to_string(), m.to_string(), e.to_string()))
        .collect()
    }

    fn first_ask(&self, _role: &str) -> Vec<String> {
        ["--waiting-since", "1800000000"].map(String::from).to_vec()
    }
}

fn builders(r: &Rig, code: i32) -> (Arc<FakeDelegate>, Arc<FakeWorktrees>) {
    builders_of(r, code, Arc::new(FakePool))
}

fn builders_of(
    r: &Rig,
    code: i32,
    pool: Arc<dyn Picker>,
) -> (Arc<FakeDelegate>, Arc<FakeWorktrees>) {
    let delegate = Arc::new(FakeDelegate {
        seen: std::sync::Mutex::new(Vec::new()),
        code,
    });
    std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
    let trees = Arc::new(FakeWorktrees::default());
    r.checks.link_builder(delegate.clone(), trees.clone(), pool);
    (delegate, trees)
}

fn wait(r: &Rig) {
    if let Some(launcher) = &r.checks.mistakes.launcher {
        assert!(launcher.wait(std::time::Duration::from_secs(20)));
    }
}

#[test]
fn write_it_on_the_card_starts_a_builder_in_a_new_worktree() {
    let r = rig("builder");
    let (delegate, trees) = builders(&r, 0);
    r.record("a");
    r.record("b");
    r.record("a");
    let id = card_id(&r.project(), "clippy:needless_borrow");
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    wait(&r);
    let added = trees.added.lock().unwrap().clone();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].0, r.dir.join("project"));
    assert!(added[0]
        .1
        .starts_with("agent/check-clippy-needless-borrow-"));
    let seen = delegate.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let words: Vec<&str> = seen[0].iter().map(String::as_str).collect();
    assert_eq!(
        &words[..8],
        &[
            "agy",
            "--model",
            "gemini-4-carbon",
            "--effort",
            "high",
            "--write",
            "--folder",
            &added[0].2.display().to_string()
        ]
    );
    assert!(
        seen[0].ends_with(&crate::checks_mistakes_build::Picker::first_ask(
            &FakePool, "code"
        ))
    );
    let at = seen[0].iter().position(|a| a == "--prompt-file").unwrap();
    let brief = &seen[0][at + 1];
    assert!(std::fs::read_to_string(brief)
        .unwrap()
        .contains("clippy:needless_borrow"));
    let one = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    let builder = &one["mistakes"][0]["builder"];
    assert_eq!(one["mistakes"][0]["state"], "accepted");
    assert_eq!(builder["state"], "done");
    assert_eq!(builder["code"], 0);
    assert_eq!(builder["branch"], json!(added[0].1));
    assert_eq!(builder["tool"], "agy");
    assert_eq!(builder["model"], "gemini-4-carbon");
    assert_eq!(builder["head"], HEAD);
}

#[test]
fn a_builders_wait_ends_when_its_run_starts_and_not_when_it_is_refused() {
    let r = rig("builder-waits");
    let pool = Arc::new(Waiting::default());
    builders_of(&r, 0, pool.clone());
    for job in ["a", "b", "a"] {
        r.record(job);
    }
    let rule = "clippy:needless_borrow";
    let id = card_id(&r.project(), rule);
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    wait(&r);
    assert_eq!(*pool.told.lock().unwrap(), [true]);
    assert!(!pool.still(&build_of(&r.project(), rule), "code"));

    let r = rig("builder-refused");
    let own = r.dir.join("own");
    let real = RealDelegate::with_deps(own.join("records"), own.clone(), set_up(&own, true));
    let (runner, trees) = (
        real.with_account(taken_meanwhile().0),
        FakeWorktrees::default(),
    );
    let pool = Arc::new(Waiting::default());
    r.checks
        .link_builder(Arc::new(runner), Arc::new(trees), pool.clone());
    r.record("a");
    let write =
        json!({"path": r.project(), "fingerprint": rule, "answer": "write", "tool": "claude"});
    r.call(ops::CHECKS_MISTAKES_ANSWER, write);
    wait(&r);
    let one = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(one["mistakes"][0]["builder"]["error"], "No room.");
    assert!(pool.still(&build_of(&r.project(), rule), "code"));
}

struct Says(String, String);

impl crate::cluster_dispatch_delegate::DelegateRunner for Says {
    fn run(&self, _: &[String]) -> (i32, String, String) {
        (1, self.0.clone(), self.1.clone())
    }
}

#[test]
fn a_failed_builder_says_why_from_json_and_from_plain_text() {
    let mut failed = Outcome::new(Tool::Agy);
    failed.error = Some("Signed out halfway.".into());
    let json = to_json(&failed);
    failed.error = None;
    failed.timed_out = true;
    for (at, out, err, why) in [
        ("json", &json, "", "Signed out halfway."),
        ("both", &json, "Still working.\n", "Signed out halfway."),
        ("late", &to_json(&failed), "Out of time.\n", "Out of time."),
        ("plain", &String::new(), "It broke.\n", "It broke."),
    ] {
        let r = rig(&format!("builder-says-{at}"));
        std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
        let (says, trees) = (Says(out.clone(), err.into()), FakeWorktrees::default());
        r.checks
            .link_builder(Arc::new(says), Arc::new(trees), Arc::new(FakePool));
        r.record("a");
        let rule = "clippy:needless_borrow";
        let write = json!({"path": r.project(), "fingerprint": rule, "answer": "write"});
        r.call(ops::CHECKS_MISTAKES_ANSWER, write);
        wait(&r);
        let one = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
        assert_eq!(one["mistakes"][0]["builder"]["error"], why, "{at}");
    }
}

#[test]
fn a_failed_builder_is_recorded_with_its_tool() {
    let r = rig("builder-fail");
    let (delegate, _) = builders(&r, 3);
    r.record("a");
    let reply = r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write", "tool": "claude"}),
    );
    assert_eq!(reply["mistake"]["builder"]["tool"], "claude");
    assert_eq!(reply["mistake"]["builder"]["model"], "opus");
    wait(&r);
    let seen = delegate.seen.lock().unwrap()[0].clone();
    assert_eq!(
        &seen[..5],
        &["claude", "--model", "opus", "--account", "auto"]
    );
    let one = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(one["mistakes"][0]["builder"]["state"], "failed");
    assert_eq!(one["mistakes"][0]["builder"]["error"], "it broke");
    let bad = r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write", "tool": "bash"}),
    );
    assert_eq!(bad["mistake"]["builder"]["state"], "failed");
}

#[test]
fn a_pool_without_the_narrowed_tool_fails_the_builder() {
    use crate::checks_mistakes_build::pick_of;
    let picks = vec![("agy".to_string(), "g".to_string(), "high".to_string())];
    assert_eq!(pick_of(&picks, None).unwrap().0, "agy");
    assert!(pick_of(&picks, Some("codex"))
        .unwrap_err()
        .contains("no codex pick"));
    assert!(pick_of(&[], None).is_err());
    assert!(pick_of(&picks, Some("bash")).is_err());
}

#[test]
fn a_landed_builder_head_marks_the_row_ruled() {
    let r = rig("landed");
    let git = r.dir.join("project").join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(
        git.join("config"),
        "[remote \"origin\"]\n\turl = https://github.com/me/app.git\n",
    )
    .unwrap();
    builders(&r, 0);
    r.record("a");
    r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"}),
    );
    wait(&r);
    let data = r.dir.join("data");
    let other = crate::checks_mistakes::note_landed(&data, "me/other", &[(9, HEAD.to_string())]);
    assert!(other.is_empty());
    let none = crate::checks_mistakes::note_landed(&data, "me/app", &[(8, "fedcba9".to_string())]);
    assert!(none.is_empty());
    let ruled = crate::checks_mistakes::note_landed(
        &data,
        "me/app",
        &[(8, "fedcba9".to_string()), (12, HEAD.to_string())],
    );
    assert_eq!(ruled.len(), 1);
    let one = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(one["mistakes"][0]["state"], "ruled");
    assert_eq!(one["mistakes"][0]["rule"], "pr-12");
    assert_eq!(one["mistakes"][0]["builder"]["pull"], 12);
    let again = crate::checks_mistakes::note_landed(&data, "me/app", &[(12, HEAD.to_string())]);
    assert!(again.is_empty());
}

#[test]
fn propose_raises_below_the_threshold_and_bad_args_are_refused() {
    let r = rig("propose");
    r.record("a");
    let reply = r.call(
        ops::CHECKS_MISTAKES_PROPOSE,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow"}),
    );
    assert_eq!(reply["mistake"]["state"], "proposed");
    assert!(reply["card"].is_string());
    let bad = r.checks.call(
        &agent(),
        ops::CHECKS_MISTAKES_RECORD,
        &json!({"path": r.project(), "source": "nope", "tool": "x", "code": "y"}),
    );
    assert!(bad.is_err());
    let none = r.checks.call(
        &agent(),
        ops::CHECKS_MISTAKES_RECORD,
        &json!({"path": r.project()}),
    );
    assert!(none.is_err());
}

#[test]
fn a_failed_gate_run_feeds_the_ledger() {
    let r = rig("gate");
    let result = RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Fail,
        ms: 1,
        sandboxed: true,
        network: false,
        steps: vec![StepResult {
            id: "unit".to_string(),
            layer: None,
            verdict: Verdict::Fail,
            exit: Some(101),
            ms: 1,
            output: "test parse::tests::bom ... FAILED\n".to_string(),
            output_cut: false,
        }],
    };
    r.checks.feed_gate(&r.project(), "s1", &result);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(
        list["mistakes"][0]["fingerprint"],
        "cargo-test:parse::tests::bom"
    );
    assert_eq!(list["mistakes"][0]["source"], json!(["gate"]));
    let one = r.call(
        ops::CHECKS_MISTAKES_LIST,
        json!({"path": r.project(), "fingerprint": "cargo-test:parse::tests::bom"}),
    );
    assert!(one["mistakes"][0]["brief"]
        .as_str()
        .unwrap()
        .contains("bom"));
}

#[test]
fn train_ejections_raise_the_card_on_the_next_sweep() {
    let r = rig("train");
    let data = r.dir.join("data");
    std::fs::write(
        r.dir.join("project").join(".git").join("config"),
        "[remote \"origin\"]\n\turl = git@github.com:me/app.git\n",
    )
    .unwrap();
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &data,
            "me/app",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["state"], "seen");
    let id = card_id("me/app", "ci:rust-clippy failed");
    assert!(!open_card(&r, &id));
    r.record("x");
    assert!(open_card(&r, &id));
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    let row = list["mistakes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["repo"] == "me/app")
        .unwrap()
        .clone();
    assert_eq!(row["state"], "proposed");
}

#[test]
fn ci_rows_show_under_the_local_project_of_their_repo() {
    let r = rig("repo");
    let git = r.dir.join("project").join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(
        git.join("config"),
        "[remote \"origin\"]\n\turl = git@github.com:me/app.git\n",
    )
    .unwrap();
    let (_, trees) = builders(&r, 0);
    let data = r.dir.join("data");
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &data,
            "me/app",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(list["mistakes"][0]["project"], json!(r.project()));
    assert_eq!(list["mistakes"][0]["repo"], "me/app");
    let reply = r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": "ci:rust-clippy failed", "answer": "write"}),
    );
    assert_eq!(reply["mistake"]["state"], "accepted");
    wait(&r);
    assert_eq!(trees.added.lock().unwrap()[0].0, r.dir.join("project"));
    let all = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(all["mistakes"][0]["project"], "me/app");
    r.call(ops::CHECKS_SCAN, json!({"path": r.project()}));
    let all = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(all["mistakes"][0]["project"], json!(r.project()));
}

#[test]
fn guard_denials_feed_the_ledger_of_their_project() {
    use notchling_engine::guard::spool::Logged;
    let r = rig("guard");
    std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
    let sub = r.dir.join("project").join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let row = |session: &str, action: &str| Logged {
        ts: 1_800_000_000.0,
        session: session.to_string(),
        agent: "claude".to_string(),
        tool: "Bash".to_string(),
        rule: "no-force-push".to_string(),
        action: action.to_string(),
    };
    let cwd = sub.display().to_string();
    let cwd_of = |session: &str| (session != "gone").then(|| cwd.clone());
    crate::checks_mistakes::note_guard(
        &r.dir.join("data"),
        &[
            row("s1", "block"),
            row("s2", "block"),
            row("s3", "warn"),
            row("gone", "block"),
        ],
        &cwd_of,
    );
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    let rows = list["mistakes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0]["fingerprint"]
        .as_str()
        .unwrap()
        .starts_with("guard:"));
    assert_eq!(rows[0]["total"], 2);
}

#[test]
fn review_findings_feed_the_ledger() {
    use notchling_work::bots::review::{Finding, Findings, Severity, Verdict};
    let r = rig("review");
    let data = r.dir.join("data");
    let finding = |file: &str| Finding {
        file: file.to_string(),
        line: 7,
        claim: "unwrap on input".to_string(),
        evidence: "x".to_string(),
        severity: Severity::High,
    };
    let found = Findings {
        verdict: Verdict::Changes,
        findings: vec![finding("src/a.rs"), finding("src/b.rs")],
    };
    let empty = Findings {
        verdict: Verdict::Merge,
        findings: vec![],
    };
    let project = r.project();
    let at = 1_800_000_000_000;
    crate::checks_mistakes::note_review(&data, &project, "sha1", "run1", at, &found);
    crate::checks_mistakes::note_review(&data, &project, "sha2", "", at, &empty);
    crate::checks_mistakes::note_review(&data, "", "sha3", "", at, &found);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": project}));
    let rows = list["mistakes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let print = rows[0]["fingerprint"].as_str().unwrap();
    assert!(print.starts_with("review:high:"));
    assert_eq!(rows[0]["total"], 2);
    assert_eq!(rows[0]["examples"][0]["run"], "run1");
}

struct SlowDelegate {
    go: std::sync::Mutex<bool>,
    seen: std::sync::Mutex<Vec<Vec<String>>>,
}

impl crate::cluster_dispatch_delegate::DelegateRunner for SlowDelegate {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.seen.lock().unwrap().push(args.to_vec());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !*self.go.lock().unwrap() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        (1, String::new(), "first run\n".to_string())
    }
}

struct SlowPool;

impl crate::checks_mistakes_build::Picker for SlowPool {
    fn picks(&self, role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        std::thread::sleep(std::time::Duration::from_millis(50));
        FakePool.picks(role)
    }
}

#[test]
fn two_write_its_racing_start_one_builder() {
    let r = Arc::new(rig("race"));
    std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
    let slow = Arc::new(SlowDelegate {
        go: std::sync::Mutex::new(false),
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let trees = Arc::new(FakeWorktrees::default());
    r.checks
        .link_builder(slow.clone(), trees.clone(), Arc::new(SlowPool));
    r.record("a");
    let gate = Arc::new(std::sync::Barrier::new(2));
    let racers: Vec<_> = (0..2)
        .map(|_| {
            let (r, gate) = (r.clone(), gate.clone());
            std::thread::spawn(move || {
                let write = json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"});
                gate.wait();
                r.checks
                    .call(&agent(), ops::CHECKS_MISTAKES_ANSWER, &write)
                    .is_ok()
            })
        })
        .collect();
    let won: Vec<bool> = racers.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(won.iter().filter(|w| **w).count(), 1, "{won:?}");
    assert_eq!(trees.added.lock().unwrap().len(), 1);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["builder"]["state"], "running");
    *slow.go.lock().unwrap() = true;
    wait(&r);
}

#[test]
fn write_it_is_refused_while_running_and_a_retry_takes_a_new_branch() {
    let r = rig("retry");
    std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
    let slow = Arc::new(SlowDelegate {
        go: std::sync::Mutex::new(false),
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let trees = Arc::new(FakeWorktrees::default());
    r.checks
        .link_builder(slow.clone(), trees.clone(), Arc::new(FakePool));
    r.record("a");
    let write =
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"});
    let first = r.call(ops::CHECKS_MISTAKES_ANSWER, write.clone());
    assert_eq!(first["mistake"]["builder"]["state"], "running");
    assert!(r
        .checks
        .call(&agent(), ops::CHECKS_MISTAKES_ANSWER, &write)
        .is_err());
    *slow.go.lock().unwrap() = true;
    wait(&r);
    let failed = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(failed["mistakes"][0]["builder"]["state"], "failed");
    r.now.fetch_add(5_000, Ordering::SeqCst);
    let again = r.call(ops::CHECKS_MISTAKES_ANSWER, write);
    let branches: Vec<String> = trees
        .added
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.1.clone())
        .collect();
    assert_eq!(branches.len(), 2);
    assert_ne!(branches[0], branches[1]);
    assert_eq!(again["mistake"]["builder"]["branch"], json!(branches[1]));
    wait(&r);
    let never =
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "never"});
    r.call(ops::CHECKS_MISTAKES_ANSWER, never);
    let back =
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"});
    assert!(r
        .checks
        .call(&agent(), ops::CHECKS_MISTAKES_ANSWER, &back)
        .is_err());
}

#[test]
fn the_worktree_is_cut_from_the_default_branch_with_a_deadline() {
    let r = rig("base");
    let (delegate, trees) = builders(&r, 0);
    r.record("a");
    r.call(
        ops::CHECKS_MISTAKES_ANSWER,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"}),
    );
    wait(&r);
    assert_eq!(
        trees.bases.lock().unwrap().clone(),
        vec!["origin/HEAD".to_string()]
    );
    let args = delegate.seen.lock().unwrap()[0].clone();
    let at = args.iter().position(|a| a == "--timeout").unwrap();
    assert_eq!(
        args[at + 1],
        crate::checks_mistakes_build::BUILD_SECS.to_string()
    );
}

#[test]
fn write_it_without_a_local_clone_is_refused_with_the_reason() {
    let r = rig("noclone");
    let (delegate, trees) = builders(&r, 0);
    let data = r.dir.join("data");
    let elsewhere = r.dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &data,
            "me/gone",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    let err = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_MISTAKES_ANSWER,
            &json!({"path": elsewhere.display().to_string(), "fingerprint": "ci:rust-clippy failed", "answer": "write"}),
        )
        .unwrap_err();
    assert!(err.message.contains("no local clone"), "{}", err.message);
    assert!(trees.added.lock().unwrap().is_empty());
    assert!(delegate.seen.lock().unwrap().is_empty());
}

#[test]
fn a_builder_left_running_by_a_restart_is_marked_failed() {
    let r = rig("restart");
    std::fs::create_dir_all(r.dir.join("project").join(".git")).unwrap();
    r.record("a");
    let ledger = notchling_work::checks::ledger::Ledger::new(&r.dir.join("data"));
    ledger
        .accept(&r.project(), "clippy:needless_borrow")
        .unwrap();
    let builder = notchling_work::checks::ledger::Builder {
        tool: "agy".to_string(),
        branch: "agent/check-x".to_string(),
        folder: "/w".to_string(),
        started_ms: T0,
        state: notchling_work::checks::ledger::BuildState::Running,
        model: None,
        code: None,
        error: None,
        head: None,
        pull: None,
    };
    ledger
        .set_builder(&r.project(), "clippy:needless_borrow", builder)
        .unwrap();
    builders(&r, 0);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["builder"]["state"], "failed");
}

#[test]
fn guard_rows_from_a_worktree_land_on_the_main_project() {
    use notchling_engine::guard::spool::Logged;
    let r = rig("guard-tree");
    let main = r.dir.join("project");
    let gitdir = main.join(".git").join("worktrees").join("w1");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let tree = main.join(".claude").join("worktrees").join("w1");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let back = tree.join(".git").display().to_string();
    std::fs::write(gitdir.join("gitdir"), back).unwrap();
    let row = |session: &str| Logged {
        ts: 1_800_000_000.0,
        session: session.to_string(),
        agent: "claude".to_string(),
        tool: "Bash".to_string(),
        rule: "no-force-push".to_string(),
        action: "block".to_string(),
    };
    let tree_cwd = tree.display().to_string();
    let main_cwd = main.display().to_string();
    let cwd_of = |session: &str| {
        Some(if session == "t" {
            tree_cwd.clone()
        } else {
            main_cwd.clone()
        })
    };
    crate::checks_mistakes::note_guard(&r.dir.join("data"), &[row("t"), row("m")], &cwd_of);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    let rows = list["mistakes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["total"], 2);
    assert_eq!(rows[0]["sessions"], 2);
}

#[path = "mistakes_card_tests.rs"]
mod cards;
