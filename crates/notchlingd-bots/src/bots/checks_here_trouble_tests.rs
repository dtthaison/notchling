use super::*;
use notchling_work::bots::outputs::OutputQuery;

impl Rig {
    fn says(&self, phase: Phase, verdict: Verdict, exit: Option<i32>, said: &str) {
        *self.sandbox.said.lock().unwrap() = said.into();
        *self.sandbox.fails.lock().unwrap() = vec![(phase, verdict, exit)];
    }

    fn phases(&self) -> Vec<Phase> {
        let runs = self.sandbox.runs.lock().unwrap();
        runs.iter().map(|run| run.0).collect()
    }

    fn logs(&self) -> Vec<(String, String)> {
        let query = OutputQuery {
            item: Some("w1".into()),
            limit: 50,
            ..OutputQuery::default()
        };
        let rows = self.store.outputs(&query).unwrap();
        let read = |sha: &str| String::from_utf8(self.outputs.read(sha).unwrap()).unwrap();
        rows.iter()
            .map(|row| (row.name.clone().unwrap(), read(&row.sha)))
            .collect()
    }

    fn step_named(&self, name: &'static str, times: usize) {
        let left = AtomicUsize::new(times);
        *self.sandbox.steps.lock().unwrap() = Some(Box::new(move |run, manifest| {
            if left.load(Ordering::SeqCst) == 0 {
                return None;
            }
            left.fetch_sub(1, Ordering::SeqCst);
            let log = format!("{name}.log");
            std::fs::write(run.folder.join("out").join(&log), "what it said").unwrap();
            Some(json!({"job": manifest.job, "sha": manifest.sha, "steps": [
                {"name": name, "result": "fail", "ms": 5, "log": log}
            ]}))
        }));
    }
}

struct Lacks(&'static str);

impl Checks for Lacks {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        let named = |name| json!({"name": name, "result": "fail", "ms": 5, "log": "x.log"});
        let steps: Vec<_> = self.0.split(' ').map(named).collect();
        let sha = &request.manifest.sha;
        let doc = json!({"job": request.manifest.job, "sha": sha, "steps": steps});
        Ok(ChecksResult::Completed {
            node: "w1".into(),
            result: serde_json::from_value(doc).unwrap(),
            outputs: Vec::new(),
        })
    }
}

fn after_a_machine_that_lacks(what: &'static str, r: &Rig) -> PlacedChecks {
    PlacedChecks::new(Arc::new(Lacks(what)), r.here.clone())
}

#[cfg(unix)]
#[test]
fn this_mac_takes_the_check_of_a_machine_whose_package_cache_is_old() {
    let r = rig("here-old-cache");
    r.item("w1");
    let placed = after_a_machine_that_lacks("needs_network", &r);
    let out = placed.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(place_of(&out), "this Mac");
}

#[test]
fn an_old_cache_waits_where_this_mac_cant_help_and_a_changed_lock_file_ends() {
    let r = rig("here-old-cache-away");
    r.sandbox.away.store(true, Ordering::SeqCst);
    let placed = after_a_machine_that_lacks("needs_network", &r);
    let same = request(vec![CheckKind::Full]);
    assert_eq!(placed.check(same.clone()).unwrap_err().reason, OLD_CACHE);
    let mut edits = same.clone();
    edits.clone = r.dir.join("edits-the-lock");
    assert_eq!(place_of(&placed.check(edits).unwrap()), "w1");
    let mut only = same.clone();
    only.only = Some("w1".into());
    assert_eq!(place_of(&placed.check(only).unwrap()), "w1");
    let other = after_a_machine_that_lacks("head_moved", &r);
    assert_eq!(place_of(&other.check(same).unwrap()), "w1");
    assert!(r.phases().is_empty());
}

