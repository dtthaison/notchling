use super::*;
use crate::bots_checks::tests::{request, temp, FakeBundler, FakeFleet};
use crate::bots_checks::NodeChecks;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::marks::{Mark, MarkKind};
use notchling_work::bots::proof::CheckResult;
use notchling_work::bots::WorkItem;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(target_os = "macos")]
#[path = "checks_here_run_tests.rs"]
mod run_tests;

#[cfg(target_os = "macos")]
#[path = "checks_here_try_tests.rs"]
mod try_tests;

#[path = "checks_here_trouble_tests.rs"]
mod trouble_tests;

type Seen = (Phase, PathBuf, Vec<String>, Vec<PathBuf>, Duration);
type Hook = Box<dyn Fn(&HereRun<'_>) + Send + Sync>;
type Steps = Box<dyn Fn(&HereRun<'_>, &CheckV1) -> Option<serde_json::Value> + Send + Sync>;

#[derive(Default)]
struct FakeSandbox {
    away: AtomicBool,
    runs: Mutex<Vec<Seen>>,
    fails: Mutex<Vec<(Phase, Verdict, Option<i32>)>>,
    result: Mutex<Option<CheckResult>>,
    excused: Mutex<Vec<String>>,
    said: Mutex<String>,
    steps: Mutex<Option<Steps>>,
    hook: Mutex<Option<Hook>>,
    left: AtomicUsize,
    busy: AtomicUsize,
    most: AtomicUsize,
}

impl Sandbox for FakeSandbox {
    fn missing(&self) -> Vec<&'static str> {
        let away = self.away.load(Ordering::SeqCst);
        away.then_some("cargo").into_iter().collect()
    }

    fn end_left(&self, _root: &Path) -> usize {
        self.left.load(Ordering::SeqCst)
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        let now = self.busy.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        self.runs.lock().unwrap().push((
            run.phase,
            run.folder.to_path_buf(),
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
            .find(|(phase, ..)| *phase == run.phase)
            .map(|(_, verdict, exit)| (*verdict, *exit));
        let mut out = StepResult {
            id: "x".into(),
            layer: None,
            verdict: failed.map_or(Verdict::Pass, |f| f.0),
            exit: failed.and_then(|f| f.1),
            ms: 1,
            output: self.said.lock().unwrap().clone(),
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
                    let excused = self.excused.lock().unwrap().clone();
                    json!({"name": k.as_str(), "result": result, "ms": 5, "log": log, "excused": excused})
                })
                .collect();
            let own = self.steps.lock().unwrap();
            let own = own.as_ref().and_then(|make| make(run, &manifest));
            let doc = own.unwrap_or_else(
                || json!({"job": manifest.job, "sha": manifest.sha, "steps": steps}),
            );
            let whole = run.folder.join("out").join(RESULT_FILE);
            std::fs::write(whole, doc.to_string()).unwrap();
            out.output = "only the end of it".into();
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
        short: dir.clone(),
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

pub(crate) fn preparing(tag: &str, item: &str) -> Arc<MacChecks> {
    let here = rig(tag).here;
    *here.preparing() = Some(item.to_string());
    here
}

impl Rig {
    fn item(&self, id: &str) {
        self.store
            .insert_item(&WorkItem::new(id, "p", "bug", "t", 1))
            .unwrap();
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn an_item_is_prepared_until_its_check_starts() {
    let r = rig("here-prepares");
    r.item("w1");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (here, kept) = (Arc::downgrade(&r.here), seen.clone());
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        let here = here.upgrade().unwrap();
        let row = (run.phase, here.prepares("w1"), here.prepares("w2"));
        kept.lock().unwrap().push(row);
    }));
    let (_, placed) = r.fleet(false);
    placed.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [
            (Phase::Fetch, true, false),
            (Phase::Warm, true, false),
            (Phase::Check, false, false)
        ]
    );
    assert!(!r.here.prepares("w1"));
}

#[cfg(unix)]
#[test]
fn a_pass_with_excused_tests_is_not_saved_as_a_plain_one() {
    let r = rig("here-named");
    r.item("w1");
    *r.sandbox.excused.lock().unwrap() = vec!["net::port".into()];
    let (_, placed) = r.fleet(false);
    placed.check(request(vec![CheckKind::Full])).unwrap();
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
    assert_eq!(rows[0].state, "passed_excused");
}

#[cfg(unix)]
#[test]
fn a_result_far_longer_than_the_kept_output_is_read_whole() {
    let r = rig("here-long-result");
    r.item("w1");
    let names: Vec<String> = (0..2_000)
        .map(|n| format!("t{n:04}::{}", "p".repeat(80)))
        .collect();
    *r.sandbox.excused.lock().unwrap() = names.clone();
    let out = r.here.check(request(vec![CheckKind::Full])).unwrap();
    let ChecksResult::Completed { result, .. } = out else {
        panic!("{out:?}")
    };
    assert_eq!(result.steps[0].excused, names);
}

#[cfg(unix)]
#[test]
fn a_result_that_points_elsewhere_is_never_read() {
    let r = rig("here-link-result");
    r.item("w1");
    let away = r.dir.join("result");
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            std::fs::write(&away, "").unwrap();
            let result = run.folder.join("out").join(RESULT_FILE);
            std::os::unix::fs::symlink(&away, result).unwrap();
        }
    }));
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, "bad_result");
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

