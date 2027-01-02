use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_gate::GateLink;
use crate::checks_mistakes_build::AddError;
use crate::checks_ops::{ChecksOps, Clock};
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::State as ConsentState;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, ErrorCode};
use notchling_work::checks::config::{sha256_hex, CONFIG_PATH};
use notchling_work::checks::files::{DiskFiles, Files};
use notchling_work::checks::pids::Pids;
use notchling_work::checks::runner::{RunResult, StepResult, Verdict};
use notchling_work::checks::upgrades::{branch_for, job, JobState, Jobs, VERSION};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const BASE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

pub(super) struct Gate {
    state: Mutex<(bool, usize)>,
    changed: Condvar,
}

impl Gate {
    pub(super) fn open() -> Self {
        Gate {
            state: Mutex::new((true, 0)),
            changed: Condvar::new(),
        }
    }

    pub(super) fn closed() -> Self {
        Gate {
            state: Mutex::new((false, 0)),
            changed: Condvar::new(),
        }
    }

    pub(super) fn hold(&self) {
        self.state.lock().unwrap().0 = false;
    }

    pub(super) fn release(&self) {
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

    pub(super) fn wait_entered(&self, count: usize) {
        let (s, _) = self
            .changed
            .wait_timeout_while(self.state.lock().unwrap(), Duration::from_secs(15), |st| {
                st.1 < count
            })
            .unwrap();
        assert!(s.1 >= count, "builder never reached {count} starts");
    }

    pub(super) fn entered(&self) -> usize {
        self.state.lock().unwrap().1
    }
}

impl Default for Gate {
    fn default() -> Self {
        Gate::open()
    }
}

pub(super) struct FakeBuilder {
    code: i32,
    seen: Mutex<Vec<String>>,
    briefs: Mutex<Vec<String>>,
    pub(super) gate: Gate,
}

impl FakeBuilder {
    pub(super) fn new(code: i32, gate: Gate) -> Arc<Self> {
        Arc::new(FakeBuilder {
            code,
            seen: Mutex::new(Vec::new()),
            briefs: Mutex::new(Vec::new()),
            gate,
        })
    }

    pub(super) fn jobs(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    pub(super) fn briefs(&self) -> Vec<String> {
        self.briefs.lock().unwrap().clone()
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
        if let Some(path) = args
            .iter()
            .position(|a| a == "--prompt-file")
            .and_then(|i| args.get(i + 1))
        {
            if let Ok(text) = std::fs::read_to_string(path) {
                self.briefs.lock().unwrap().push(text);
            }
        }
        self.seen.lock().unwrap().push(label);
        self.gate.enter();
        (self.code, String::new(), "done\n".to_string())
    }
}

#[derive(Default)]
pub(super) struct FakeTrees {
    pub(super) added: Mutex<Vec<String>>,
    pub(super) adding: Gate,
    pub(super) branches: Mutex<BTreeSet<String>>,
    pub(super) removed: Mutex<Vec<String>>,
    pub(super) read: AtomicUsize,
    add_extra_rust_pkg: AtomicBool,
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

impl crate::checks_mistakes_build::Worktrees for FakeTrees {
    fn add(
        &self,
        project: &Path,
        branch: &str,
        folder: &Path,
        _base: &str,
    ) -> Result<(), AddError> {
        self.added.lock().unwrap().push(branch.to_string());
        self.adding.enter();
        if folder.exists() || !self.branches.lock().unwrap().insert(branch.to_string()) {
            return Err(format!("{branch} already exists").into());
        }
        copy_tree(project, folder);
        if self.add_extra_rust_pkg.load(Ordering::SeqCst) {
            std::fs::create_dir_all(folder.join("moved/src")).unwrap();
            std::fs::write(
                folder.join("moved/Cargo.toml"),
                "[package]\nname = \"moved\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
            std::fs::write(folder.join("moved/src/lib.rs"), "pub fn m() {}\n").unwrap();
        }
        Ok(())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        Some(BASE_SHA.to_string())
    }

    fn clean(&self, _folder: &Path) -> bool {
        true
    }

    fn tree(&self, repo: &Path, _rev: &str) -> Option<Box<dyn Files>> {
        self.read.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(DiskFiles::new(repo)))
    }

    fn remove(&self, _project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.removed.lock().unwrap().push(branch.to_string());
        self.branches.lock().unwrap().remove(branch);
        let _ = std::fs::remove_dir_all(folder);
        Ok(())
    }

