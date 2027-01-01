use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_mistakes_build::AddError;
use crate::checks_ops::ChecksOps;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::CHECKS_APPROVE;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, ErrorCode};
use notchling_work::checks::config::CONFIG_PATH;
use notchling_work::checks::files::{DiskFiles, Files};
use notchling_work::checks::model::ItemState;
use notchling_work::checks::runner::{RunResult, StepResult, Verdict};
use notchling_work::checks::upgrades::{job, JobState, Jobs};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const BASE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const HEAD_SHA: &str = "89abcdef0123456789abcdef0123456789abcdef";

struct Gate {
    state: Mutex<(bool, usize)>,
    changed: Condvar,
}

impl Gate {
    fn open() -> Self {
        Gate {
            state: Mutex::new((true, 0)),
            changed: Condvar::new(),
        }
    }

    fn closed() -> Self {
        Gate {
            state: Mutex::new((false, 0)),
            changed: Condvar::new(),
        }
    }

    fn release(&self) {
        let mut s = self.state.lock().unwrap();
        s.0 = true;
        self.changed.notify_all();
    }

    fn enter(&self) {
        let mut s = self.state.lock().unwrap();
        s.1 += 1;
        self.changed.notify_all();
        let (s, _) = self
            .changed
            .wait_timeout_while(s, Duration::from_secs(15), |st| !st.0)
            .unwrap();
        assert!(s.0, "gate timed out");
    }

    fn wait_entered(&self, count: usize) {
        let (s, _) = self
            .changed
            .wait_timeout_while(self.state.lock().unwrap(), Duration::from_secs(15), |st| {
                st.1 < count
            })
            .unwrap();
        assert!(s.1 >= count, "builder never reached {count} starts");
    }

    fn entered(&self) -> usize {
        self.state.lock().unwrap().1
    }
}

struct FakeBuilder {
    code: i32,
    seen: Mutex<Vec<String>>,
    gate: Gate,
    running_now: AtomicUsize,
    max_running: AtomicUsize,
}

impl FakeBuilder {
    fn new(code: i32, gate: Gate) -> Arc<Self> {
        Arc::new(FakeBuilder {
            code,
            seen: Mutex::new(Vec::new()),
            gate,
            running_now: AtomicUsize::new(0),
            max_running: AtomicUsize::new(0),
        })
    }

    fn jobs(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl crate::cluster_dispatch_delegate::DelegateRunner for FakeBuilder {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let label = args
            .iter()
            .position(|a| a == "--reason")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        let now = self.running_now.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_running.fetch_max(now, Ordering::SeqCst);
        self.seen.lock().unwrap().push(label);
        self.gate.enter();
        self.running_now.fetch_sub(1, Ordering::SeqCst);
        (self.code, String::new(), "done\n".to_string())
    }
}

#[derive(Default)]
struct CopyTrees {
    removed: Mutex<Vec<String>>,
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(&name));
        } else {
            let _ = std::fs::copy(&path, to.join(&name));
        }
    }
}

impl crate::checks_mistakes_build::Worktrees for CopyTrees {
    fn add(
        &self,
        project: &Path,
        _branch: &str,
        folder: &Path,
        _base: &str,
    ) -> Result<(), AddError> {
        copy_tree(project, folder);
        Ok(())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        Some(BASE_SHA.to_string())
    }

    fn clean(&self, _folder: &Path) -> bool {
        true
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        if rev == HEAD_SHA {
            return Some(Box::new(DiskFiles::new(repo)));
        }
        Some(Box::new(DiskFiles::new(repo)))
    }

    fn remove(&self, _project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.removed.lock().unwrap().push(branch.to_string());
        let _ = std::fs::remove_dir_all(folder);
        Ok(())
    }
}

struct Pool;

impl crate::checks_mistakes_build::Picker for Pool {
    fn picks(&self, role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        assert_eq!(role, "code");
        vec![(
            "codex".to_string(),
            "gpt-6.2-sol".to_string(),
            "high".to_string(),
        )]
    }
}

