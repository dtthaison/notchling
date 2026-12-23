use super::*;
use std::collections::HashSet;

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

struct Rig {
    data: tempfile::TempDir,
    root: tempfile::TempDir,
    trees: tempfile::TempDir,
}

fn rig() -> Rig {
    Rig {
        data: tempfile::tempdir().unwrap(),
        root: tempfile::tempdir().unwrap(),
        trees: tempfile::tempdir().unwrap(),
    }
}

impl Rig {
    fn add(&self, name: &str, branch: Option<&str>, at: i64, bytes: usize, tree: bool) -> PathBuf {
        let target = self.root.path().join(name);
        std::fs::create_dir_all(target.join("debug")).unwrap();
        std::fs::write(target.join("debug/big"), vec![7u8; bytes]).unwrap();
        let worktree = self.trees.path().join(name);
        if tree {
            std::fs::create_dir_all(&worktree).unwrap();
        }
        assert!(write(
            self.data.path(),
            &Recorded {
                target: target.to_string_lossy().into_owned(),
                worktree: worktree.to_string_lossy().into_owned(),
                branch: branch.map(str::to_string),
                recorded_ms: at,
                jobs: Vec::new(),
            }
        ));
        target
    }

    fn list(&self, merged: &[&'static str], alive: &[u32]) -> Vec<Entry> {
        list(
            self.data.path(),
            self.root.path(),
            &Branches(merged.iter().copied().collect()),
            &Alive(alive.iter().copied().collect()),
        )
    }
}

#[test]
fn folders_are_listed_oldest_first_with_the_reason_each_can_go_or_stays() {
    let rig = rig();
    rig.add("c-open", Some("agent/c"), 30, 4096, true);
    rig.add("a-gone", Some("agent/a"), 10, 4096, false);
    rig.add("b-merged", Some("agent/b"), 20, 4096, true);
    rig.add("d-none", None, 40, 4096, true);
    let found = rig.list(&["agent/b"], &[]);
    let seen: Vec<(&str, Why)> = found
        .iter()
        .map(|e| {
            (
                Path::new(&e.record.target)
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                e.why,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("a-gone", Why::Gone),
            ("b-merged", Why::Merged),
            ("c-open", Why::Open),
            ("d-none", Why::Unknown),
        ]
    );
    assert!(found.iter().all(|e| e.size >= 4096));
}

#[test]
fn a_folder_a_running_job_uses_is_never_marked() {
    let rig = rig();
    let target = rig.add("busy", Some("agent/x"), 1, 10, false);
    let mut record = read_all(rig.data.path()).remove(0);
    record.jobs = vec![Job {
        pid: 41,
        start: Some(5),
    }];
    assert!(write(rig.data.path(), &record));
    assert_eq!(rig.list(&["agent/x"], &[41])[0].why, Why::Running);
    assert_eq!(rig.list(&["agent/x"], &[])[0].why, Why::Gone);
    assert!(target.is_dir());
}

#[test]
fn only_marked_folders_are_deleted_and_their_records_go() {
    let rig = rig();
    let gone = rig.add("a-gone", Some("agent/a"), 1, 10, false);
    let merged = rig.add("b-merged", Some("agent/b"), 2, 10, true);
    let open = rig.add("c-open", Some("agent/c"), 3, 10, true);
    let found = rig.list(&["agent/b"], &[]);
    let freed: Vec<bool> = found
        .iter()
        .map(|e| remove(rig.data.path(), rig.root.path(), e))
        .collect();
    assert_eq!(freed, [true, true, false]);
    assert!(!gone.exists() && !merged.exists());
    assert!(open.is_dir());
    let left = read_all(rig.data.path());
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].target, open.to_string_lossy());
}

#[test]
fn a_record_that_points_outside_the_root_is_ignored_and_never_deleted() {
    let rig = rig();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("keep"), b"x").unwrap();
    assert!(write(
        rig.data.path(),
        &Recorded {
            target: outside.path().to_string_lossy().into_owned(),
            worktree: "/nowhere".into(),
            branch: None,
            recorded_ms: 1,
            jobs: Vec::new(),
        }
    ));
    assert!(rig.list(&[], &[]).is_empty());
    let forged = Entry {
        record: read_all(rig.data.path()).remove(0),
        size: 1,
        why: Why::Gone,
    };
    assert!(!remove(rig.data.path(), rig.root.path(), &forged));
    assert!(outside.path().join("keep").is_file());
}

#[test]
fn a_record_whose_folder_is_already_gone_is_dropped() {
    let rig = rig();
    let target = rig.add("old", Some("agent/o"), 1, 10, true);
    std::fs::remove_dir_all(&target).unwrap();
    assert!(rig.list(&[], &[]).is_empty());
    assert!(read_all(rig.data.path()).is_empty());
}

