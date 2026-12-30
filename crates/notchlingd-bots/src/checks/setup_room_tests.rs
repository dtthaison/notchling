use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue::{QueueState, QueuedJob, SetupQueue};
use super::setup_queue_tests::{allow, real_rig, rig_of, row};
use crate::bots_review_real::MakeDeps;
use crate::checks_mistakes_build::{GitWorktrees, Picker, PoolPicker, Worktrees, WORKTREES};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::{to_json, Outcome};
use notchling_engine::delegate::pool::PoolAccount;
use notchling_engine::delegate::quota::{self, Quota};
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::providers::usage::Reached;
use notchling_engine::settings::Settings;
use notchling_local_api::ops;
use notchling_locale as t;
use notchling_work::checks::upgrades::{branch_for, job, JobState, Jobs};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const CODEX: &str = r#"{"models":[{"slug":"gpt-6-sol","priority":1,"visibility":"list"}]}"#;
const AGY: &str = "gemini-4-hydrogen-high\tH\n";
const PICKS: &str = "code.codex=gpt-6-sol high; code.antigravity=gemini-4-hydrogen high; \
                     code.claude=opus high";

type Seats = Vec<(Tool, Vec<PoolAccount>)>;

struct Limits {
    root: PathBuf,
    seats: Mutex<Seats>,
}

impl notchling_engine::delegate::pool::Pool for Limits {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let seats = self.seats.lock().unwrap();
        let own = seats.iter().find(|(t, _)| *t == tool);
        own.map(|(_, rows)| rows.clone()).unwrap_or_default()
    }
}

fn seat(id: &str, used: f64) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: id.into(),
        reachable: true,
        session: Some(used),
        week: Some(used),
        ..PoolAccount::default()
    }
}

fn off(id: &str) -> PoolAccount {
    PoolAccount {
        off: true,
        ..seat(id, 0.0)
    }
}

impl Limits {
    fn new(r: &Rig, claude: &[&str], seats: Seats) -> Arc<Limits> {
        let root = r.data.join("limits");
        std::fs::create_dir_all(root.join("codex")).unwrap();
        std::fs::write(root.join("codex/models_cache.json"), CODEX).unwrap();
        let mut store = Settings::open(&root.join("settings.json")).unwrap();
        store.set("costPicks", json!(PICKS)).unwrap();
        store.set("delegateClaudeAccounts", json!(claude)).unwrap();
        Arc::new(Limits {
            root,
            seats: Mutex::new(seats),
        })
    }

    fn files(&self, full: bool) {
        let fetched = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let codex = Quota {
            fetched,
            signed_in: true,
            reached: full.then_some(Reached::Limit),
            pools: Vec::new(),
        };
        let percent = if full { 100.0 } else { 0.0 };
        let agy = Quota {
            reached: None,
            pools: vec![quota::Pool {
                name: "Gemini Models".into(),
                windows: vec![quota::Window {
                    label: "Week".into(),
                    percent,
                    resets_at: Some(fetched + 90_000.0),
                    projected: false,
                }],
            }],
            ..codex.clone()
        };
        quota::save(&self.root.join("quota"), "codex", &codex);
        quota::save(&self.root.join("quota"), "antigravity", &agy);
    }

    fn deps(self: &Arc<Self>, pooled: bool) -> MakeDeps {
        let limits = self.clone();
        let folders = Folders {
            home: self.root.join("home"),
            codex_home: self.root.join("codex"),
            antigravity: self.root.join("agy"),
            claude_json: self.root.join("claude.json"),
            path: String::new(),
            network: false,
            continue_after_network: false,
            catalog_file: self.root.join("catalog.json"),
            quota_dir: Some(self.root.join("quota")),
        };
        Arc::new(move |stop| {
            let mut deps = real::deps(&folders, stop);
            deps.codex_binary = None;
            deps.claude_binary = None;
            let agy = folders.home.join("no-agy");
            deps.agy_binary = Some(agy.display().to_string());
            deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
            deps.pool = pooled.then(|| limits.clone() as Arc<_>);
            deps
        })
    }

    fn picker(self: &Arc<Self>) -> Arc<PoolPicker> {
        Arc::new(PoolPicker::with_deps(self.deps(false), self.deps(true)))
    }
}

fn linked(r: &Rig, runner: Arc<dyn DelegateRunner>, pool: Arc<dyn Picker>) -> Arc<ChecksOps> {
    linked_in(r, runner, pool, r.trees.clone())
}

