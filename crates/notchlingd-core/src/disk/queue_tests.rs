use super::*;
use crate::disk::folders::{Job, Recorded};
use crate::disk::{Space, GB};
use notchling_engine::settings::keys::{DISK_MAX_BUILD_FOLDERS, DISK_MIN_FREE_FOR_WRITE};
use notchling_engine::settings::Settings;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Mutex;

struct Free(Mutex<Vec<Option<u64>>>);

impl Free {
    fn of(list: &[Option<u64>]) -> Free {
        Free(Mutex::new(list.to_vec()))
    }
}

impl FreeSpace for Free {
    fn space(&self, _path: &Path) -> Option<Space> {
        let mut list = self.0.lock().unwrap();
        let next = if list.len() > 1 {
            list.remove(0)
        } else {
            list[0]
        };
        next.map(|gb| Space {
            free: gb * GB,
            total: 500 * GB,
        })
    }
}

struct Alive(HashSet<u32>);

impl Procs for Alive {
    fn alive(&self, job: &Job) -> bool {
        self.0.contains(&job.pid)
    }
}

struct Branches(HashSet<&'static str>);

impl Merged for Branches {
    fn merged(&self, _worktree: &Path, branch: &str) -> bool {
        self.0.contains(branch)
    }
}

struct Ticks<'a> {
    spent: Cell<Duration>,
    seen: RefCell<Vec<bool>>,
    watch: Option<Box<dyn Fn() -> bool + 'a>>,
}

impl Ticks<'_> {
    fn plain() -> Ticks<'static> {
        Ticks {
            spent: Cell::new(Duration::ZERO),
            seen: RefCell::new(Vec::new()),
            watch: None,
        }
    }
}

impl Clock for Ticks<'_> {
    fn elapsed(&self) -> Duration {
        self.spent.get()
    }

    fn sleep(&self, span: Duration) {
        if let Some(watch) = &self.watch {
            self.seen.borrow_mut().push(watch());
        }
        self.spent.set(self.spent.get() + span);
    }
}

struct Rig {
    data: tempfile::TempDir,
    root: tempfile::TempDir,
    trees: tempfile::TempDir,
    settings: PathBuf,
    folder: PathBuf,
}

fn rig() -> Rig {
    let data = tempfile::tempdir().unwrap();
    let trees = tempfile::tempdir().unwrap();
    let folder = trees.path().join("new");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".git"), "gitdir: /elsewhere/.git/worktrees/w\n").unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\n").unwrap();
    let settings = data.path().join("settings.json");
    Rig {
        data,
        root: tempfile::tempdir().unwrap(),
        trees,
        settings,
        folder,
    }
}

impl Rig {
    fn set(&self, key: &str, value: i64) {
        Settings::open(&self.settings)
            .unwrap()
            .set(key, json!(value))
            .unwrap();
    }

    fn add(&self, name: &str, branch: &str, at: i64, tree: bool) -> PathBuf {
        let target = self.root.path().join(name);
        std::fs::create_dir_all(target.join("debug")).unwrap();
        std::fs::write(target.join("debug/big"), b"x").unwrap();
        let worktree = self.trees.path().join(name);
        if tree {
            std::fs::create_dir_all(&worktree).unwrap();
        }
        assert!(folders::write(
            self.data.path(),
            &Recorded {
                target: target.to_string_lossy().into_owned(),
                worktree: worktree.to_string_lossy().into_owned(),
                branch: Some(branch.to_string()),
                recorded_ms: at,
                jobs: Vec::new(),
            }
        ));
        target
    }