#[test]
fn only_the_lock_file_of_the_packages_a_machine_lacks_ends_the_build() {
    use notchling_work::bots::proof::TestKind::{self, Cargo, Python};
    use CheckKind::{Flutter, Full, ReproBranch, ReproMain};
    let r = rig("here-old-cache-kinds");
    r.sandbox.away.store(true, Ordering::SeqCst);
    let ends = |said: &'static str, kinds: &[CheckKind], test: TestKind, edits: &str| {
        let mut asked = request(kinds.to_vec());
        asked.clone = r.dir.join(edits);
        if let Some(own) = &mut asked.manifest.test {
            own.kind = test;
        }
        match after_a_machine_that_lacks(said, &r).check(asked) {
            Ok(out) => place_of(&out) == "w1",
            Err(failed) => {
                assert_eq!(failed.reason, OLD_CACHE);
                false
            }
        }
    };
    let (rust, phone) = ("edits-the-lock", "edits-the-pub-lock");
    let (first, later) = ("needs_network", "full needs_network");
    let repro = [ReproMain, ReproBranch];
    let both = [Full, Flutter];
    for (said, kinds, test, edits, expected) in [
        (first, &[Full][..], Cargo, rust, true),
        (first, &[Full], Cargo, phone, false),
        (first, &repro, Cargo, rust, true),
        (first, &repro, Cargo, phone, false),
        (first, &repro, TestKind::Flutter, rust, false),
        (first, &repro, TestKind::Flutter, phone, true),
        (first, &repro, Python, rust, true),
        (first, &repro, Python, phone, true),
        (first, &both, Cargo, rust, true),
        (first, &both, Cargo, phone, true),
        (later, &both, Cargo, rust, false),
        (later, &both, Cargo, phone, true),
    ] {
        let ended = ends(said, kinds, test, edits);
        assert_eq!(ended, expected, "{said} {kinds:?} {test:?} {edits}");
    }
}

#[cfg(unix)]
#[test]
fn a_failed_fetch_keeps_what_it_said_and_only_an_unreachable_registry_is_no_network() {
    use Verdict::{Error, Fail, Timeout};
    for (verdict, said, reason) in [
        (Fail, "no route\noffline\n", NEEDS_NETWORK),
        (Fail, "no such crate\nprefetch_failed\n", FETCH_FAILED),
        (Fail, "slow\ntimeout\n", FETCH_FAILED),
        (Timeout, "slow", FETCH_FAILED),
        (Fail, "disk_full\n", DISK_FULL),
        (Fail, "bad block\nrunner_error\n", RUNNER_ERROR),
        (Error, "offline", RUNNER_ERROR),
    ] {
        let r = rig("here-fetch");
        r.item("w1");
        r.says(Phase::Fetch, verdict, Some(1), said);
        let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
        assert_eq!(failed.reason, reason, "{said}");
        assert_eq!(r.phases(), [Phase::Fetch]);
        assert_eq!(r.logs(), [("fetch.log".to_string(), said.to_string())]);
        let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 5).unwrap();
        assert_eq!(
            (rows[0].state.as_str(), rows[0].outputs.len()),
            ("failed", 1)
        );
    }
}

#[cfg(unix)]
#[test]
fn a_base_that_fills_the_disk_or_never_ends_stops_the_check() {
    for (exit, said, reason) in [
        (LATE, "timeout\n", slow_here("base")),
        (1, "disk_full\n", DISK_FULL),
        (1, "too_big\n", TOO_BIG_HERE),
    ] {
        let r = rig("here-base");
        r.item("w1");
        r.says(Phase::Warm, Verdict::Fail, Some(exit), said);
        let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
        assert_eq!(failed.reason, reason);
        assert_eq!(r.phases(), [Phase::Fetch, Phase::Warm]);
        assert_eq!(r.logs()[0].0, "warm.log");
    }
}

#[cfg(unix)]
#[test]
fn a_base_this_mac_cant_prepare_is_rebuilt_once_and_never_checked_on() {
    use Phase::{Fetch, Warm};
    for (verdict, said) in [
        (Verdict::Fail, "it stays\nrunner_error\n"),
        (Verdict::Error, "no such program"),
    ] {
        let r = rig("here-unprepared");
        r.item("w1");
        let built = r.root.join("warm/one");
        std::fs::create_dir_all(&built).unwrap();
        std::fs::write(built.join(WARM_FILE), "{}").unwrap();
        r.says(Warm, verdict, Some(1), said);
        let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
        assert_eq!(failed.reason, RUNNER_ERROR, "{said}");
        assert_eq!(r.phases(), [Fetch, Warm, Fetch, Warm], "{said}");
        assert!(!built.exists(), "{said}");
        assert_eq!(r.logs(), [("warm.log".to_string(), said.to_string())]);
    }
}