#[cfg(unix)]
#[test]
fn the_check_runs_the_shared_runner_softly_with_half_the_cores() {
    let r = rig("here-argv");
    r.item("w1");
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    let runs = r.sandbox.runs.lock().unwrap();
    assert_eq!(
        runs.iter().map(|r| r.0).collect::<Vec<_>>(),
        [Phase::Fetch, Phase::Warm, Phase::Check]
    );
    let (_, _, fetch, fetch_writes, _) = &runs[0];
    let (_, job, check, writes, limit) = &runs[2];
    assert_eq!(fetch[6], "fetch");
    assert_eq!(check[6], "check");
    assert_eq!(check[5], job.join(RUN_HERE_FILE).to_string_lossy());
    assert_eq!(check[..3], [NICE, "-n", "10"]);
    let at = check.iter().position(|a| a == "--jobs").unwrap();
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    assert_eq!(check[at + 1], (cores / 2).max(1).to_string());
    let at = check.iter().position(|a| a == "--known").unwrap();
    assert_eq!(check[at + 1], r.root.join("known").to_string_lossy());
    assert!(OWN_FOLDERS.contains(&"known"));
    assert_eq!(fetch_writes, &[r.root.join("cache")]);
    assert!(writes.is_empty());
    let most = 3 * (60 * SLOW_TIMES + STAGE_S) + STAGE_S + WAIT_GRACE_S;
    assert_eq!(*limit, Duration::from_secs(most));
    assert!(RUN_HERE.contains("class Box"));
}

#[cfg(unix)]
#[test]
fn every_run_has_a_new_folder_that_nobody_can_name_before() {
    let r = rig("here-clean");
    r.item("w1");
    for attempt in 1..=2 {
        let mut wanted = request(vec![CheckKind::Full]);
        wanted.attempt = attempt;
        r.here.check(wanted).unwrap();
        assert!(r.left("jobs").is_empty());
    }
    let folders: std::collections::BTreeSet<PathBuf> = r
        .sandbox
        .runs
        .lock()
        .unwrap()
        .iter()
        .map(|run| run.1.clone())
        .collect();
    assert_eq!(folders.len(), 2);
    for folder in folders {
        assert_eq!(folder.parent().unwrap(), r.root.join("jobs"));
        assert!(named(&folder).len() >= 32);
    }
    std::fs::create_dir_all(r.root.join("jobs/crashed/work/repo")).unwrap();
    r.here.tidy(1_000);
    assert!(r.left("jobs").is_empty());
}

#[cfg(unix)]
#[test]
fn every_run_has_a_short_folder_of_its_own_and_a_crash_leaves_none() {
    let r = rig("here-short-own");
    r.item("w1");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        let at = run.argv.iter().position(|a| a == "--short").unwrap();
        let short = PathBuf::from(&run.argv[at + 1]);
        assert!(short.is_dir());
        kept.lock().unwrap().push(short);
    }));
    for attempt in 1..=2 {
        let mut wanted = request(vec![CheckKind::Full]);
        wanted.attempt = attempt;
        r.here.check(wanted).unwrap();
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 6);
    assert!(seen[0] == seen[2] && seen[3] == seen[5] && seen[2] != seen[3]);
    assert!(seen.iter().all(|short| !short.exists()));
    assert!(r.left("short").is_empty());
    let (left, other) = (r.dir.join("nl-0123456789ab"), r.dir.join("nl-ba9876543210"));
    for folder in [&left, &other] {
        std::fs::create_dir(folder).unwrap();
    }
    std::fs::write(r.root.join("short/nl-0123456789ab"), "").unwrap();
    r.here.tidy(1_000);
    assert!(!left.exists() && other.exists());
    assert!(r.left("short").is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_a_run_left_behind_is_removed_and_what_it_points_to_stays() {
    let r = rig("here-left-link");
    r.item("w1");
    let away = r.dir.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("kept"), "x").unwrap();
    let to = away.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            std::os::unix::fs::symlink(&to, run.folder.join("more")).unwrap();
        }
    }));
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    assert!(r.left("jobs").is_empty());
    assert!(away.join("kept").exists());
}