    fn branch_exists(&self, _project: &Path, branch: &str) -> bool {
        self.branches.lock().unwrap().contains(branch)
    }
}

pub(super) struct Pool;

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

pub(super) struct Rig {
    _tmp: TempDir,
    pub(super) project: PathBuf,
    pub(super) home: PathBuf,
    pub(super) data: PathBuf,
    pub(super) inbox_dir: PathBuf,
    pub(super) clock: Arc<AtomicI64>,
    pub(super) acting: Arc<AtomicBool>,
    pub(super) room: Arc<FakeRoom>,
    pub(super) consent: Arc<ConsentOps>,
    pub(super) checks: Arc<ChecksOps>,
    pub(super) asks: Arc<ChecksAsks>,
    pub(super) trees: Arc<FakeTrees>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

pub(super) fn rust_files() -> Vec<(&'static str, &'static str)> {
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

fn fixture_env(checks: &ChecksOps, home: &Path) {
    let home = home.display().to_string();
    let _ = checks.sets.env.set(Arc::new(move |name: &str| {
        (name == "HOME").then(|| home.clone())
    }));
}

pub(super) fn rig_with(
    tag: &str,
    files: &[(&str, &str)],
    builder: Arc<FakeBuilder>,
    acting_on: bool,
    run_verdict: Verdict,
    hook_ok: bool,
) -> Rig {
    let tmp = TempDir::new(&format!("setup-review-{tag}"));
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
    let acting = Arc::new(AtomicBool::new(acting_on));
    let act = acting.clone();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(inbox_dir.clone(), room.clone());
    let consent = consent(room.clone(), inbox.clone(), Arc::new(MemorySink::new()));
    let checks = ChecksOps::build(
        Arc::new(move || clk.load(Ordering::SeqCst)),
        Some(&data),
        None,
        Some(&home),
    );
    let trees = Arc::new(FakeTrees::default());
    checks.link_gate(GateLink {
        acting: Arc::new(move || act.load(Ordering::SeqCst)),
        peer: Arc::new(|_, _| false),
    });
    checks.link_inbox(inbox);
    checks.link_builder(builder.clone(), trees.clone(), Arc::new(Pool));
    checks.link_setup_runner(Arc::new(move |_, set| {
        let output = if run_verdict == Verdict::Fail {
            "lint error line 1\nlint error line 2\n"
        } else {
            ""
        };
        let exit = if run_verdict == Verdict::Fail { 1 } else { 0 };
        let result = RunResult {
            set: set.to_string(),
            verdict: run_verdict,
            ms: 5,
            sandboxed: true,
            network: false,
            steps: vec![StepResult {
                id: "lint".to_string(),
                layer: None,
                verdict: run_verdict,
                exit: Some(exit),
                ms: 5,
                output: output.to_string(),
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
        if hook_ok {
            let _ = std::fs::write(
                &settings,
                r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"notchling hook --gate"}]}]}}"#,
            );
            Ok(json!({"applied": true}))
        } else {
            Err(ApiError::new(ErrorCode::Failed, "hook broken"))
        }
    }));
    checks.offers.set_temp_roots(Vec::new());
    fixture_env(&checks, &home);
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        _tmp: tmp,
        project,
        home,
        data,
        inbox_dir,
        clock,
        acting,
        room,
        consent,
        checks,
        asks,
        trees,
    }
}

impl Rig {
    pub(super) fn path(&self) -> String {
        self.project.display().to_string()
    }

    pub(super) fn request(&self, mut args: Value) -> Result<Value, ApiError> {
        args["path"] = json!(self.path());
        if args.get("consent").is_none() {
            args["consent"] = json!({"reason": "set up"});
        }
        self.asks
            .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
    }