fn linked_in(
    r: &Rig,
    runner: Arc<dyn DelegateRunner>,
    pool: Arc<dyn Picker>,
    trees: Arc<dyn Worktrees>,
) -> Arc<ChecksOps> {
    let clock = r.clock.clone();
    r.linked_by(
        Arc::new(move || clock.load(Ordering::SeqCst)),
        runner,
        Arc::new(|| true),
        trees,
        pool,
    )
}

fn sweep(ops: &ChecksOps) {
    ops.sweep_upgrades();
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(Duration::from_secs(15)), "builder timed out");
}

fn waiting(r: &Rig) -> Vec<QueuedJob> {
    SetupQueue::new(&r.data).waiting(None).unwrap()
}

fn waits_behind(r: &Rig, jobs: &[&str], why: &str) {
    let kept = waiting(r);
    let ids: Vec<&str> = kept.iter().map(|w| w.job.as_str()).collect();
    assert_eq!(ids, jobs, "a yes was dropped or kept its place");
    assert!(kept.iter().all(|w| w.state == QueueState::Pending));
    assert!(Jobs::new(&r.data).read(None).unwrap().is_empty());
    let (tried, others) = kept.split_last().unwrap();
    assert!(others.iter().all(|w| w.error.is_none()), "{kept:?}");
    let said = tried.error.as_deref().unwrap_or_default();
    assert!(said.contains(why), "{why:?} is not in {said:?}");
    let args = json!({"path": r.path()});
    let list: Value = r
        .checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect("a list");
    let text = crate::checks_upgrades_cli::text_for(&list);
    assert!(text.contains(&format!("{}  waiting  {said}", tried.job)));
}

#[test]
fn full_accounts_use_up_no_yes() {
    let cases: [(&str, &[&str], Vec<PoolAccount>); 3] = [
        ("full", &["a", "b"], vec![seat("a", 100.0), seat("b", 90.0)]),
        ("off", &["a"], vec![off("a")]),
        ("none", &[], Vec::new()),
    ];
    for (tag, claude, seats) in cases {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of(&format!("full-{tag}"), &builder, false);
        let limits = Limits::new(&r, claude, vec![(Tool::Claude, seats)]);
        limits.files(true);
        allow(&r, &[FMT, DENY]);
        let ops = linked(&r, builder.clone(), limits.picker());
        sweep(&ops);
        assert!(builder.jobs().is_empty(), "{tag}");
        assert!(r.trees.added.lock().unwrap().is_empty(), "{tag}");
        waits_behind(&r, &[DENY, FMT], "gpt-6-sol: limit reached");

        limits.files(false);
        sweep(&ops);
        assert_eq!(builder.jobs().len(), 2, "{tag}");
        assert!(waiting(&r).is_empty(), "{tag}");
    }
}

#[test]
fn accounts_only_the_pool_knows_are_full_use_up_no_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("full-pool", &builder, false);
    let every = [Tool::Codex, Tool::Agy, Tool::Claude];
    let seats = every.map(|tool| (tool, vec![seat("a", 100.0)])).to_vec();
    let limits = Limits::new(&r, &["a"], seats);
    allow(&r, &[FMT, DENY]);
    let ops = linked(&r, builder.clone(), limits.picker());
    sweep(&ops);
    assert!(builder.jobs().is_empty());
    waits_behind(&r, &[DENY, FMT], "no account has room");

    *limits.seats.lock().unwrap() = vec![(Tool::Codex, vec![seat("a", 10.0)])];
    sweep(&ops);
    assert_eq!(builder.jobs().len(), 2);
}

#[test]
fn a_direct_start_without_room_says_why() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("full-direct", &builder, false);
    let limits = Limits::new(&r, &[], Vec::new());
    limits.files(true);
    let ops = linked(&r, builder.clone(), limits.picker());
    let said = ops.start_job(&r.path(), job(FMT).unwrap(), None);
    let said = said.expect_err("no room").message;
    assert!(said.contains("gpt-6-sol: limit reached"), "{said}");
    assert_eq!(row(&r, FMT).state, JobState::Failed);
    assert!(builder.jobs().is_empty());
}

struct Delegate {
    make: MakeDeps,
    home: PathBuf,
    refuses: AtomicBool,
    runs: AtomicUsize,
    builder: Arc<FakeBuilder>,
}