#[cfg(unix)]
#[test]
fn no_check_starts_while_a_folder_of_an_earlier_one_can_not_be_removed() {
    use std::os::unix::fs::PermissionsExt;
    let r = rig("here-stays");
    r.item("w1");
    let jobs = r.root.join("jobs");
    std::fs::create_dir_all(jobs.join("old")).unwrap();
    let mode = |bits| std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(bits));
    mode(0o500).unwrap();
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, LEFTOVER);
    assert!(r.sandbox.runs.lock().unwrap().is_empty());
    mode(0o700).unwrap();
    r.sandbox.left.store(1, Ordering::SeqCst);
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, LEFTOVER);
    r.sandbox.left.store(0, Ordering::SeqCst);
    r.here.check(request(vec![CheckKind::Full])).unwrap();
}

#[test]
fn a_built_base_is_kept_for_seven_days_and_only_the_two_newest() {
    let r = rig("here-warm");
    let now = 100 * WARM_KEPT_MS;
    let at = |ms: i64| std::time::UNIX_EPOCH + Duration::from_millis(ms as u64);
    for (name, made) in [("a", now), ("b", now - 1), ("c", now - 2), (".cut", now)] {
        let folder = r.root.join("warm").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let file = std::fs::File::create(folder.join(WARM_FILE)).unwrap();
        file.set_modified(at(made)).unwrap();
    }
    std::fs::create_dir_all(r.root.join("build/w1/target")).unwrap();
    r.here.tidy(now);
    let mut left = r.left("warm");
    left.sort();
    assert_eq!(left, ["a", "b"]);
    assert!(!r.root.join("build").exists());
    r.here.tidy(now - 1 + WARM_KEPT_MS);
    assert_eq!(r.left("warm"), ["a"]);
    r.here.tidy(now + WARM_KEPT_MS);
    assert!(r.left("warm").is_empty());
}

#[cfg(unix)]
#[test]
fn a_built_base_goes_first_when_the_disk_is_full() {
    struct Tight(PathBuf);
    impl Room for Tight {
        fn short(&self, _at: &Path) -> Option<Short> {
            self.0.exists().then_some(Short::Disk)
        }
    }
    let r = rig("here-tight");
    r.item("w1");
    let built = r.root.join("warm/one");
    std::fs::create_dir_all(&built).unwrap();
    std::fs::write(built.join(WARM_FILE), "{}").unwrap();
    let here = MacChecks::new(HereParts {
        store: r.store.clone(),
        outputs: r.outputs.clone(),
        bundler: Arc::new(FakeBundler),
        sandbox: r.sandbox.clone(),
        room: Arc::new(Tight(built.clone())),
        root: r.root.clone(),
        short: r.dir.clone(),
        home: r.dir.join("home"),
        now: Arc::new(|| 1_000),
    });
    let out = here.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(place_of(&out), "this Mac");
    assert!(!built.exists());
}

#[cfg(unix)]
#[test]
fn a_built_base_stays_while_the_disk_has_room_for_a_check() {
    struct Built;
    impl Room for Built {
        fn short(&self, _at: &Path) -> Option<Short> {
            Some(Short::Disk)
        }
        fn full_once_built(&self, _at: &Path) -> bool {
            false
        }
    }
    let r = rig("here-stays");
    r.item("w1");
    let here = MacChecks::new(HereParts {
        store: r.store.clone(),
        outputs: r.outputs.clone(),
        bundler: Arc::new(FakeBundler),
        sandbox: r.sandbox.clone(),
        room: Arc::new(Built),
        root: r.root.clone(),
        short: r.dir.clone(),
        home: r.dir.join("home"),
        now: Arc::new(|| 1_000),
    });
    let full = || here.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(full(), ChecksResult::Short(Short::Disk));
    let built = r.root.join("warm/one");
    std::fs::create_dir_all(&built).unwrap();
    std::fs::write(built.join(WARM_FILE), "{}").unwrap();
    assert_eq!(place_of(&full()), "this Mac");
    assert!(built.exists());
}

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn a_disk_the_base_filled_stops_the_check_before_it_runs() {
    let r = rig("here-short-after");
    r.item("w1");
    let room = r.room.clone();
    for (phase, short, runs) in [
        (Phase::Warm, Short::Disk, 2),
        (Phase::Warm, Short::Memory, 3),
        (Phase::Check, Short::Disk, 3),
    ] {
        *r.room.0.lock().unwrap() = None;
        r.sandbox.runs.lock().unwrap().clear();
        let filled = room.clone();
        *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
            if run.phase == phase {
                *filled.0.lock().unwrap() = Some(short);
            }
        }));
        let ran = r.here.check(request(vec![CheckKind::Full]));
        assert_eq!(r.sandbox.runs.lock().unwrap().len(), runs, "{short:?}");
        match ran {
            Err(failed) => assert_eq!((runs, failed.reason), (2, DISK_FULL)),
            Ok(done) => assert_eq!((runs, place_of(&done)), (3, "this Mac")),
        }
        assert!(r.left("jobs").is_empty());
    }
}