struct Rig {
    _tmp: TempDir,
    project: PathBuf,
    home: PathBuf,
    data: PathBuf,
    inbox_dir: PathBuf,
    clock: Arc<AtomicI64>,
    room: Arc<FakeRoom>,
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    builder: Arc<FakeBuilder>,
    trees: Arc<CopyTrees>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rust_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (".git/HEAD", "ref: refs/heads/main\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"shop-web\"\nversion = \"0.1.0\"\n",
        ),
        ("Cargo.lock", "version = 3\n"),
        ("src/lib.rs", "pub fn a() {}\n"),
    ]
}

fn rig(tag: &str, files: &[(&str, &str)], builder: Arc<FakeBuilder>) -> Rig {
    let tmp = TempDir::new(&format!("setup-parts-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).unwrap();
    for (rel, content) in files {
        let path = project.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let home = tmp.path("home");
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let inbox_dir = tmp.path("inbox");
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let clk = clock.clone();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(inbox_dir.clone(), room.clone());
    let consent = consent(room.clone(), inbox.clone(), Arc::new(MemorySink::new()));
    let checks = ChecksOps::build(
        Arc::new(move || clk.load(Ordering::SeqCst)),
        Some(&data),
        None,
        Some(&home),
    );
    let trees = Arc::new(CopyTrees::default());
    checks.link_gate(crate::checks_gate::GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, _| false),
    });
    checks.link_inbox(inbox);
    checks.link_builder(builder.clone(), trees.clone(), Arc::new(Pool));
    checks.link_setup_runner(Arc::new(|_, set| {
        let result = RunResult {
            set: set.to_string(),
            verdict: Verdict::Pass,
            ms: 5,
            sandboxed: true,
            network: false,
            steps: vec![StepResult {
                id: "ok".to_string(),
                layer: None,
                verdict: Verdict::Pass,
                exit: Some(0),
                ms: 5,
                output: String::new(),
                output_cut: false,
            }],
        };
        Ok(json!({"run": {"result": result}}))
    }));
    let claude_dir = home.join(".claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let settings = claude_dir.join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    checks.link_claude_settings(settings.clone());
    checks.link_install_hook(Arc::new(move || {
        let _ = std::fs::write(
            &settings,
            r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"notchling hook --gate"}]}]}}"#,
        );
        Ok(json!({"applied": true}))
    }));
    checks.offers.set_temp_roots(Vec::new());
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        _tmp: tmp,
        project,
        home,
        data,
        inbox_dir,
        clock,
        room,
        consent,
        checks,
        asks,
        builder,
        trees,
    }
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn request(&self, mut args: Value) -> Result<Value, ApiError> {
        args["path"] = json!(self.path());
        if args.get("consent").is_none() {
            args["consent"] = json!({"reason": "set up"});
        }
        self.asks
            .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
    }

    fn allow_parts(&self, id: &str, parts: Value) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        args["parts"] = parts;
        crate::cited::Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_SETUP_APPLY,
            &args,
            &|_| panic!("the card itself applies"),
        )
    }

    fn wait_builder(&self) {
        let launcher = self.checks.mistakes.launcher.as_ref().unwrap();
        assert!(launcher.wait(Duration::from_secs(15)), "builder timed out");
    }

    fn restarted(&self, builder: Arc<FakeBuilder>) -> Arc<ChecksOps> {
        let clk = self.clock.clone();
        let inbox = InboxOps::new(self.inbox_dir.clone(), self.room.clone());
        let checks = ChecksOps::build(
            Arc::new(move || clk.load(Ordering::SeqCst)),
            Some(&self.data),
            None,
            Some(&self.home),
        );
        checks.link_gate(crate::checks_gate::GateLink {
            acting: Arc::new(|| true),
            peer: Arc::new(|_, _| false),
        });
        checks.link_inbox(inbox);
        checks.link_builder(builder, self.trees.clone(), Arc::new(Pool));
        let _asks = ChecksAsks::new(self.consent.clone(), checks.clone());
        checks
    }
}