    pub(super) fn allow_parts(&self, id: &str, parts: Value) -> Result<Value, ApiError> {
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

    pub(super) fn wait_builder(&self) {
        let launcher = self.checks.mistakes.launcher.as_ref().unwrap();
        assert!(launcher.wait(Duration::from_secs(15)), "builder timed out");
    }

    pub(super) fn restarted(&self, builder: Arc<FakeBuilder>, acting_on: bool) -> Arc<ChecksOps> {
        self.linked(builder, Arc::new(move || acting_on), self.trees.clone())
    }

    pub(super) fn linked(
        &self,
        builder: Arc<dyn crate::cluster_dispatch_delegate::DelegateRunner>,
        acting: Arc<dyn Fn() -> bool + Send + Sync>,
        trees: Arc<dyn crate::checks_mistakes_build::Worktrees>,
    ) -> Arc<ChecksOps> {
        let clk = self.clock.clone();
        let clock = Arc::new(move || clk.load(Ordering::SeqCst));
        self.linked_by(clock, builder, acting, trees, Arc::new(Pool))
    }

    pub(super) fn linked_by(
        &self,
        clock: Clock,
        builder: Arc<dyn crate::cluster_dispatch_delegate::DelegateRunner>,
        acting: Arc<dyn Fn() -> bool + Send + Sync>,
        trees: Arc<dyn crate::checks_mistakes_build::Worktrees>,
        pool: Arc<dyn crate::checks_mistakes_build::Picker>,
    ) -> Arc<ChecksOps> {
        let inbox = InboxOps::new(self.inbox_dir.clone(), self.room.clone());
        let checks = ChecksOps::build(clock, Some(&self.data), None, Some(&self.home));
        checks.link_programs(Pids::of(|| vec![std::process::id()]));
        checks.link_gate(GateLink {
            acting,
            peer: Arc::new(|_, _| false),
        });
        checks.link_inbox(inbox);
        checks.link_builder(builder, trees, pool);
        fixture_env(&checks, &self.home);
        let _asks = ChecksAsks::new(self.consent.clone(), checks.clone());
        checks
    }
}

pub(super) fn part_of<'a>(parts: &'a Value, id: &str) -> &'a Value {
    parts
        .as_array()
        .expect("parts array")
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("missing part {id} in {parts}"))
}

#[test]
fn acting_off_holds_waiting_jobs_including_after_restart() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_with(
        "act-off",
        &rust_files(),
        builder.clone(),
        false,
        Verdict::Pass,
        true,
    );
    let reply = r.request(json!({"withParts": true})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r
        .allow_parts(id, json!(["job:rust.rustfmt"]))
        .expect("apply");
    assert_eq!(
        part_of(&applied["parts"], "job:rust.rustfmt")["state"],
        "queued"
    );
    assert_eq!(builder.gate.entered(), 0, "started while acting was off");

    let second = FakeBuilder::new(0, Gate::open());
    let _restarted = r.restarted(second.clone(), false);
    assert_eq!(
        second.gate.entered(),
        0,
        "started at restart while acting was off"
    );

    let third = FakeBuilder::new(0, Gate::open());
    let resumed = r.restarted(third.clone(), true);
    resumed.resume_setup_queues();
    third.gate.wait_entered(1);
    let _ = resumed
        .mistakes
        .launcher
        .as_ref()
        .unwrap()
        .wait(Duration::from_secs(15));
    assert_eq!(third.jobs().len(), 1);
}

#[test]
fn forged_queue_row_is_refused_and_never_runs() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_with(
        "forged",
        &rust_files(),
        builder.clone(),
        true,
        Verdict::Pass,
        true,
    );
    let dry = r
        .request(json!({"parts": ["job:rust.rustfmt"], "dryRun": true}))
        .expect("dry run");
    let hash = part_of(&dry["parts"], "job:rust.rustfmt")["hash"]
        .as_str()
        .unwrap()
        .to_string();
    let queue_file = r.data.join("checks/setup_queue.json");
    std::fs::create_dir_all(queue_file.parent().unwrap()).unwrap();
    std::fs::write(
        &queue_file,
        serde_json::to_vec_pretty(&json!([{
            "project": r.path(),
            "job": "rust.rustfmt",
            "rev": VERSION,
            "briefHash": hash,
            "queuedMs": 1_000_000,
            "state": "pending"
        }]))
        .unwrap(),
    )
    .unwrap();
    r.checks.resume_setup_queues();
    assert_eq!(builder.gate.entered(), 0, "forged row ran");
    let row = Jobs::new(&r.data)
        .get(&r.path(), "rust.rustfmt")
        .expect("refusal written to Jobs");
    assert_eq!(row.state, JobState::Failed);
    assert!(row.error.is_some());
}

