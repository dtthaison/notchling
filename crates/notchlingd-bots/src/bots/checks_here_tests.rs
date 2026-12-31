use super::*;
use crate::bots_checks::tests::{request, temp, FakeBundler, FakeFleet};
use crate::bots_checks::NodeChecks;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::marks::{Mark, MarkKind};
use notchling_work::bots::proof::CheckResult;
use notchling_work::bots::{ItemEvent, WorkItem};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(target_os = "macos")]
#[path = "checks_here_run_tests.rs"]
mod run_tests;

type Seen = (Phase, Vec<String>, Vec<PathBuf>, Duration);
type Hook = Box<dyn Fn(&HereRun<'_>) + Send + Sync>;

#[derive(Default)]
struct FakeSandbox {
    away: AtomicBool,
    runs: Mutex<Vec<Seen>>,
    fails: Mutex<Vec<(Phase, Verdict)>>,
    result: Mutex<Option<CheckResult>>,
    hook: Mutex<Option<Hook>>,
    busy: AtomicUsize,
    most: AtomicUsize,
}

impl Sandbox for FakeSandbox {
    fn ready(&self) -> bool {
        !self.away.load(Ordering::SeqCst)
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        let now = self.busy.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        self.runs.lock().unwrap().push((
            run.phase,
            run.argv.clone(),
            run.writes.clone(),
            run.limit,
        ));
        if let Some(hook) = self.hook.lock().unwrap().as_ref() {
            hook(run);
        }
        self.busy.fetch_sub(1, Ordering::SeqCst);
        let failed = self
            .fails
            .lock()
            .unwrap()
            .iter()
            .find(|(phase, _)| *phase == run.phase)
            .map(|(_, verdict)| *verdict);
        let mut out = StepResult {
            id: "x".into(),
            layer: None,
            verdict: failed.unwrap_or(Verdict::Pass),
            exit: None,
            ms: 1,
            output: "why it failed".into(),
            output_cut: false,
        };
        if stop() {
            out.verdict = Verdict::Timeout;
        }
        if out.verdict == Verdict::Pass && run.phase == Phase::Check {
            let manifest: CheckV1 =
                serde_json::from_slice(&std::fs::read(run.folder.join("check.json")).unwrap())
                    .unwrap();
            let result = self.result.lock().unwrap().unwrap_or(CheckResult::Pass);
            let steps: Vec<_> = manifest
                .kinds
                .iter()
                .map(|k| {
                    let log = format!("{}.log", k.as_str());
                    let _ = std::fs::write(run.folder.join("out").join(&log), "the log");
                    json!({"name": k.as_str(), "result": result, "ms": 5, "log": log})
                })
                .collect();
            let doc = json!({"job": manifest.job, "sha": manifest.sha, "steps": steps});
            out.output = format!("noise\n{doc}\n");
        }
        out
    }
}

#[derive(Default)]
struct FakeRoom(Mutex<Option<Short>>);

impl Room for FakeRoom {
    fn short(&self, _at: &Path) -> Option<Short> {
        *self.0.lock().unwrap()
    }
}

struct Rig {
    here: Arc<MacChecks>,
    sandbox: Arc<FakeSandbox>,
    room: Arc<FakeRoom>,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    root: PathBuf,
    dir: PathBuf,
}

fn rig(tag: &str) -> Rig {
    let dir = std::fs::canonicalize(temp(tag)).unwrap();
    let store = Arc::new(BotStore::in_memory_for_tests());
    let sandbox = Arc::new(FakeSandbox::default());
    let room = Arc::new(FakeRoom::default());
    let outputs = Arc::new(OutputStore::new(&dir));
    let root = dir.join("here");
    let here = MacChecks::new(HereParts {
        store: store.clone(),
        outputs: outputs.clone(),
        bundler: Arc::new(FakeBundler),
        sandbox: sandbox.clone(),
        room: room.clone(),
        root: root.clone(),
        home: dir.join("home"),
        now: Arc::new(|| 1_000),
    });
    Rig {
        here,
        sandbox,
        room,
        store,
        outputs,
        root,
        dir,
    }
}

pub(crate) fn mac_checks(tag: &str, ready: bool) -> Arc<MacChecks> {
    let r = rig(tag);
    r.sandbox.away.store(!ready, Ordering::SeqCst);
    r.here
}

impl Rig {
    fn item(&self, id: &str) {
        self.store
            .insert_item(&WorkItem::new(id, "p", "bug", "t", 1))
            .unwrap();
    }

    fn close(&self, id: &str) {
        self.store.apply(id, ItemEvent::Closed, 2, None).unwrap();
    }

    fn fleet(&self, marked: bool) -> (Arc<FakeFleet>, PlacedChecks) {
        let fleet = FakeFleet::new(&[("w1", true)]);
        if marked {
            let mark = Mark {
                node: "w1".into(),
                kind: MarkKind::Checks,
                at_once: 1,
            };
            self.store.set_mark(PERSONAL_ID, &mark, true, 1).unwrap();
        }
        let machines = NodeChecks::new(
            self.store.clone(),
            fleet.clone(),
            self.outputs.clone(),
            Arc::new(FakeBundler),
            self.dir.join("bundles"),
            Arc::new(|| 1_000),
        )
        .with_poll(Duration::from_millis(1));
        (
            fleet,
            PlacedChecks::new(Arc::new(machines), self.here.clone()),
        )
    }

    fn left(&self, name: &str) -> Vec<String> {
        std::fs::read_dir(self.root.join(name))
            .map(|all| {
                all.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn of(item: &str, job: &str, kinds: Vec<CheckKind>) -> CheckRequest {
    let mut wanted = request(kinds);
    wanted.item.item = item.into();
    wanted.manifest.job = job.into();
    wanted
}

fn place_of(out: &ChecksResult) -> &str {
    match out {
        ChecksResult::Completed { node, .. } => node,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_machine_with_the_runner_goes_first_and_this_mac_takes_what_none_can() {
    let r = rig("here-order");
    let (_, placed) = r.fleet(true);
    let out = placed.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(place_of(&out), "w1");
    assert!(r.sandbox.runs.lock().unwrap().is_empty());

    let r = rig("here-order2");
    r.item("w1");
    let (_, placed) = r.fleet(false);
    let out = placed.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(place_of(&out), "this Mac");
    let ChecksResult::Completed {
        result, outputs, ..
    } = out
    else {
        panic!()
    };
    assert_eq!(result.steps[0].result, CheckResult::Pass);
    assert_eq!(outputs.len(), 1);
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
    assert_eq!(rows[0].state, "passed");
    assert_eq!(rows[0].node.as_deref(), Some("this Mac"));
}

#[test]
fn no_sandbox_or_a_phone_check_leaves_it_to_a_machine() {
    let r = rig("here-none");
    let (_, placed) = r.fleet(false);
    r.sandbox.away.store(true, Ordering::SeqCst);
    assert_eq!(
        placed.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::NoMachine
    );
    r.sandbox.away.store(false, Ordering::SeqCst);
    assert_eq!(
        placed
            .check(request(vec![CheckKind::Full, CheckKind::Flutter]))
            .unwrap(),
        ChecksResult::NoMachine
    );
    let mut only = request(vec![CheckKind::Full]);
    only.only = Some("w1".into());
    assert_eq!(placed.check(only).unwrap(), ChecksResult::NoMachine);
    assert!(r.sandbox.runs.lock().unwrap().is_empty());
}

#[test]
fn the_check_runs_the_shared_runner_softly_with_half_the_cores() {
    let r = rig("here-argv");
    r.item("w1");
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    let runs = r.sandbox.runs.lock().unwrap();
    assert_eq!(
        runs.iter().map(|r| r.0).collect::<Vec<_>>(),
        [Phase::Fetch, Phase::Check]
    );
    let (_, fetch, fetch_writes, _) = &runs[0];
    let (_, check, writes, limit) = &runs[1];
    assert!(fetch.contains(&"--fetch".to_string()));
    assert!(!check.contains(&"--fetch".to_string()));
    assert_eq!(check[..3], [NICE, "-n", "10"]);
    let at = check.iter().position(|a| a == "--jobs").unwrap();
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    assert_eq!(check[at + 1], (cores / 2).max(1).to_string());
    assert_eq!(fetch_writes, &[r.root.join("cache")]);
    assert_eq!(writes, &[r.root.join("build/w1/target")]);
    assert_eq!(*limit, Duration::from_secs(60 + 60));
    assert!(RUNNER.contains("def run_here"));
}

#[test]
fn nothing_of_a_check_stays_but_its_build_folder() {
    let r = rig("here-clean");
    r.item("w1");
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    assert!(r.left("jobs").is_empty());
    assert_eq!(r.left("build"), ["w1"]);
    std::fs::create_dir_all(r.root.join("jobs/crashed/work/repo")).unwrap();
    r.here.tidy(1_000);
    assert!(r.left("jobs").is_empty());
}

#[test]
fn a_build_folder_is_kept_between_attempts_until_its_item_ends_or_a_day_passes() {
    let r = rig("here-build");
    r.item("w1");
    r.item("w2");
    r.here.check(of("w1", "j1", vec![CheckKind::Full])).unwrap();
    std::fs::write(r.root.join("build/w1/target/kept"), "x").unwrap();
    r.here.check(of("w1", "j2", vec![CheckKind::Docs])).unwrap();
    assert!(r.root.join("build/w1/target/kept").exists());
    r.here.check(of("w2", "j3", vec![CheckKind::Full])).unwrap();
    r.close("w1");
    r.here.tidy(1_000);
    assert_eq!(r.left("build"), ["w2"]);
    r.here.tidy(1_000 + 86_400_000 - 1);
    assert_eq!(r.left("build"), ["w2"]);
    r.here.tidy(1_000 + 86_400_000);
    assert!(r.left("build").is_empty());
}

#[test]
fn a_full_disk_or_memory_stops_a_check_before_it_starts() {
    let r = rig("here-short");
    for short in [Short::Disk, Short::Memory] {
        *r.room.0.lock().unwrap() = Some(short);
        assert_eq!(
            r.here.check(request(vec![CheckKind::Full])).unwrap(),
            ChecksResult::Short(short)
        );
    }
    assert!(r.sandbox.runs.lock().unwrap().is_empty());
}

#[test]
fn short_means_under_thirty_gigabytes_or_nearly_all_memory_used() {
    use notchling_platform::load::Load;
    let space = |gb: u64| {
        Some(Space {
            free: gb * GB,
            total: 500 * GB,
        })
    };
    let load = |used: u64| {
        Some(Load {
            cpu_pct: 0,
            mem_used_mb: used,
            mem_total_mb: 1000,
        })
    };
    assert_eq!(short_of(space(29), load(100)), Some(Short::Disk));
    assert_eq!(short_of(space(30), load(100)), None);
    assert_eq!(short_of(space(30), load(850)), Some(Short::Memory));
    assert_eq!(short_of(space(30), load(849)), None);
    assert_eq!(short_of(None, None), None);
}

#[test]
fn one_check_at_a_time_over_all_projects() {
    let r = rig("here-one");
    r.item("w1");
    r.item("w2");
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = Mutex::new(rx);
    let entered = Arc::new(AtomicUsize::new(0));
    let seen = entered.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(20));
        }
    }));
    std::thread::scope(|s| {
        let first = s.spawn(|| r.here.check(of("w1", "j1", vec![CheckKind::Full])));
        let limit = std::time::Instant::now() + Duration::from_secs(20);
        while entered.load(Ordering::SeqCst) == 0 {
            assert!(std::time::Instant::now() < limit);
            std::thread::yield_now();
        }
        let mut other = of("w2", "j2", vec![CheckKind::Full]);
        other.item.project = "q".into();
        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert_eq!(
            r.here.check_until(other.clone(), &cancelled).unwrap(),
            ChecksResult::Lost
        );
        let second = s.spawn(|| r.here.check(other));
        tx.send(()).unwrap();
        assert_eq!(place_of(&first.join().unwrap().unwrap()), "this Mac");
        assert_eq!(place_of(&second.join().unwrap().unwrap()), "this Mac");
    });
    assert_eq!(r.sandbox.most.load(Ordering::SeqCst), 1);
}

#[test]
fn a_stopped_check_is_lost_and_leaves_nothing() {
    let r = rig("here-stop");
    r.item("w1");
    let cancel = CancelToken::new();
    let inside = cancel.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            inside.cancel();
        }
    }));
    let out = r
        .here
        .check_until(request(vec![CheckKind::Full]), &cancel)
        .unwrap();
    assert_eq!(out, ChecksResult::Lost);
    assert!(r.left("jobs").is_empty());
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
    assert_eq!(rows[0].state, "lost");
}