#[test]
fn starting_a_job_records_the_folder_and_keeps_other_live_jobs() {
    let rig = rig();
    let tree = rig.trees.path().join("work");
    std::fs::create_dir_all(tree.join(".git")).unwrap();
    std::fs::write(tree.join(".git/HEAD"), "ref: refs/heads/agent/work\n").unwrap();
    std::fs::write(tree.join("Cargo.toml"), "[package]\n").unwrap();
    let procs = Alive([7, 8].into_iter().collect());
    assert!(note_start(
        rig.data.path(),
        &tree,
        100,
        7,
        rig.root.path(),
        &procs
    ));
    assert!(note_start(
        rig.data.path(),
        &tree,
        200,
        8,
        rig.root.path(),
        &procs
    ));
    let all = read_all(rig.data.path());
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].branch.as_deref(), Some("agent/work"));
    assert_eq!(all[0].recorded_ms, 200);
    assert!(Path::new(&all[0].target).starts_with(rig.root.path()));
    let pids: Vec<u32> = all[0].jobs.iter().map(|j| j.pid).collect();
    assert_eq!(pids, [7, 8]);
    assert_eq!(running_jobs(rig.data.path(), &procs), [7, 8]);
    assert!(running_jobs(rig.data.path(), &Alive(HashSet::new())).is_empty());
}

#[test]
fn a_record_whose_folder_does_not_exist_yet_is_kept_while_its_job_lives() {
    let rig = rig();
    let target = rig.add("fresh", Some("agent/f"), 1, 10, true);
    let mut record = read_all(rig.data.path()).remove(0);
    record.jobs = vec![Job {
        pid: 41,
        start: Some(5),
    }];
    assert!(write(rig.data.path(), &record));
    std::fs::remove_dir_all(&target).unwrap();
    assert!(rig.list(&[], &[41]).is_empty());
    assert_eq!(read_all(rig.data.path()).len(), 1);
    assert_eq!(running_jobs(rig.data.path(), &Alive([41].into())), [41]);
    assert!(rig.list(&[], &[]).is_empty());
    assert!(read_all(rig.data.path()).is_empty());
}

#[test]
fn a_platform_that_cannot_read_start_times_never_calls_a_job_dead() {
    let job = Job {
        pid: 9,
        start: None,
    };
    assert!(same_process(false, None, &job));
    assert!(!same_process(true, None, &job));
    assert!(same_process(
        true,
        Some(4),
        &Job {
            pid: 9,
            start: Some(4)
        }
    ));
    assert!(!same_process(
        true,
        Some(5),
        &Job {
            pid: 9,
            start: Some(4)
        }
    ));
}

fn git_in(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

#[test]
fn a_lane_branch_with_uncommitted_work_is_not_merged_but_a_clean_one_is() {
    let tree = tempfile::tempdir().unwrap();
    let at = tree.path();
    git_in(at, &["init", "-q"]);
    std::fs::write(at.join("a"), "1").unwrap();
    git_in(at, &["add", "."]);
    git_in(at, &["commit", "-q", "-m", "one"]);
    git_in(at, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git_in(at, &["checkout", "-q", "-b", "agent/foo"]);
    assert!(GitMerged.merged(at, "agent/foo"));
    std::fs::write(at.join("a"), "2").unwrap();
    assert!(!GitMerged.merged(at, "agent/foo"));
    git_in(at, &["checkout", "-q", "--", "a"]);
    std::fs::write(at.join("new"), "x").unwrap();
    assert!(!GitMerged.merged(at, "agent/foo"));
}

#[test]
fn a_folder_that_is_not_a_cargo_project_records_nothing() {
    let rig = rig();
    let plain = rig.trees.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let procs = Alive(HashSet::new());
    assert!(!note_start(
        rig.data.path(),
        &plain,
        1,
        1,
        rig.root.path(),
        &procs
    ));
    assert!(read_all(rig.data.path()).is_empty());
}

#[test]
fn a_linked_worktrees_branch_is_read_from_its_git_file() {
    let rig = rig();
    let admin = rig.trees.path().join("admin");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/agent/linked\n").unwrap();
    let tree = rig.trees.path().join("linked");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    assert_eq!(branch_of(&tree).as_deref(), Some("agent/linked"));
    std::fs::write(admin.join("HEAD"), "0123abcd\n").unwrap();
    assert_eq!(branch_of(&tree), None);
}

#[test]
fn sizes_read_in_gigabytes_with_one_decimal() {
    assert_eq!(size_text(0), "0.0");
    assert_eq!(size_text(3_400_000_000), "3.4");
    assert_eq!(size_text(12_999_999_999), "12.9");
}