#[test]
fn short_means_under_thirty_five_gigabytes_or_nearly_all_memory_used() {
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
    assert_eq!(short_of(space(34), load(100)), Some(Short::Disk));
    assert_eq!(short_of(space(35), load(100)), None);
    assert_eq!(short_of(space(35), load(850)), Some(Short::Memory));
    assert_eq!(short_of(space(35), load(849)), None);
    assert_eq!(short_of(space(30), load(850)), Some(Short::Memory));
    assert_eq!(short_of(None, None), None);
    assert!(full_once_built(space(23)));
    assert!(!full_once_built(space(24)));
    assert!(!full_once_built(None));
}

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn a_runner_that_ends_badly_or_late_is_a_failure_with_its_reason() {
    let (full, base) = (slow_here("full"), slow_here("base"));
    for (phase, verdict, exit, reason, state) in [
        (Phase::Check, Verdict::Timeout, None, full, "timeout"),
        (Phase::Check, Verdict::Fail, Some(1), RUNNER_ERROR, "failed"),
        (Phase::Check, Verdict::Error, None, RUNNER_ERROR, "failed"),
        (Phase::Warm, Verdict::Timeout, None, base, "timeout"),
        (Phase::Warm, Verdict::Fail, Some(LATE), base, "timeout"),
        (Phase::Fetch, Verdict::Fail, Some(1), FETCH_FAILED, "failed"),
    ] {
        let r = rig("here-bad");
        r.item("w1");
        r.sandbox.fails.lock().unwrap().push((phase, verdict, exit));
        let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
        assert_eq!(failed.reason, reason);
        let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
        assert_eq!(rows[0].state, state);
        assert!(r.left("jobs").is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_check_here_gets_all_its_time_in_one_try() {
    let r = rig("here-slow");
    r.item("w1");
    *r.sandbox.result.lock().unwrap() = Some(CheckResult::Timeout);
    let usual = request(vec![CheckKind::Full]);
    let mut longest = request(vec![CheckKind::Full]);
    longest.attempt = 2;
    longest.manifest.timeout_s = MAX_TIMEOUT_S;
    let times = Arc::new(Mutex::new(Vec::new()));
    let seen = times.clone();
    *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
        if run.phase == Phase::Check {
            let text = std::fs::read(run.folder.join("check.json")).unwrap();
            let manifest: CheckV1 = serde_json::from_slice(&text).unwrap();
            seen.lock().unwrap().push(manifest.timeout_s);
        }
    }));
    for wanted in [usual, longest] {
        let failed = r.here.check(wanted).unwrap_err();
        assert_eq!(failed.reason, slow_here("full"));
    }
    assert_eq!(*times.lock().unwrap(), [60 * SLOW_TIMES, MAX_TIMEOUT_S]);
}

#[cfg(unix)]
#[test]
fn a_base_that_does_not_build_ahead_does_not_stop_the_check() {
    let r = rig("here-cold");
    r.item("w1");
    let cold = (Phase::Warm, Verdict::Fail, Some(1));
    r.sandbox.fails.lock().unwrap().push(cold);
    let out = r.here.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(place_of(&out), "this Mac");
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
    let fetch = fence(&home, &data, &root);
    for name in [
        ".ssh",
        ".aws",
        "code",
        ".claude",
        ".codex",
        ".gemini",
        "Library",
        ".cargo/credentials.toml",
    ] {
        assert!(fetch.contains(&home.join(name)), "{name}");
    }
    assert!(fetch.contains(&data));
    for name in [".cargo", ".cargo/bin", ".cargo/registry", ".rustup", "work"] {
        assert!(!fetch.contains(&home.join(name)), "{name}");
    }
}

#[test]
fn what_this_mac_lacks_is_named() {
    let dir = temp("here-lacks");
    let (one, two) = (dir.join("one"), dir.join("two"));
    std::fs::create_dir_all(one.join("bin/git")).unwrap();
    std::fs::create_dir_all(two.join("bin")).unwrap();
    std::fs::write(two.join("bin/cargo"), "").unwrap();
    let roots = [one, two];
    assert_eq!(
        lacking(&["cargo", "git", "clang"], &roots),
        ["git", "clang"]
    );
    assert_eq!(lacking(&["cargo"], &roots), Vec::<&str>::new());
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