fn part_map(parts: &Value) -> BTreeMap<String, Value> {
    parts
        .as_array()
        .expect("parts array")
        .iter()
        .map(|p| (p["id"].as_str().unwrap().to_string(), p.clone()))
        .collect()
}

fn part_state(reply: &Value, id: &str) -> String {
    reply["parts"]
        .as_array()
        .expect("result parts")
        .iter()
        .find(|p| p["id"] == id)
        .and_then(|p| p["state"].as_str())
        .unwrap_or("")
        .to_string()
}

#[test]
fn many_fitting_jobs_tick_checks_and_first_three_small_jobs_up_to_eight() {
    let r = rig("many", &rust_files(), FakeBuilder::new(0, Gate::open()));
    let reply = r.request(json!({"withParts": true})).expect("request");
    let req = &reply["request"];
    assert_eq!(req["kind"], "checks_setup");
    let parts = req["parts"].as_array().expect("parts");
    assert_eq!(parts[0]["id"], "checks");
    assert_eq!(parts[0]["ticked"], true);
    let jobs: Vec<&Value> = parts.iter().skip(1).collect();
    assert_eq!(jobs.len(), 8, "jobs={jobs:?}");
    let ticked: Vec<&str> = jobs
        .iter()
        .filter(|j| j["ticked"] == true)
        .filter_map(|j| j["id"].as_str())
        .collect();
    assert_eq!(ticked.len(), 3, "ticked={ticked:?}");
    for j in &jobs {
        if j["ticked"] == true {
            assert_eq!(j["size"], "S", "{j}");
        }
        assert!(j["hash"].as_str().is_some_and(|h| h.len() == 64), "{j}");
        assert!(j["rev"].as_u64().is_some(), "{j}");
    }
    let expected_s: Vec<String> = jobs
        .iter()
        .filter(|j| j["size"] == "S")
        .take(3)
        .map(|j| j["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        ticked,
        expected_s.iter().map(String::as_str).collect::<Vec<_>>()
    );
}

#[test]
fn no_fitting_jobs_offers_checks_only_and_nothing_when_all_done() {
    let r = rig(
        "none-fit",
        &[
            (".git/HEAD", "ref: refs/heads/main\n"),
            ("README.md", "hello\n"),
            ("AGENTS.md", "agents\n"),
            ("docs/rules.md", "rules\n"),
            (
                ".github/workflows/ci.yml",
                "on: pull_request\njobs:\n  t:\n    timeout-minutes: 5\n    steps:\n      - run: npm ci\n      - run: npm test\n      - run: python3 tools/size.py\n",
            ),
            ("tools/size-baseline.json", "{\"note\": \"may only shrink\"}\n"),
            (
                "tools/size.py",
                "LIST = 'tools/size-baseline.json'\nMAX_LINES = 1000\n",
            ),
            (".notchling/evals/a/eval.json", "{}\n"),
            (
                CONFIG_PATH,
                r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["echo","hi"]}]}}}"#,
            ),
        ],
        FakeBuilder::new(0, Gate::open()),
    );
    let reply = r.request(json!({"withParts": true})).expect("request");
    let parts = reply["request"]["parts"].as_array().expect("parts");
    assert_eq!(parts.len(), 1, "parts={parts:?}");
    assert_eq!(parts[0]["id"], "checks");
    let id = reply["request"]["id"].as_str().unwrap();
    r.allow_parts(id, json!(["checks"])).expect("allow");
    let err = r.request(json!({"withParts": true})).expect_err("all done");
    assert_eq!(
        err.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("already_set_up")
    );
}