#[cfg(unix)]
#[test]
fn a_base_that_does_not_compile_still_lets_the_check_run() {
    let r = rig("here-unbuilt");
    r.item("w1");
    r.says(Phase::Warm, Verdict::Fail, Some(1), "error\nbase_unbuilt\n");
    r.here.check(request(vec![CheckKind::Full])).unwrap();
    assert_eq!(r.phases(), [Phase::Fetch, Phase::Warm, Phase::Check]);
}

#[cfg(unix)]
#[test]
fn a_disk_that_fills_during_the_check_is_named() {
    let r = rig("here-filled");
    r.item("w1");
    r.says(Phase::Check, Verdict::Fail, Some(1), "disk_full\n");
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, DISK_FULL);
}

#[cfg(unix)]
#[test]
fn the_step_that_ran_out_of_time_twice_is_named_and_its_log_kept() {
    let r = rig("here-named-step");
    r.item("w1");
    *r.sandbox.result.lock().unwrap() = Some(CheckResult::Timeout);
    let failed = r.here.check(request(vec![CheckKind::Docs])).unwrap_err();
    assert_eq!(failed.reason, slow_here("docs"));
    assert_eq!(r.logs(), [("docs.log".to_string(), "the log".to_string())]);
}

#[cfg(unix)]
#[test]
fn a_damaged_base_is_thrown_away_once_and_then_the_mac_is_to_blame() {
    for (times, blamed) in [(1, false), (2, true)] {
        let r = rig("here-damaged");
        r.item("w1");
        r.step_named("warm_damaged", times);
        let built = r.root.join("warm/one");
        std::fs::create_dir_all(&built).unwrap();
        std::fs::write(built.join(WARM_FILE), "{}").unwrap();
        let there = Arc::new(Mutex::new(Vec::new()));
        let (seen, at) = (there.clone(), built.clone());
        *r.sandbox.hook.lock().unwrap() = Some(Box::new(move |run| {
            if run.phase == Phase::Warm {
                seen.lock().unwrap().push(at.exists());
            }
        }));
        let out = r.here.check(request(vec![CheckKind::Full]));
        assert_eq!(*there.lock().unwrap(), [true, false]);
        match out {
            Ok(out) => assert!(!blamed && place_of(&out) == "this Mac"),
            Err(failed) => {
                assert!(blamed);
                assert_eq!(failed.reason, RUNNER_ERROR);
                let said = ("warm_damaged.log".to_string(), "what it said".to_string());
                assert_eq!(r.logs(), [said]);
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_checks_folder_that_is_a_link_is_left_alone_with_all_it_points_to() {
    let r = rig("here-linked-root");
    r.item("w1");
    let away = r.dir.join("away");
    let kept = [
        "jobs/one/file",
        "warm/one/file",
        "cache/one/file",
        "build/file",
    ];
    for name in kept {
        let file = away.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    std::os::unix::fs::symlink(&away, &r.root).unwrap();
    r.here.tidy(1_000);
    let failed = r.here.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(failed.reason, "scratch_failed");
    for name in kept {
        assert!(away.join(name).is_file(), "{name}");
    }

    let r = rig("here-linked-part");
    let away = r.dir.join("away");
    for name in OWN_FOLDERS {
        std::fs::create_dir_all(away.join(name).join("one")).unwrap();
        std::fs::create_dir_all(&r.root).unwrap();
        std::os::unix::fs::symlink(away.join(name), r.root.join(name)).unwrap();
    }
    r.here.tidy(1_000);
    for name in OWN_FOLDERS {
        assert!(away.join(name).join("one").is_dir(), "{name}");
        assert!(!r.root.join(name).is_symlink(), "{name}");
    }
}

#[test]
fn the_fence_opens_only_its_own_folder_in_the_library() {
    let dir = temp("here-library");
    let home = dir.join("home");
    let caches = home.join("Library/Caches");
    let root = caches.join("Notchling/checks-1");
    let shut = [
        home.join("Library/Keychains"),
        home.join("Library/Application Support"),
        caches.join("Other"),
        caches.join("Notchling/pages"),
        home.join("Documents"),
        home.join(".ssh"),
    ];
    for folder in shut.iter().chain([&root]) {
        std::fs::create_dir_all(folder).unwrap();
    }
    let denied = fence(&home, &dir.join("data"), &root);
    for folder in &shut {
        assert!(denied.contains(folder), "{folder:?}");
    }
    assert!(!denied.iter().any(|p| root.starts_with(p)), "{denied:?}");
}