impl Delegate {
    fn new(limits: &Arc<Limits>, builder: &Arc<FakeBuilder>) -> Arc<Delegate> {
        Arc::new(Delegate {
            make: limits.deps(true),
            home: limits.root.clone(),
            refuses: AtomicBool::new(true),
            runs: AtomicUsize::new(0),
            builder: builder.clone(),
        })
    }
}

impl DelegateRunner for Delegate {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        if !self.refuses.load(Ordering::SeqCst) {
            return self.builder.run(args);
        }
        let ctx = Context {
            cwd: &self.home,
            home: Some(&self.home),
            depth: Some("1"),
            record: None,
        };
        let deps = (self.make)(Arc::new(AtomicBool::new(false)));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = command::run(args, &ctx, deps, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (code, text(out), text(err))
    }
}

#[test]
fn a_pool_that_filled_up_since_the_pick_keeps_the_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("race", &[], &builder, false);
    let limits = Limits::new(&r, &[], Vec::new());
    limits.files(true);
    allow(&r, &[FMT, DENY]);
    let delegate = Delegate::new(&limits, &builder);
    let trees = Arc::new(GitWorktrees);
    let ops = linked_in(&r, delegate.clone(), Arc::new(Pool), trees.clone());
    sweep(&ops);
    assert_eq!(delegate.runs.load(Ordering::SeqCst), 1, "went on to a job");
    waits_behind(&r, &[DENY, FMT], "gpt-6.2-sol can't run now");
    let folders = std::fs::read_dir(r.data.join(WORKTREES)).unwrap();
    assert_eq!(folders.count(), 0, "the refused job left its folder");
    assert!(!trees.branch_exists(&r.project, &branch_for(FMT)));

    delegate.refuses.store(false, Ordering::SeqCst);
    sweep(&ops);
    assert_eq!(builder.jobs().len(), 2);
    assert!(waiting(&r).is_empty());
}

#[test]
fn a_claude_pick_the_daemon_cannot_run_keeps_the_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("claude-seat", &builder, false);
    let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
    limits.files(true);
    allow(&r, &[FMT, DENY]);
    let delegate = Delegate::new(&limits, &builder);
    let ops = linked(&r, delegate.clone(), limits.picker());
    sweep(&ops);
    assert_eq!(delegate.runs.load(Ordering::SeqCst), 1);
    waits_behind(&r, &[DENY, FMT], "notchling delegate claude");
}

#[test]
fn a_direct_start_that_is_refused_leaves_the_waiting_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("direct-refused", &builder, false);
    let limits = Limits::new(&r, &[], Vec::new());
    limits.files(true);
    allow(&r, &[FMT, DENY]);
    let delegate = Delegate::new(&limits, &builder);
    let ops = linked(&r, delegate.clone(), Arc::new(Pool));
    let spec = job(FMT).unwrap();
    ops.start_job(&r.path(), spec, None).expect("started");
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(Duration::from_secs(15)));
    assert_eq!(delegate.runs.load(Ordering::SeqCst), 1);
    let ended = row(&r, FMT);
    assert_eq!(ended.state, JobState::Failed);
    let error = ended.builder.clone().unwrap().error.unwrap();
    assert!(error.contains("can't run now"), "{error}");
    let kept = || -> Vec<String> { waiting(&r).into_iter().map(|w| w.job).collect() };
    assert_eq!(kept(), [FMT, DENY]);

    sweep(&ops);
    assert_eq!(delegate.runs.load(Ordering::SeqCst), 2);
    assert_eq!(row(&r, FMT), ended, "a refusal changed the last run");
    assert_eq!(kept(), [DENY, FMT]);
}

struct Says {
    said: (i32, String, String),
    runs: AtomicUsize,
}

impl DelegateRunner for Says {
    fn run(&self, _args: &[String]) -> (i32, String, String) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        self.said.clone()
    }
}

fn says(code: i32, out: &str, err: &str) -> Arc<Says> {
    Arc::new(Says {
        said: (code, out.to_string(), err.to_string()),
        runs: AtomicUsize::new(0),
    })
}

#[test]
fn the_busy_exit_code_keeps_the_yes() {
    let r = rig_of("exit-7", &FakeBuilder::new(0, Gate::open()), false);
    allow(&r, &[FMT, DENY]);
    let runner = says(7, "", "every seat is taken\n");
    let ops = linked(&r, runner.clone(), Arc::new(Pool));
    sweep(&ops);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 1);
    waits_behind(&r, &[DENY, FMT], "every seat is taken");
}