#[test]
fn running_asked_and_landed_jobs_are_not_offered() {
    let r = rig(
        "skip-taken",
        &rust_files(),
        FakeBuilder::new(0, Gate::open()),
    );
    let store = Jobs::new(&r.data);
    let now = r.clock.load(Ordering::SeqCst);
    store
        .ask(
            &r.path(),
            job("rust.rustfmt").unwrap(),
            ItemState::Missing,
            now,
        )
        .unwrap();
    store
        .set_card(&r.path(), job("rust.rustfmt").unwrap(), "card-1")
        .unwrap();
    store
        .start_with(
            &r.path(),
            job("rust.clippy-deny").unwrap(),
            ItemState::Missing,
            now,
            |_| false,
            |_| notchling_work::checks::ledger::Builder {
                tool: "codex".to_string(),
                folder: r.path(),
                branch: "agent/checks-clippy".to_string(),
                started_ms: now,
                state: notchling_work::checks::ledger::BuildState::Running,
                model: None,
                code: None,
                error: None,
                head: None,
                pull: None,
            },
        )
        .unwrap();
    let landed_job = job("rust.cargo-deny").unwrap();
    store
        .put(&r.path(), landed_job, |row| {
            row.state = JobState::Landed;
            row.updated_ms = now;
            Ok(())
        })
        .unwrap();
    let reply = r.request(json!({"withParts": true})).expect("request");
    let ids: Vec<String> = reply["request"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect();
    assert!(!ids.contains(&"job:rust.rustfmt".to_string()), "{ids:?}");
    assert!(
        !ids.contains(&"job:rust.clippy-deny".to_string()),
        "{ids:?}"
    );
    assert!(!ids.contains(&"job:rust.cargo-deny".to_string()), "{ids:?}");
}

#[test]
fn only_ticked_parts_run_when_checks_only_or_job_only() {
    let r = rig(
        "checks-only",
        &rust_files(),
        FakeBuilder::new(0, Gate::open()),
    );
    let reply = r.request(json!({"withParts": true})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r.allow_parts(id, json!(["checks"])).expect("allow");
    assert_eq!(part_state(&applied, "checks"), "done");
    assert!(r.project.join(CONFIG_PATH).is_file());
    assert!(r.builder.jobs().is_empty());

    let r2 = rig(
        "job-only",
        &rust_files(),
        FakeBuilder::new(0, Gate::closed()),
    );
    let reply2 = r2.request(json!({"withParts": true})).expect("request");
    let id2 = reply2["request"]["id"].as_str().unwrap();
    let applied2 = r2
        .allow_parts(id2, json!(["job:rust.rustfmt"]))
        .expect("allow");
    assert_eq!(part_state(&applied2, "job:rust.rustfmt"), "started");
    r2.builder.gate.release();
    r2.wait_builder();
    assert!(!r2.project.join(CONFIG_PATH).exists());
    assert!(!r2.checks.gate_settings_of(&r2.path()).unwrap().on);
    assert_eq!(r2.builder.jobs().len(), 1);
}

#[test]
fn one_failing_part_leaves_the_others_done() {
    let r = rig(
        "fail-one",
        &rust_files(),
        FakeBuilder::new(0, Gate::closed()),
    );
    let checks = ChecksOps::build(Arc::new(|| 1_000_000), Some(&r.data), None, Some(&r.home));
    let inbox = InboxOps::new(r.inbox_dir.clone(), r.room.clone());
    checks.link_gate(crate::checks_gate::GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, _| false),
    });
    checks.link_inbox(inbox);
    checks.link_builder(r.builder.clone(), r.trees.clone(), Arc::new(Pool));
    checks.link_setup_runner(Arc::new(|_, set| {
        Ok(json!({"run": {"result": RunResult {
            set: set.to_string(),
            verdict: Verdict::Pass,
            ms: 5,
            sandboxed: true,
            network: false,
            steps: Vec::new(),
        }}}))
    }));
    checks.link_claude_settings(r.home.join(".claude/settings.json"));
    checks.link_install_hook(Arc::new(|| {
        Err(ApiError::new(ErrorCode::Failed, "hook broken"))
    }));
    checks.offers.set_temp_roots(Vec::new());
    let asks = ChecksAsks::new(r.consent.clone(), checks);

    let reply = asks
        .call(
            &agent_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": r.path(), "withParts": true, "consent": {"reason": "set up"}}),
        )
        .expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    let parts = json!(["checks", "job:rust.rustfmt"]);
    args["parts"] = parts;
    let applied = crate::cited::Cited::apply(
        &*asks,
        &app_caller(),
        ops::CHECKS_SETUP_APPLY,
        &args,
        &|_| panic!("the card itself applies"),
    )
    .expect("apply");
    assert_eq!(part_state(&applied, "checks"), "failed");
    assert_eq!(part_state(&applied, "job:rust.rustfmt"), "started");
    r.builder.gate.release();
}