    fn blocker(&self, gb: &[Option<u64>], merged: &[&'static str]) -> Option<Blocker> {
        let probe = Free::of(gb);
        let branches = Branches(merged.iter().copied().collect());
        let alive = Alive(HashSet::new());
        Gate {
            data_dir: self.data.path(),
            settings_file: &self.settings,
            probe: &probe,
            merged: &branches,
            procs: &alive,
            root: self.root.path(),
        }
        .blocker(&self.folder)
    }

    fn args(&self, timeout: &str) -> Vec<String> {
        [
            "codex",
            "--write",
            "--folder",
            &self.folder.to_string_lossy(),
            "--timeout",
            timeout,
            "--",
            "build it",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }
}

#[test]
fn too_little_free_space_blocks_with_the_free_and_needed_gb() {
    let rig = rig();
    assert_eq!(
        rig.blocker(&[Some(12)], &[]),
        Some(Blocker::Space {
            free_gb: 12,
            need_gb: 40
        })
    );
    assert_eq!(rig.blocker(&[Some(41)], &[]), None);
}

#[test]
fn the_start_threshold_is_the_setting() {
    let rig = rig();
    rig.set(DISK_MIN_FREE_FOR_WRITE, 10);
    assert_eq!(rig.blocker(&[Some(12)], &[]), None);
    assert_eq!(
        rig.blocker(&[Some(9)], &[]),
        Some(Blocker::Space {
            free_gb: 9,
            need_gb: 10
        })
    );
}

#[test]
fn an_unreadable_disk_does_not_block() {
    let rig = rig();
    assert_eq!(rig.blocker(&[None], &[]), None);
}

#[test]
fn a_write_job_waits_for_space_and_starts_when_it_is_back() {
    let rig = rig();
    let probe = Free::of(&[Some(12), Some(15), Some(45)]);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    let clock = Ticks::plain();
    let mut heard = Vec::new();
    let mut resumed = 0;
    let done = wait_for_room(
        &gate,
        &rig.folder,
        Duration::from_secs(3600),
        &clock,
        &mut |b| heard.push(b.clone()),
        &mut || resumed += 1,
    );
    assert_eq!(done, Ok(()));
    assert_eq!(
        heard,
        vec![
            Blocker::Space {
                free_gb: 12,
                need_gb: 40
            },
            Blocker::Space {
                free_gb: 15,
                need_gb: 40
            }
        ]
    );
    assert_eq!(resumed, 1);
    assert_eq!(clock.elapsed(), POLL * 2);
}

#[test]
fn a_job_with_room_never_waits() {
    let rig = rig();
    let failure = hold_with(&rig, &[Some(80)], "30");
    assert!(failure.is_none());
}

fn hold_with(rig: &Rig, gb: &[Option<u64>], timeout: &str) -> Option<Failure> {
    let probe = Free::of(gb);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    hold(
        &rig.args(timeout),
        rig.trees.path(),
        rig.trees.path(),
        rig.data.path(),
        &gate,
        &Ticks::plain(),
    )
}

#[test]
fn the_deadline_still_ends_the_wait_as_busy_with_a_retry() {
    let rig = rig();
    let failure = hold_with(&rig, &[Some(12)], "30").unwrap();
    assert_eq!(failure.exit, contract::BUSY);
    assert_eq!(failure.code, "busy");
    assert_eq!(failure.retry_after_ms, Some(disk::RETRY_AFTER_MS));
    let human = failure.human.unwrap();
    assert!(human.contains("12 GB"), "{human}");
    assert!(human.contains("40 GB"), "{human}");
    assert!(read_all(rig.data.path(), &|_| true).is_empty());
}

#[test]
fn a_read_only_job_never_waits_or_checks_the_disk() {
    let rig = rig();
    let probe = Free::of(&[Some(1)]);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    let args: Vec<String> = ["codex", "--", "read it"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(hold(
        &args,
        rig.trees.path(),
        rig.trees.path(),
        rig.data.path(),
        &gate,
        &Ticks::plain()
    )
    .is_none());
}

#[test]
fn the_wait_is_posted_while_it_lasts_and_withdrawn_after() {
    let rig = rig();
    let probe = Free::of(&[Some(12), Some(12), Some(60)]);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    let data = rig.data.path().to_path_buf();
    let clock = Ticks {
        spent: Cell::new(Duration::ZERO),
        seen: RefCell::new(Vec::new()),
        watch: Some(Box::new(move || {
            let posted = read_all(&data, &|_| true);
            posted.len() == 1
                && posted[0].free_gb == Some(12)
                && posted[0].need_gb == Some(40)
                && posted[0].text().contains("12 GB")
                && posted[0].row()["state"] == STATE
        })),
    };
    let failure = hold(
        &rig.args("3600"),
        rig.trees.path(),
        rig.trees.path(),
        rig.data.path(),
        &gate,
        &clock,
    );
    assert!(failure.is_none());
    assert_eq!(*clock.seen.borrow(), vec![true, true]);
    assert!(read_all(rig.data.path(), &|_| true).is_empty());
}

#[test]
fn waits_of_dead_jobs_are_dropped() {
    let rig = rig();
    let blocker = Blocker::Folders { count: 5, cap: 5 };
    assert!(post(
        rig.data.path(),
        &Waiting::of(11, "codex", "/a", &blocker)
    ));
    assert!(post(
        rig.data.path(),
        &Waiting::of(22, "claude", "/b", &blocker)
    ));
    let found = read_all(rig.data.path(), &|pid| pid == 22);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].pid, 22);
    assert!(found[0].text().contains("5 in use"), "{}", found[0].text());
    assert_eq!(read_all(rig.data.path(), &|_| true).len(), 1);
}

#[test]
fn under_the_cap_a_new_builder_just_starts() {
    let rig = rig();
    for n in 0..4 {
        rig.add(&format!("t{n}"), "open", n, true);
    }
    assert_eq!(rig.blocker(&[Some(80)], &[]), None);
    assert_eq!(folders::read_all(rig.data.path()).len(), 4);
}

#[test]
fn at_the_cap_with_every_folder_in_use_the_builder_waits() {
    let rig = rig();
    for n in 0..5 {
        rig.add(&format!("t{n}"), "open", n, true);
    }
    assert_eq!(
        rig.blocker(&[Some(80)], &[]),
        Some(Blocker::Folders { count: 5, cap: 5 })
    );
    assert!(rig.root.path().join("t0").is_dir());
}

#[test]
fn at_the_cap_the_oldest_folder_that_can_go_is_cleaned_first() {
    let rig = rig();
    rig.add("t0", "open", 1, true);
    rig.add("t1", "merged-one", 2, true);
    rig.add("t2", "open", 3, false);
    rig.add("t3", "merged-two", 4, true);
    rig.add("t4", "open", 5, true);
    assert_eq!(
        rig.blocker(&[Some(80)], &["merged-one", "merged-two"]),
        None
    );
    assert!(rig.root.path().join("t0").is_dir());
    assert!(!rig.root.path().join("t1").exists());
    assert!(rig.root.path().join("t2").is_dir());
    assert!(rig.root.path().join("t3").is_dir());
    assert!(rig.root.path().join("t4").is_dir());
}

#[test]
fn a_lowered_cap_cleans_until_there_is_room_for_one_more() {
    let rig = rig();
    rig.set(DISK_MAX_BUILD_FOLDERS, 2);
    rig.add("t0", "open", 1, false);
    rig.add("t1", "open", 2, false);
    rig.add("t2", "open", 3, false);
    assert_eq!(rig.blocker(&[Some(80)], &[]), None);
    assert!(!rig.root.path().join("t0").exists());
    assert!(!rig.root.path().join("t1").exists());
    assert!(rig.root.path().join("t2").is_dir());
}

#[test]
fn a_builder_that_already_has_its_folder_is_not_held_by_the_cap() {
    let rig = rig();
    for n in 0..5 {
        rig.add(&format!("t{n}"), "open", n, true);
    }
    let own = build_target::dir_in(rig.root.path(), &rig.folder).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    assert_eq!(rig.blocker(&[Some(80)], &[]), None);
}

#[test]
fn a_folder_that_is_not_a_cargo_project_is_never_held_by_the_cap() {
    let rig = rig();
    for n in 0..5 {
        rig.add(&format!("t{n}"), "open", n, true);
    }
    std::fs::remove_file(rig.folder.join("Cargo.toml")).unwrap();
    assert_eq!(rig.blocker(&[Some(80)], &[]), None);
}

#[test]
fn a_cap_wait_ends_at_the_deadline_with_the_folder_words() {
    let rig = rig();
    for n in 0..5 {
        rig.add(&format!("t{n}"), "open", n, true);
    }
    let failure = hold_with(&rig, &[Some(80)], "20").unwrap();
    assert_eq!(failure.exit, contract::BUSY);
    let human = failure.human.unwrap();
    assert!(human.contains("5 build folders"), "{human}");
}

fn hold_flags(rig: &Rig, gb: &[Option<u64>], extra: &[&str]) -> (Option<Failure>, Duration) {
    let probe = Free::of(gb);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    let mut args = rig.args("30");
    let at = args.len() - 2;
    args.splice(at..at, extra.iter().map(|s| s.to_string()));
    let clock = Ticks::plain();
    let failure = hold(
        &args,
        rig.trees.path(),
        rig.trees.path(),
        rig.data.path(),
        &gate,
        &clock,
    );
    (failure, clock.spent.get())
}

#[test]
fn the_disk_wait_has_its_own_limit_and_ignores_the_jobs_timeout() {
    let rig = rig();
    let (failure, spent) = hold_flags(&rig, &[Some(12)], &[]);
    assert!(failure.is_some());
    assert_eq!(spent, Duration::from_secs(600));
    let (failure, spent) = hold_flags(&rig, &[Some(12)], &["--disk-wait", "45"]);
    assert!(failure.is_some());
    assert_eq!(spent, Duration::from_secs(45));
}

#[test]
fn no_wait_refuses_at_once_without_posting_a_wait() {
    let rig = rig();
    let (failure, spent) = hold_flags(&rig, &[Some(12)], &["--no-wait"]);
    let failure = failure.unwrap();
    assert_eq!(failure.exit, contract::BUSY);
    assert_eq!(failure.retry_after_ms, Some(disk::RETRY_AFTER_MS));
    assert_eq!(spent, Duration::ZERO);
    assert!(read_all(rig.data.path(), &|_| true).is_empty());
    let (failure, spent) = hold_flags(&rig, &[Some(12)], &["--disk-wait", "0"]);
    assert!(failure.is_some());
    assert_eq!(spent, Duration::ZERO);
}

#[test]
fn a_job_that_got_through_holds_its_folder_so_the_next_one_sees_the_cap() {
    let rig = rig();
    rig.set(DISK_MAX_BUILD_FOLDERS, 1);
    let (failure, _) = hold_flags(&rig, &[Some(80)], &[]);
    assert!(failure.is_none());
    let own = build_target::dir_in(rig.root.path(), &rig.folder).unwrap();
    assert!(own.is_dir());
    assert_eq!(folders::read_all(rig.data.path()).len(), 1);
    let other = rig.trees.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join(".git"), "gitdir: /elsewhere/.git/worktrees/o\n").unwrap();
    std::fs::write(other.join("Cargo.toml"), "[package]\n").unwrap();
    let probe = Free::of(&[Some(80)]);
    let branches = Branches(HashSet::new());
    let alive = Alive(HashSet::new());
    let gate = Gate {
        data_dir: rig.data.path(),
        settings_file: &rig.settings,
        probe: &probe,
        merged: &branches,
        procs: &alive,
        root: rig.root.path(),
    };
    assert_eq!(
        gate.blocker(&other),
        Some(Blocker::Folders { count: 1, cap: 1 })
    );
}

#[test]
fn what_a_job_builds_in_its_folder_counts_as_built_by_cargo() {
    let rig = rig();
    let (failure, _) = hold_flags(&rig, &[Some(80)], &[]);
    assert!(failure.is_none());
    let own = build_target::dir_in(rig.root.path(), &rig.folder).unwrap();
    let built = own.join("debug").join("notchling");
    std::fs::create_dir_all(own.join("debug")).unwrap();
    std::fs::write(&built, "").unwrap();
    assert!(notchling_local_api::spawn::in_cargo_target(&built));
}

#[test]
fn the_cap_defaults_to_five_and_is_the_setting() {
    let rig = rig();
    assert_eq!(disk::max_build_folders(&rig.settings), 5);
    rig.set(DISK_MAX_BUILD_FOLDERS, 8);
    assert_eq!(disk::max_build_folders(&rig.settings), 8);
}