#[test]
fn skipped_waiting_job_that_no_longer_fits_writes_jobs_row_and_list_shows_waiting() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_with(
        "nofit-list",
        &rust_files(),
        builder.clone(),
        true,
        Verdict::Pass,
        true,
    );
    let reply = r
        .request(json!({"parts": ["job:rust.rustfmt", "job:rust.clippy-deny"]}))
        .expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r
        .allow_parts(id, json!(["job:rust.rustfmt", "job:rust.clippy-deny"]))
        .expect("apply");
    assert_eq!(
        part_of(&applied["parts"], "job:rust.rustfmt")["state"],
        "started"
    );
    assert_eq!(
        part_of(&applied["parts"], "job:rust.clippy-deny")["state"],
        "queued"
    );
    builder.gate.wait_entered(1);

    let listed = r
        .checks
        .call(
            &agent_caller(),
            ops::CHECKS_UPGRADES_LIST,
            &json!({"path": r.path()}),
        )
        .expect("list");
    let waiting = listed["waiting"].as_array().expect("waiting array");
    assert_eq!(waiting.len(), 1, "{listed}");
    assert_eq!(waiting[0]["job"], "rust.clippy-deny");
    assert_eq!(waiting[0]["state"], "waiting");

    std::fs::create_dir_all(r.project.join(".github/workflows")).unwrap();
    std::fs::write(
        r.project.join(".github/workflows/ci.yml"),
        "on: pull_request\njobs:\n  c:\n    steps:\n      - run: cargo clippy -- -D warnings\n",
    )
    .unwrap();
    builder.gate.release();
    r.wait_builder();

    let clippy = Jobs::new(&r.data)
        .get(&r.path(), "rust.clippy-deny")
        .expect("skipped job written to Jobs");
    assert_eq!(clippy.state, JobState::Failed);
    assert!(
        clippy
            .error
            .as_deref()
            .is_some_and(|e| e.contains("no longer fits")),
        "{clippy:?}"
    );
}