#[test]
fn a_brief_changed_after_the_card_is_skipped_while_others_go_on() {
    let mut files = rust_files();
    files.push((
        CONFIG_PATH,
        r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["echo","hi"]}]}}}"#,
    ));
    let r = rig("stale-brief", &files, FakeBuilder::new(0, Gate::closed()));
    let reply = r
        .request(json!({
            "withParts": true,
            "parts": ["checks", "job:rust.rustfmt", "job:agents.index-file"]
        }))
        .expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    std::fs::create_dir_all(r.project.join("sub/src")).unwrap();
    std::fs::write(
        r.project.join("sub/Cargo.toml"),
        "[package]\nname = \"sub\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(r.project.join("sub/src/lib.rs"), "pub fn b() {}\n").unwrap();
    let parts = json!(["checks", "job:rust.rustfmt", "job:agents.index-file"]);
    let applied = r.allow_parts(id, parts).expect("apply");
    assert_eq!(part_state(&applied, "checks"), "done");
    assert_eq!(part_state(&applied, "job:rust.rustfmt"), "skipped");
    assert_eq!(part_state(&applied, "job:agents.index-file"), "started");
    r.builder.gate.release();
    r.wait_builder();
    assert_eq!(r.builder.jobs().len(), 1);
    assert!(r.builder.jobs()[0].contains("agents.index-file"));
}