#[test]
fn a_runner_that_ends_badly_or_late_is_a_failure_with_its_reason() {
    for (verdict, reason, state) in [
        (Verdict::Timeout, "check_timeout", "timeout"),
        (Verdict::Fail, "runner_failed", "failed"),
        (Verdict::Error, "runner_failed", "failed"),
    ] {
        let r = rig("here-bad");
        r.item("w1");
        r.sandbox
            .fails
            .lock()
            .unwrap()
            .push((Phase::Check, verdict));
        let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
        assert_eq!(failed.reason, reason);
        let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
        assert_eq!(rows[0].state, state);
        assert!(r.left("jobs").is_empty());
    }
}

#[test]
fn a_failed_fetch_tells_the_runner_why_and_the_runner_answers() {
    let r = rig("here-fetch");
    r.item("w1");
    r.sandbox
        .fails
        .lock()
        .unwrap()
        .push((Phase::Fetch, Verdict::Fail));
    let told = Arc::new(Mutex::new(String::new()));
    let seen = told.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            *seen.lock().unwrap() =
                std::fs::read_to_string(run.folder.join("fetch.log")).unwrap_or_default();
        }
    }));
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(*told.lock().unwrap(), "why it failed");
}

#[cfg(unix)]
#[test]
fn a_log_that_points_elsewhere_is_never_read() {
    let r = rig("here-link");
    r.item("w1");
    let secret = r.dir.join("secret");
    std::fs::write(&secret, "a secret").unwrap();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            let log = run.folder.join("out/full.log");
            std::os::unix::fs::symlink(&secret, log).unwrap();
        }
    }));
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, "files_failed");
}