#[test]
fn restart_with_started_row_and_no_job_row_recovers_with_and_without_branch() {
    for with_branch in [false, true] {
        let builder = FakeBuilder::new(0, Gate::open());
        let tag = if with_branch { "rec-br" } else { "rec-no" };
        let r = rig_with(
            tag,
            &rust_files(),
            builder.clone(),
            true,
            Verdict::Pass,
            true,
        );
        let reply = r
            .request(json!({"parts": ["job:rust.rustfmt"]}))
            .expect("request");
        let id = reply["request"]["id"].as_str().unwrap();
        let row = r.consent.get_row(id).unwrap();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        args["parts"] = json!(["job:rust.rustfmt"]);
        r.acting.store(false, Ordering::SeqCst);
        crate::cited::Cited::apply(
            &*r.asks,
            &app_caller(),
            ops::CHECKS_SETUP_APPLY,
            &args,
            &|_| panic!("the card itself applies"),
        )
        .expect("apply");
        assert_eq!(builder.gate.entered(), 0);

        let queue_file = r.data.join("checks/setup_queue.json");
        let mut rows: Vec<Value> =
            serde_json::from_slice(&std::fs::read(&queue_file).unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        rows[0]["state"] = json!("started");
        std::fs::write(&queue_file, serde_json::to_vec_pretty(&rows).unwrap()).unwrap();

        let branch = branch_for("rust.rustfmt");
        let key = sha256_hex(r.path().as_bytes())[..8].to_string();
        let folder = r
            .data
            .join("checks/worktrees")
            .join(format!("{key}-{branch}").replace('/', "-"));
        if with_branch {
            r.trees.branches.lock().unwrap().insert(branch.clone());
            std::fs::create_dir_all(&folder).unwrap();
        }
        r.acting.store(true, Ordering::SeqCst);
        r.checks.resume_setup_queues();
        r.wait_builder();
        assert_eq!(builder.jobs().len(), 1, "with_branch={with_branch}");
        assert!(builder.jobs()[0].contains("rust.rustfmt"));
        assert!(r.trees.removed.lock().unwrap().is_empty());
        assert!(folder.exists());
        let used = r.trees.added.lock().unwrap().clone();
        let free = match with_branch {
            true => format!("{branch}-1000000"),
            false => branch,
        };
        assert_eq!(used, vec![free]);
    }
}

#[test]
fn failed_first_run_keeps_pending_gate_details_and_is_not_done() {
    let r = rig_with(
        "first-fail",
        &rust_files(),
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Fail,
        true,
    );
    let reply = r.request(json!({"parts": ["checks"]})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r.allow_parts(id, json!(["checks"])).expect("apply");
    let checks_part = part_of(&applied["parts"], "checks");
    assert_ne!(checks_part["state"], "done", "{applied}");
    let stored = r.consent.get_row(id).unwrap();
    let result = stored.result.expect("stored result");
    assert_eq!(result["pendingGate"], true, "{result}");
    assert!(result["failedStep"].as_str().is_some(), "{result}");
    assert!(
        result["firstLines"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "{result}"
    );
}

#[test]
fn every_part_failing_ends_consent_as_failed_with_errors() {
    let r = rig_with(
        "all-fail",
        &rust_files(),
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Pass,
        false,
    );
    let reply = r.request(json!({"parts": ["checks"]})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let err = r
        .allow_parts(id, json!(["checks"]))
        .expect_err("all failed");
    assert!(err.message.contains("hook broken"), "{}", err.message);
    let stored = r.consent.get_row(id).unwrap();
    assert_eq!(stored.state, ConsentState::Failed, "{stored:?}");
    let msg = stored
        .result
        .as_ref()
        .and_then(|v| v.pointer("/error/message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(msg.contains("hook broken"), "{msg}");
}

#[test]
fn checks_why_handles_approved_sets_with_gate_off_and_fast_plus_full() {
    let mut files = rust_files();
    files.push((
        CONFIG_PATH,
        r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"network":false,"steps":[{"id":"ok","run":["echo","hi"]}]},"full":{"budgetSeconds":60,"network":true,"steps":[{"id":"all","run":["echo","all"]}]}}}"#,
    ));
    let r = rig_with(
        "why-both",
        &files,
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Pass,
        true,
    );
    let both = r
        .request(json!({"parts": ["checks"], "dryRun": true}))
        .expect("both");
    let why_both = part_of(&both["parts"], "checks")["why"].as_str().unwrap();
    assert!(why_both.contains("fast"), "{why_both}");
    assert!(why_both.contains("blocked"), "{why_both}");
    assert!(
        why_both.contains("Also approves: full (network: allowed)."),
        "{why_both}"
    );
    assert!(why_both.contains("full"), "{why_both}");
    assert!(!why_both.contains("run fast, full"), "{why_both}");

    let first = r.request(json!({"parts": ["checks"]})).expect("first");
    let first_id = first["request"]["id"].as_str().unwrap();
    r.allow_parts(first_id, json!(["checks"])).expect("approve");
    r.checks
        .gate_set(&json!({"path": r.path(), "on": false}))
        .expect("gate off");
    let gate_only = r
        .request(json!({"parts": ["checks"], "dryRun": true}))
        .expect("gate only");
    let why_gate = part_of(&gate_only["parts"], "checks")["why"]
        .as_str()
        .unwrap();
    assert!(!why_gate.contains("run none"), "{why_gate}");
    assert!(why_gate.contains("fast"), "{why_gate}");
}

#[test]
fn two_stack_project_includes_stack_in_job_titles() {
    let files = [
        (".git/HEAD", "ref: refs/heads/main\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"api\"\nversion = \"0.1.0\"\n",
        ),
        ("Cargo.lock", "version = 3\n"),
        ("src/lib.rs", "pub fn a() {}\n"),
        (
            "web/package.json",
            r#"{"name":"web","dependencies":{"typescript":"5.0.0"}}"#,
        ),
        ("web/tsconfig.json", "{}\n"),
        ("web/src/index.ts", "export const x = 1;\n"),
    ];
    let r = rig_with(
        "two-stacks",
        &files,
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Pass,
        true,
    );
    let reply = r
        .request(json!({"parts": ["job:rust.rustfmt", "job:ts.prettier"], "dryRun": true}))
        .expect("dry run");
    let rust_title = part_of(&reply["parts"], "job:rust.rustfmt")["title"]
        .as_str()
        .unwrap();
    let ts_title = part_of(&reply["parts"], "job:ts.prettier")["title"]
        .as_str()
        .unwrap();
    assert_ne!(rust_title, ts_title);
    assert!(rust_title.contains("Rust"), "{rust_title}");
    assert!(ts_title.contains("TypeScript"), "{ts_title}");
}

#[test]
fn second_card_reports_already_taken_instead_of_stale() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_with(
        "two-cards",
        &rust_files(),
        builder.clone(),
        true,
        Verdict::Pass,
        true,
    );
    let first = r
        .request(json!({"parts": ["job:rust.rustfmt"]}))
        .expect("first");
    let second = r
        .request(json!({"parts": ["job:rust.rustfmt"]}))
        .expect("second");
    let id1 = first["request"]["id"].as_str().unwrap();
    let id2 = second["request"]["id"].as_str().unwrap();
    let a1 = r.allow_parts(id1, json!(["job:rust.rustfmt"])).expect("a1");
    assert_eq!(
        part_of(&a1["parts"], "job:rust.rustfmt")["state"],
        "started"
    );
    builder.gate.wait_entered(1);
    let a2 = r
        .allow_parts(id2, json!(["job:rust.rustfmt"]))
        .expect_err("a2");
    let parts2 = a2
        .data
        .as_ref()
        .and_then(|d| d.get("parts"))
        .expect("parts in error data");
    assert_eq!(
        part_of(parts2, "job:rust.rustfmt")["reason"],
        "already_taken"
    );
    builder.gate.release();
    r.wait_builder();
}

#[test]
fn moved_base_between_check_and_brief_refuses_to_run_builder() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_with(
        "moved-base",
        &rust_files(),
        builder.clone(),
        true,
        Verdict::Pass,
        true,
    );
    let reply = r
        .request(json!({"parts": ["job:rust.rustfmt"]}))
        .expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    r.trees.add_extra_rust_pkg.store(true, Ordering::SeqCst);
    let err = r
        .allow_parts(id, json!(["job:rust.rustfmt"]))
        .expect_err("refused");
    assert_eq!(builder.gate.entered(), 0, "briefs={:?}", builder.briefs());
    assert!(err.message.contains("brief changed"), "{}", err.message);
}

#[test]
fn forged_queue_row_with_real_card_but_wrong_hash_is_refused() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_with(
        "forged-hash",
        &rust_files(),
        builder.clone(),
        false,
        Verdict::Pass,
        true,
    );
    let reply = r
        .request(json!({"parts": ["job:rust.rustfmt"]}))
        .expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    r.allow_parts(id, json!(["job:rust.rustfmt"]))
        .expect("apply");
    let queue_file = r.data.join("checks/setup_queue.json");
    let mut rows: Vec<Value> =
        serde_json::from_slice(&std::fs::read(&queue_file).unwrap()).unwrap();
    rows[0]["briefHash"] = json!("b".repeat(64));
    std::fs::write(&queue_file, serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    assert_eq!(builder.gate.entered(), 0);
    let row = Jobs::new(&r.data)
        .get(&r.path(), "rust.rustfmt")
        .expect("refusal written to Jobs");
    assert_eq!(row.state, JobState::Failed);
    assert_eq!(
        row.error.as_deref(),
        Some("This job is not on the setup card you allowed.")
    );
}

#[test]
fn checks_why_cleans_set_names_from_the_repository() {
    let mut files = rust_files();
    files.push((
        CONFIG_PATH,
        "{\"version\":1,\"sets\":{\"fast\":{\"budgetSeconds\":20,\"steps\":[{\"id\":\"ok\",\"run\":[\"echo\",\"hi\"]}]},\"bad\\u0007\u{202e}name\":{\"budgetSeconds\":20,\"steps\":[{\"id\":\"all\",\"run\":[\"echo\",\"all\"]}]}}}",
    ));
    let r = rig_with(
        "clean-set",
        &files,
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Pass,
        true,
    );
    let reply = r
        .request(json!({"parts": ["checks"], "dryRun": true}))
        .expect("dry run");
    let why = part_of(&reply["parts"], "checks")["why"].as_str().unwrap();
    assert!(!why.contains('\u{0007}'), "{why:?}");
    assert!(!why.contains('\u{202e}'), "{why:?}");
    assert!(why.contains("badname"), "{why:?}");
}

#[test]
fn unreadable_queue_file_errors_and_is_left_untouched() {
    let r = rig_with(
        "bad-queue",
        &rust_files(),
        FakeBuilder::new(0, Gate::open()),
        true,
        Verdict::Pass,
        true,
    );
    let queue_file = r.data.join("checks/setup_queue.json");
    std::fs::create_dir_all(queue_file.parent().unwrap()).unwrap();
    std::fs::write(&queue_file, "{not json").unwrap();
    let queue = r.checks.upgrades.setup_queue.as_ref().unwrap();
    let err = queue
        .enqueue(
            &r.path(),
            "c1",
            vec![("rust.rustfmt".to_string(), VERSION, "a".repeat(64))],
            1_000_000,
        )
        .expect_err("should fail on unreadable queue");
    assert!(err.contains("does not parse"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&queue_file).unwrap(),
        "{not json",
        "queue file was overwritten"
    );
    let _ = job("rust.rustfmt");
}