#[test]
fn two_jobs_run_one_at_a_time_even_when_the_first_fails() {
    let builder = FakeBuilder::new(1, Gate::closed());
    let r = rig("seq", &rust_files(), builder.clone());
    let reply = r.request(json!({"withParts": true})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r
        .allow_parts(id, json!(["job:rust.rustfmt", "job:rust.clippy-deny"]))
        .expect("apply");
    assert_eq!(part_state(&applied, "job:rust.rustfmt"), "started");
    assert_eq!(part_state(&applied, "job:rust.clippy-deny"), "queued");
    builder.gate.wait_entered(1);
    assert_eq!(builder.jobs().len(), 1);
    assert!(builder.jobs()[0].contains("rust.rustfmt"));
    builder.gate.release();
    builder.gate.wait_entered(2);
    r.wait_builder();
    assert_eq!(builder.max_running.load(Ordering::SeqCst), 1);
    assert_eq!(builder.jobs().len(), 2);
    assert!(builder.jobs()[1].contains("rust.clippy-deny"));
}

#[test]
fn a_restart_between_two_jobs_starts_the_second_once() {
    let first_builder = FakeBuilder::new(0, Gate::closed());
    let r = rig("restart", &rust_files(), first_builder.clone());
    let reply = r.request(json!({"withParts": true})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    r.allow_parts(id, json!(["job:rust.rustfmt", "job:rust.clippy-deny"]))
        .expect("apply");
    first_builder.gate.wait_entered(1);

    let second_builder = FakeBuilder::new(0, Gate::closed());
    let restarted = r.restarted(second_builder.clone());
    restarted.resume_setup_queues();
    second_builder.gate.wait_entered(1);
    assert_eq!(second_builder.jobs().len(), 1);
    assert!(second_builder.jobs()[0].contains("rust.clippy-deny"));
    let store = Jobs::new(&r.data);
    let rows = store.rows(Some(&r.path()));
    let fmt = rows.iter().find(|row| row.job == "rust.rustfmt").unwrap();
    assert_eq!(fmt.state, JobState::Failed);

    let third_builder = FakeBuilder::new(0, Gate::open());
    let restarted_again = r.restarted(third_builder.clone());
    restarted_again.resume_setup_queues();
    second_builder.gate.release();
    let _ = restarted
        .mistakes
        .launcher
        .as_ref()
        .unwrap()
        .wait(Duration::from_secs(15));
    let _ = restarted_again
        .mistakes
        .launcher
        .as_ref()
        .unwrap()
        .wait(Duration::from_secs(15));
    assert_eq!(third_builder.gate.entered(), 0, "second job started twice");
    first_builder.gate.release();
    r.wait_builder();
}

#[test]
fn phone_allow_is_refused_and_phone_deny_succeeds() {
    let r = rig("phone", &rust_files(), FakeBuilder::new(0, Gate::open()));
    let reply = r.request(json!({"withParts": true})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let err = r
        .consent
        .decide(id, true, Some(&json!(["checks"])), "phone", None)
        .expect_err("phone allow refused");
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(
        err.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("app_only")
    );
    let denied = r
        .consent
        .decide(id, false, None, "phone", None)
        .expect("phone deny works");
    assert_eq!(denied["state"], "denied");
}

#[test]
fn an_old_caller_without_parts_gets_todays_card() {
    let r = rig("legacy", &rust_files(), FakeBuilder::new(0, Gate::open()));
    let reply = r.request(json!({})).expect("legacy request");
    let req = &reply["request"];
    assert_eq!(req["kind"], CHECKS_APPROVE);
    assert!(req.get("parts").is_none() || req["parts"].is_null());
    assert_eq!(req["change"]["action"], "setup");
    let id = req["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    let applied = r
        .asks
        .call(&app_caller(), ops::CHECKS_SETUP_APPLY, &args)
        .expect("apply");
    assert_eq!(applied["done"], true);
    assert!(r.project.join(CONFIG_PATH).is_file());
    assert!(r.builder.jobs().is_empty());
}

#[test]
fn dry_run_prints_parts_with_required_fields_and_writes_nothing() {
    let r = rig("dry", &rust_files(), FakeBuilder::new(0, Gate::open()));
    let reply = r
        .request(json!({"withParts": true, "dryRun": true}))
        .expect("dry run");
    assert_eq!(reply["dryRun"], true);
    let parts = reply["parts"].as_array().expect("parts");
    assert!(parts.len() >= 2);
    for p in parts {
        for field in ["id", "title", "why", "size", "ticked", "hash"] {
            assert!(p.get(field).is_some(), "missing {field} in {p}");
        }
    }
    assert!(r.consent.store().open_rows().unwrap().is_empty());
    assert!(!r.project.join(CONFIG_PATH).exists());
    assert!(!r.data.join("checks/upgrades.json").exists());
    assert!(!r.data.join("checks/setup_queue.json").exists());
    assert!(r.builder.jobs().is_empty());
}

#[test]
fn parts_filter_and_no_jobs_choose_what_is_offered() {
    let r = rig("filter", &rust_files(), FakeBuilder::new(0, Gate::open()));
    let no_jobs = r
        .request(json!({"withParts": true, "noJobs": true, "dryRun": true}))
        .expect("no jobs");
    let map = part_map(&no_jobs["parts"]);
    assert_eq!(map.len(), 1);
    assert!(map.contains_key("checks"));

    let chosen = r
        .request(json!({"parts": ["job:rust.rustfmt"], "dryRun": true}))
        .expect("chosen");
    let map2 = part_map(&chosen["parts"]);
    assert_eq!(map2.len(), 1);
    assert!(map2.contains_key("job:rust.rustfmt"));

    let unknown = r
        .request(json!({"parts": ["job:rust.nope"], "dryRun": true}))
        .expect_err("unknown part");
    assert_eq!(unknown.code, ErrorCode::BadRequest);
    assert_eq!(
        unknown.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("unknown_part")
    );
}