#[test]
fn the_fence_denies_the_home_but_for_the_toolchain() {
    let dir = temp("here-fence");
    let home = dir.join("home");
    for name in [
        ".ssh",
        ".aws",
        "code",
        ".cargo/bin",
        ".cargo/registry",
        ".rustup",
        "work/here",
    ] {
        std::fs::create_dir_all(home.join(name)).unwrap();
    }
    std::fs::write(home.join(".cargo/credentials.toml"), "x").unwrap();
    let data = dir.join("data");
    let root = home.join("work/here");
    let check = fence(&home, &data, &root, Phase::Check);
    for name in [
        ".ssh",
        ".aws",
        "code",
        ".claude",
        ".codex",
        ".gemini",
        "Library",
        ".cargo/credentials.toml",
        ".cargo/registry",
    ] {
        assert!(check.contains(&home.join(name)), "{name}");
    }
    assert!(check.contains(&data));
    for name in [".cargo", ".cargo/bin", ".rustup", "work"] {
        assert!(!check.contains(&home.join(name)), "{name}");
    }
    let fetch = fence(&home, &data, &root, Phase::Fetch);
    assert!(!fetch.contains(&home.join(".cargo/registry")));
    assert!(fetch.contains(&home.join(".cargo/credentials.toml")));
}

#[test]
fn only_the_two_newest_fetched_locks_stay() {
    let r = rig("here-cache");
    for (n, name) in ["a", "b", "c"].iter().enumerate() {
        let made = r.root.join("cache").join(name);
        std::fs::create_dir_all(&made).unwrap();
        let file = std::fs::File::create(made.join("locks.json")).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(n as u64 + 1))
            .unwrap();
    }
    std::fs::create_dir_all(r.root.join("cache/.clone-cut")).unwrap();
    r.here.tidy(1_000);
    let mut left = r.left("cache");
    left.sort();
    assert_eq!(left, ["b", "c"]);
}

#[test]
fn a_check_of_an_item_with_an_odd_name_is_refused() {
    let r = rig("here-odd");
    let failed = r
        .here
        .check(of("../w1", "j1", vec![CheckKind::Full]))
        .unwrap_err();
    assert_eq!(failed.reason, "bad_manifest");
    assert!(!r.root.exists());
}