#[test]
fn a_builder_that_ran_and_failed_ends_the_job_with_what_it_said() {
    let mut ran = Outcome::new(Tool::Codex);
    ran.error = Some("limit reached halfway".into());
    ran.code = Some("no_room".into());
    ran.attempt_accounts = vec!["a".into()];
    let cases = [
        (to_json(&ran), "", "limit reached halfway"),
        ("it broke\n\n".to_string(), " \n", "it broke"),
        ("it broke\n".to_string(), "the reason\n", "the reason"),
    ];
    for (n, (out, err, why)) in cases.into_iter().enumerate() {
        let r = rig_of(
            &format!("ran-{n}"),
            &FakeBuilder::new(0, Gate::open()),
            false,
        );
        allow(&r, &[FMT, DENY]);
        let runner = says(1, &out, err);
        let ops = linked(&r, runner.clone(), Arc::new(Pool));
        sweep(&ops);
        assert_eq!(runner.runs.load(Ordering::SeqCst), 2, "{why}");
        assert!(waiting(&r).is_empty(), "{why}");
        for id in [FMT, DENY] {
            let ended = row(&r, id);
            assert_eq!(ended.state, JobState::Failed, "{why}");
            assert_eq!(ended.builder.unwrap().error.as_deref(), Some(why));
        }
    }
}

#[test]
fn not_now_beats_a_start_from_the_jobs_own_card() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("direct-not-now", &builder, true);
    r.trees.adding.hold();
    let started = std::thread::scope(|s| {
        let start = s.spawn(|| r.checks.start_job(&r.path(), job(FMT).unwrap(), None));
        r.trees.adding.wait_entered(1);
        let args = json!({"path": r.path(), "job": FMT, "answer": "not_now"});
        let declined = r
            .checks
            .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args);
        r.trees.adding.release();
        assert_eq!(declined.expect("not now")["upgrade"]["state"], "declined");
        start.join().unwrap()
    });
    r.wait_builder();
    assert!(builder.jobs().is_empty(), "ran after Not Now");
    let why = started.expect_err("started after Not Now").message;
    assert_eq!(why, t::settings::checks_upgrades_put_off());
    assert_eq!(row(&r, FMT).state, JobState::Declined);
    assert_eq!(r.trees.removed.lock().unwrap().clone(), [branch_for(FMT)]);

    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("a later Start still counts");
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
}

#[test]
fn a_stuck_job_lets_the_others_go_first() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("stuck-first", &[], &builder, false);
    allow(&r, &[FMT, DENY]);
    r.acting.store(true, Ordering::SeqCst);
    let name = format!(".git/refs/heads/{}.lock", branch_for(FMT));
    let lock = r.project.join(name);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();
    sweep(&r.checks);
    assert!(builder.jobs().is_empty(), "the pass went on");
    waits_behind(&r, &[DENY, FMT], "git worktree add");

    sweep(&r.checks);
    assert_eq!(builder.jobs(), [format!("upgrade {DENY}")]);
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].job, FMT);
}

#[test]
fn only_a_job_with_an_error_loses_its_place() {
    let r = rig_of("place", &FakeBuilder::new(0, Gate::open()), false);
    let queue = SetupQueue::new(&r.data);
    let items = |ids: &[&str]| {
        ids.iter()
            .map(|id| (id.to_string(), 1, "h".into()))
            .collect()
    };
    queue.enqueue("p", "c", items(&["a", "b"]), 1).unwrap();
    queue.enqueue("q", "c", items(&["z"]), 1).unwrap();
    let order = || -> Vec<String> {
        let rows = queue.waiting(Some("p")).unwrap();
        rows.into_iter().map(|w| w.job).collect()
    };
    assert_eq!(queue.claim_next("p").unwrap().unwrap().job, "a");
    queue.reset_to_pending("p", "a").unwrap();
    assert_eq!(order(), ["a", "b"]);
    assert_eq!(queue.claim_next("p").unwrap().unwrap().job, "a");
    queue
        .put_back("p", "a", Some("stuck".into()), None)
        .unwrap();
    assert_eq!(order(), ["b", "a"]);
    assert_eq!(queue.waiting(Some("q")).unwrap().len(), 1);
    assert_eq!(queue.claim_next("p").unwrap().unwrap().job, "b");
}
