use super::*;
use crate::bots::{BotStore, ItemEvent, Run, State, WorkItem};
use notchling_engine::control::{Command, LaunchError, PtyScript, RealLauncher};

struct InterceptGit<F> {
    real: Arc<dyn Launcher>,
    intercept: F,
}

impl<F> Launcher for InterceptGit<F>
where
    F: Fn(&Command) -> Option<LaunchOutput> + Send + Sync,
{
    fn run(&self, command: &Command, timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        match (self.intercept)(command) {
            Some(output) => Ok(output),
            None => self.real.run(command, timeout),
        }
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        self.real.run_pty(script)
    }
}

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    trees: Worktrees,
    repo: Repo,
}

impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("nl-bot-tree-{}", hex(&random_bytes(10).unwrap())));
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        let launcher =
            Arc::new(RealLauncher::with_claude(PathBuf::new()).with_temp_dir(root.clone()));
        let mut trees = Worktrees::new(&root.join("data"), launcher);
        trees.fixture = Some(source.clone());
        let fixture = Self {
            root,
            source,
            trees,
            repo: Repo::parse("owner/repo").unwrap(),
        };
        fixture.git(&["init", "--template=", "--initial-branch=main"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let git = BotGit {
            home: &self.root,
            launcher: &*self.trees.launcher,
            protocol: "file",
        };
        let mut command = vec![
            "-c",
            "user.name=Test Bot",
            "-c",
            "user.email=bot@example.invalid",
        ];
        command.extend_from_slice(args);
        git.local(&self.source, &command)
            .unwrap_or_else(|| panic!("git {args:?}"))
            .output
            .trim_end_matches(['\r', '\n'])
            .to_string()
    }

    fn commit(&self, text: &str) -> String {
        fs::write(self.source.join("file"), text).unwrap();
        self.git(&["add", "--", "file"]);
        self.git(&["commit", "-m", "fixture"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn prepare(&self, item: &str, base: Option<&str>) -> Result<Worktree, WorktreeError> {
        self.trees
            .prepare("personal", &self.repo, item, base, |_| true)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn worktrees_fetch_main_and_keep_the_original_base_on_retry() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    assert_eq!(a.base, first);
    assert_eq!(
        a.clone,
        f.root.join("data/bots/clones/personal/owner-repo.git")
    );
    assert_eq!(a.root, f.root.join("data/bots/worktrees/w-1"));
    assert_eq!(f.trees.tracked(&a), Some(vec!["file".into()]));

    let second = f.commit("two\n");
    assert_eq!(f.prepare("w-2", None).unwrap().base, second);
    assert_eq!(f.prepare("w-1", Some(&first)).unwrap(), a);
    assert_eq!(f.prepare("w-1", None).unwrap(), a);
    assert_eq!(
        f.prepare("w-1", Some(&second)),
        Err(WorktreeError::Checkout)
    );
    let old = f.prepare("w-3", Some(&first)).unwrap();
    assert_eq!(fs::read_to_string(old.root.join("file")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(f.source.join("file")).unwrap(), "two\n");
}

#[test]
fn worktrees_serialize_fetches_only_for_the_same_clone_path() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Mutex};

    let mut f = Fixture::new();
    let head = f.commit("one\n");
    let (entered, fetches) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let first = AtomicBool::new(true);
    let deadline = Duration::from_secs(10);
    f.trees.launcher = Arc::new(InterceptGit {
        real: f.trees.launcher.clone(),
        intercept: move |command: &Command| {
            if command
                .argv
                .iter()
                .any(|arg| arg == "--no-write-fetch-head")
            {
                let clone = &command
                    .argv
                    .windows(2)
                    .find(|args| args[0] == "-C")
                    .unwrap()[1];
                let pause =
                    clone.ends_with("owner-repo.git") && first.swap(false, Ordering::SeqCst);
                entered.send(clone.clone()).unwrap();
                if pause {
                    blocked.lock().unwrap().recv_timeout(deadline).unwrap();
                }
            }
            None
        },
    });
    std::thread::scope(|threads| {
        let first = threads.spawn(|| f.prepare("w-1", None));
        let shared = fetches.recv_timeout(deadline).unwrap();
        assert!(shared.ends_with("owner-repo.git"));
        let second = threads.spawn(|| {
            let repo = Repo::parse("OWNER/REPO").unwrap();
            f.trees.prepare("personal", &repo, "w-2", None, |_| true)
        });
        let other = threads.spawn(|| {
            let repo = Repo::parse("owner/other").unwrap();
            f.trees.prepare("personal", &repo, "w-3", None, |_| true)
        });
        let next = fetches.recv_timeout(deadline);
        let overlapping = fetches.recv_timeout(Duration::from_millis(500));
        release.send(()).unwrap();
        assert!(next.unwrap().ends_with("owner-other.git"));
        assert_eq!(overlapping, Err(mpsc::RecvTimeoutError::Timeout));
        assert_eq!(fetches.recv_timeout(deadline).unwrap(), shared);
        for result in [first.join(), second.join(), other.join()] {
            assert_eq!(result.unwrap().unwrap().base, head);
        }
    });
}

#[test]
fn worktrees_record_the_base_before_creation_and_can_resume() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    let refused = f.trees.prepare("personal", &f.repo, "w-1", None, |tree| {
        assert_eq!(tree.base, first);
        assert!(!tree.root.exists());
        false
    });
    assert_eq!(refused, Err(WorktreeError::Checkout));
    f.commit("two\n");
    assert_eq!(f.prepare("w-1", Some(&first)).unwrap().base, first);
}

#[test]
fn worktrees_reject_git_options_and_commits_off_main() {
    let f = Fixture::new();
    let first = f.commit("one\n");
    f.git(&["checkout", "-b", "private"]);
    let private = f.commit("private\n");
    f.git(&["checkout", "main"]);
    assert_eq!(f.prepare("w-1", Some("--help")), Err(WorktreeError::Base));
    assert_eq!(f.prepare("../w-1", Some(&first)), Err(WorktreeError::Path));
    assert_eq!(f.prepare("w-1", Some(&private)), Err(WorktreeError::Base));
    assert!(!f.root.join("data/bots/worktrees/w-1").exists());
}

#[test]
fn worktrees_refuse_dirty_and_unmanaged_folders_and_remove_only_the_requested_tree() {
    let f = Fixture::new();
    f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    let b = f.prepare("w-2", None).unwrap();
    fs::write(a.root.join("extra"), "untracked").unwrap();
    assert_eq!(f.prepare("w-1", None), Err(WorktreeError::Checkout));
    assert_eq!(
        f.trees.remove("personal", "w-1", &b.root),
        Err(WorktreeError::Path)
    );
    let unrelated = a.root.with_file_name("w-3");
    fs::create_dir(&unrelated).unwrap();
    fs::copy(a.root.join(".git"), unrelated.join(".git")).unwrap();
    assert_eq!(f.prepare("w-3", None), Err(WorktreeError::Checkout));
    assert_eq!(
        f.trees.remove("personal", "w-3", &unrelated),
        Err(WorktreeError::Checkout)
    );
    assert!(unrelated.exists());
    assert!(b.root.exists());
    f.trees.remove("personal", "w-1", &a.root).unwrap();
    f.trees.remove("personal", "w-1", &a.root).unwrap();
    assert!(!a.root.exists());
    assert!(a.clone.exists());
    assert!(f.source.join("file").exists());
}

#[cfg(unix)]
#[test]
fn worktrees_refuse_links_and_unsafe_clone_configuration() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    f.commit("one\n");
    let a = f.prepare("w-1", None).unwrap();
    let link = a.root.with_file_name("w-2");
    symlink(&f.source, &link).unwrap();
    assert_eq!(f.prepare("w-2", None), Err(WorktreeError::Path));
    assert_eq!(
        f.trees.remove("personal", "w-2", &link),
        Err(WorktreeError::Path)
    );
    let config = a.clone.join("config");
    let contents = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{contents}\n[include]\npath = /elsewhere\n"),
    )
    .unwrap();
    assert_eq!(f.prepare("w-1", None), Err(WorktreeError::Clone));
}

#[test]
fn worktree_retirement_waits_for_stuck_age_and_open_runs() {
    let store = BotStore::in_memory_for_tests();
    let root = std::env::temp_dir().join("bots/worktrees");
    for id in ["closed", "done", "stuck", "live", "active"] {
        let mut row = WorkItem::new(id, "project", "bug", "title", 1);
        row.state = State::Planning;
        store.insert_item(&row).unwrap();
        let tree = Worktree {
            clone: PathBuf::new(),
            root: root.join(id),
            base: "1".repeat(40),
        };
        assert!(store.record_plan_worktree(id, &tree).unwrap());
    }
    let apply = |id: &str, event: ItemEvent| {
        store.apply(id, event, 10, None).unwrap();
    };
    apply("closed", ItemEvent::Closed);
    apply("live", ItemEvent::Closed);
    apply("stuck", ItemEvent::Stop);
    for event in [
        ItemEvent::PlanReady,
        ItemEvent::PlanApproved,
        ItemEvent::BuildPassed,
        ItemEvent::Merged,
    ] {
        apply("done", event);
    }
    let _ = store
        .start_run(&Run {
            id: "run-live".into(),
            item: Some("live".into()),
            trigger: None,
            machine: "local".into(),
            tool: "claude".into(),
            model: "test".into(),
            idem_key: "run-live".into(),
            started: 1,
            ended: None,
            outcome: None,
        })
        .unwrap();
    let before = store.retired_worktrees(STUCK_KEEP_MS + 9).unwrap();
    assert_eq!(
        before
            .iter()
            .map(|row| row.item.as_str())
            .collect::<Vec<_>>(),
        ["closed", "done"]
    );
    let after = store.retired_worktrees(STUCK_KEEP_MS + 10).unwrap();
    assert_eq!(
        after
            .iter()
            .map(|row| row.item.as_str())
            .collect::<Vec<_>>(),
        ["closed", "done", "stuck"]
    );
    assert!(store
        .worktree_is_retired(&after[0], STUCK_KEEP_MS + 10)
        .unwrap());
    store.clear_worktree(&after[0]).unwrap();
    assert_eq!(
        store.retired_worktrees(STUCK_KEEP_MS + 10).unwrap(),
        after[1..]
    );
    assert_eq!(store.plan_base("closed").unwrap(), Some("1".repeat(40)));
}

mod commits {
    use super::*;
    use crate::bots::commit_split::{Author, CommitError, CommitRequest};
    use crate::bots::diff_scan::Reason;
    use crate::bots::proof::CommitRole;
    use crate::bots::zone::ZoneSet;

    const BRANCH: &str = "agent/7-show-count";

    fn zones() -> ZoneSet {
        ZoneSet::parse(r#"{"auto":["src/**","docs/**"],"new_files_only":[]}"#).unwrap()
    }

    fn author() -> Author {
        Author {
            name: "notchling-agents[bot]".into(),
            email: "1+notchling-agents[bot]@users.noreply.github.com".into(),
        }
    }

    fn start(f: &Fixture) -> Worktree {
        fs::create_dir_all(f.source.join("src")).unwrap();
        fs::create_dir_all(f.source.join("docs")).unwrap();
        fs::write(f.source.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
        fs::write(f.source.join("src/mod.rs"), "pub mod lib;\n").unwrap();
        fs::write(f.source.join("docs/a.md"), "a\n").unwrap();
        f.git(&["add", "--", "."]);
        f.git(&["commit", "-m", "base"]);
        f.prepare("w-1", None).unwrap()
    }

    fn commit(f: &Fixture, tree: &Worktree, zones: &ZoneSet) -> Result<Committed, CommitError> {
        let author = author();
        f.trees.commit(
            tree,
            &CommitRequest {
                branch: BRANCH,
                issue: 7,
                title: "Show the count",
                model: "gemini-4-carbon",
                author: &author,
                fix_role: CommitRole::Fix,
                zones: Some(zones),
                named: &[],
            },
        )
    }

    use crate::bots::commit_split::{Committed, Refusal, Refused};

    fn log(tree: &Worktree, format: &str) -> Vec<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&tree.root)
            .args([
                "log",
                &format!("--format={format}"),
                &format!("{}..HEAD", tree.base),
            ])
            .output()
            .unwrap();
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    }

    #[test]
    fn commit_splits_tests_first_with_the_bot_as_author_and_never_twice() {
        let f = Fixture::new();
        let tree = start(&f);
        fs::write(tree.root.join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
        fs::write(tree.root.join("src/lib_tests.rs"), "#[test]\nfn t() {}\n").unwrap();
        fs::write(
            tree.root.join("src/mod.rs"),
            "pub mod lib;\n#[cfg(test)]\nmod lib_tests;\n",
        )
        .unwrap();
        let done = commit(&f, &tree, &zones()).unwrap();
        assert_eq!(done.commits.len(), 2);
        assert_eq!(done.commits[0].role, CommitRole::Test);
        assert_eq!(done.commits[1].role, CommitRole::Fix);
        assert_eq!(done.head, done.commits[1].sha);
        assert_eq!(
            log(&tree, "%an <%ae>"),
            vec!["notchling-agents[bot] <1+notchling-agents[bot]@users.noreply.github.com>"; 2]
        );
        let names = |sha: &str| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&tree.root)
                .args(["show", "--name-only", "--format=", sha])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let first = names(&done.commits[0].sha);
        assert!(first.contains("src/lib_tests.rs") && first.contains("src/mod.rs"));
        assert!(!first.contains("src/lib.rs"));
        assert_eq!(names(&done.commits[1].sha).trim(), "src/lib.rs");
        let body = log(&tree, "%B").join("\n");
        assert!(body.contains("Agent-Model: gemini-4-carbon"));
        assert!(body.contains("Refs #7"));
        let again = commit(&f, &tree, &zones()).unwrap();
        assert!(again.commits.is_empty());
        assert_eq!(again.head, done.head);
        assert_eq!(log(&tree, "%H").len(), 2);
    }

    #[test]
    fn commit_split_rolls_back_head_and_index_on_commit_or_clean_check_failure() {
        for fail_at in ["second commit", "status error", "dirty status"] {
            let mut f = Fixture::new();
            let tree = start(&f);
            let fix = tree.root.join("src/lib.rs");
            let test = tree.root.join("src/lib_tests.rs");
            let late = tree.root.join("src/late.rs");
            fs::write(&fix, "pub fn a() { 1; }\n").unwrap();
            fs::write(&test, "#[test]\nfn t() {}\n").unwrap();
            let real = f.trees.launcher.clone();
            let late_path = late.clone();
            f.trees.launcher = Arc::new(InterceptGit {
                real: real.clone(),
                intercept: move |command: &Command| {
                    let status = command.argv.iter().any(|arg| arg == "--porcelain=v1");
                    let second = command
                        .argv
                        .windows(2)
                        .any(|args| args[0] == "-m" && args[1].starts_with("Fix #7:"));
                    match fail_at {
                        "second commit" if second => Some(LaunchOutput::failed(1, "")),
                        "status error" if status => Some(LaunchOutput::failed(1, "")),
                        "dirty status" if status => {
                            fs::write(&late_path, "late edit\n").unwrap();
                            None
                        }
                        _ => None,
                    }
                },
            });

            assert_eq!(
                commit(&f, &tree, &zones()),
                Err(CommitError::Git),
                "{fail_at}"
            );
            untouched(&tree);
            assert_eq!(fs::read_to_string(&fix).unwrap(), "pub fn a() { 1; }\n");
            assert_eq!(fs::read_to_string(&test).unwrap(), "#[test]\nfn t() {}\n");
            if fail_at == "dirty status" {
                assert_eq!(fs::read_to_string(&late).unwrap(), "late edit\n");
                fs::remove_file(late).unwrap();
            }
            f.trees.launcher = real;
            assert_eq!(commit(&f, &tree, &zones()).unwrap().commits.len(), 2);
        }
    }

    #[cfg(unix)]
    #[test]
    fn commit_never_runs_hooks() {
        let f = Fixture::new();
        let tree = start(&f);
        let marker = f.root.join("hook-ran");
        let hook = format!("#!/bin/sh\ntouch {}\nexit 1\n", marker.display());
        for dir in [tree.clone.join("hooks")] {
            fs::create_dir_all(&dir).unwrap();
            for name in [
                "pre-commit",
                "commit-msg",
                "post-commit",
                "prepare-commit-msg",
            ] {
                let path = dir.join(name);
                fs::write(&path, &hook).unwrap();
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        fs::write(tree.root.join("docs/a.md"), "b\n").unwrap();
        let done = commit(&f, &tree, &zones()).unwrap();
        assert_eq!(done.commits.len(), 1);
        assert!(!marker.exists());
    }

    fn refusal(f: &Fixture, tree: &Worktree) -> Refusal {
        match commit(f, tree, &zones()) {
            Err(CommitError::Refused(refusal)) => refusal,
            other => panic!("{other:?}"),
        }
    }

    fn refused(f: &Fixture, tree: &Worktree) -> Vec<Reason> {
        let found = refusal(f, tree).found.into_iter();
        found.map(|x| x.reason).collect()
    }

    fn untouched(tree: &Worktree) {
        assert!(log(tree, "%H").is_empty());
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&tree.root)
            .args(["diff", "--cached", "--name-only"])
            .output()
            .unwrap();
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn commit_refuses_secrets_protected_paths_lockfiles_and_big_diffs_and_resets_the_index() {
        let f = Fixture::new();
        let tree = start(&f);
        let key = format!("ghp_{}", "A1b2".repeat(8));
        fs::write(tree.root.join("docs/a.md"), format!("{key}\n")).unwrap();
        assert_eq!(refused(&f, &tree), [Reason::Secret]);
        untouched(&tree);
        let read = |path: &str| fs::read_to_string(tree.root.join(path)).unwrap_or_default();
        assert_eq!(read("docs/a.md"), "a\n");
        fs::create_dir_all(tree.root.join(".github/workflows")).unwrap();
        fs::write(tree.root.join(".github/workflows/x.yml"), "on: push\n").unwrap();
        fs::write(tree.root.join("docs/a.md"), "kept\n").unwrap();
        assert_eq!(refused(&f, &tree), [Reason::Protected]);
        untouched(&tree);
        assert!(!tree.root.join(".github/workflows/x.yml").exists());
        assert_eq!(read("docs/a.md"), "kept\n");
        fs::write(tree.root.join("Cargo.lock"), "x\n").unwrap();
        let found = refused(&f, &tree);
        assert!(found.contains(&Reason::Lockfile) && found.contains(&Reason::Protected));
        assert!(!tree.root.join("Cargo.lock").exists());
        for n in 0..16 {
            fs::write(tree.root.join(format!("docs/{n}.md")), "x\n").unwrap();
        }
        assert_eq!(refused(&f, &tree), [Reason::TooManyFiles]);
        untouched(&tree);
        assert_eq!(read("docs/3.md"), "x\n");
    }

    #[test]
    fn a_text_that_only_looks_like_a_secret_stays_and_its_line_is_named() {
        let f = Fixture::new();
        let tree = start(&f);
        let read = |path: &str| fs::read_to_string(tree.root.join(path)).unwrap_or_default();
        let told = |path: &str, line: Option<usize>, put_back: bool| Refused {
            reason: Reason::Secret,
            path: Some(path.into()),
            line,
            put_back,
        };
        let text = "a\nlet user = 1;\nlet token =\n    \"abcd\";\n";
        fs::write(tree.root.join("docs/a.md"), text).unwrap();
        assert_eq!(
            refusal(&f, &tree).found,
            [told("docs/a.md", Some(4), false)]
        );
        untouched(&tree);
        assert_eq!(read("docs/a.md"), text);

        let key = format!("ghp_{}", "A1b2".repeat(8));
        fs::write(tree.root.join("docs/b.md"), format!("one\n{key}\n")).unwrap();
        assert_eq!(
            refusal(&f, &tree).found,
            [
                told("docs/a.md", Some(4), false),
                told("docs/b.md", None, true)
            ]
        );
        assert_eq!(read("docs/a.md"), text);
        assert!(!tree.root.join("docs/b.md").exists());
    }

    #[test]
    fn a_change_over_the_size_says_how_big_what_is_left_of_it_is() {
        let f = Fixture::new();
        let tree = start(&f);
        for n in 0..16 {
            fs::write(tree.root.join(format!("docs/{n}.md")), "x\ny\n").unwrap();
        }
        let big = refusal(&f, &tree);
        assert_eq!((big.files, big.lines), (16, 32));
        assert!(!big.found[0].put_back);

        fs::remove_file(tree.root.join("docs/0.md")).unwrap();
        fs::write(tree.root.join("Cargo.lock"), "x\n".repeat(500)).unwrap();
        let small = refusal(&f, &tree);
        assert_eq!((small.files, small.lines), (15, 30));
        assert!(small.found.iter().all(|x| x.put_back), "{small:?}");
        commit(&f, &tree, &zones()).unwrap();
    }

    #[test]
    fn a_file_git_could_not_put_back_is_not_said_to_be_back() {
        let mut f = Fixture::new();
        let tree = start(&f);
        f.trees.launcher = Arc::new(InterceptGit {
            real: f.trees.launcher.clone(),
            intercept: |command: &Command| {
                let restores = command.argv.iter().any(|arg| arg == "restore");
                restores.then(|| LaunchOutput::failed(1, ""))
            },
        });
        fs::write(tree.root.join("Cargo.lock"), "x\n").unwrap();
        let found = refusal(&f, &tree).found;
        assert!(!found.is_empty());
        assert!(found.iter().all(|x| !x.put_back), "{found:?}");
        assert!(tree.root.join("Cargo.lock").exists());
    }

    #[cfg(unix)]
    #[test]
    fn commit_refuses_links_binaries_and_mode_changes() {
        let f = Fixture::new();
        let tree = start(&f);
        std::os::unix::fs::symlink("/etc/passwd", tree.root.join("docs/link")).unwrap();
        assert_eq!(refused(&f, &tree), [Reason::Link]);
        assert!(fs::symlink_metadata(tree.root.join("docs/link")).is_err());
        fs::write(tree.root.join("docs/b.bin"), [0u8, 159, 146, 150, 0]).unwrap();
        assert_eq!(refused(&f, &tree), [Reason::Binary]);
        assert!(!tree.root.join("docs/b.bin").exists());
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            tree.root.join("docs/a.md"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert_eq!(refused(&f, &tree), [Reason::ModeChange]);
        untouched(&tree);
    }

    #[test]
    fn commit_refuses_a_branch_that_is_not_an_agent_branch_or_another_branch() {
        let f = Fixture::new();
        let tree = start(&f);
        fs::write(tree.root.join("docs/a.md"), "b\n").unwrap();
        let author = author();
        let bad = f.trees.commit(
            &tree,
            &CommitRequest {
                branch: "main",
                issue: 7,
                title: "t",
                model: "m",
                author: &author,
                fix_role: CommitRole::Fix,
                zones: Some(&zones()),
                named: &[],
            },
        );
        assert_eq!(bad, Err(CommitError::Branch));
        commit(&f, &tree, &zones()).unwrap();
        let other = f.trees.commit(
            &tree,
            &CommitRequest {
                branch: "agent/8-other",
                issue: 7,
                title: "t",
                model: "m",
                author: &author,
                fix_role: CommitRole::Fix,
                zones: Some(&zones()),
                named: &[],
            },
        );
        assert_eq!(other, Err(CommitError::Branch));
    }

    #[test]
    fn commits_go_on_under_the_next_number_of_the_same_branch() {
        let f = Fixture::new();
        let tree = start(&f);
        let author = author();
        let on = |branch: &str, text: &str| {
            fs::write(tree.root.join("docs/a.md"), text).unwrap();
            f.trees.commit(
                &tree,
                &CommitRequest {
                    branch,
                    issue: 7,
                    title: "t",
                    model: "m",
                    author: &author,
                    fix_role: CommitRole::Fix,
                    zones: Some(&zones()),
                    named: &[],
                },
            )
        };
        on("agent/7-x", "b\n").unwrap();
        on("agent/7-x-2", "c\n").unwrap();
        on("agent/7-x-4", "d\n").unwrap();
        for other in ["agent/7-x", "agent/7-y-2", "agent/8-x-2", "agent/7-x-y"] {
            assert_eq!(on(other, "e\n"), Err(CommitError::Branch), "{other}");
        }
    }
}

#[test]
fn commit_record_sets_branch_head_and_counts_runs_once_per_call() {
    let store = BotStore::in_memory_for_tests();
    let mut row = WorkItem::new("w-1", "project", "bug", "title", 1);
    row.state = State::Planning;
    store.insert_item(&row).unwrap();
    let tree = Worktree {
        clone: PathBuf::new(),
        root: std::env::temp_dir().join("bots/worktrees/w-1"),
        base: "1".repeat(40),
    };
    assert!(!store
        .record_commits("w-1", "agent/7-x", &"2".repeat(40), 1)
        .unwrap());
    assert!(store.record_plan_worktree("w-1", &tree).unwrap());
    assert!(!store
        .record_commits("w-1", "main", &"2".repeat(40), 1)
        .unwrap());
    assert!(!store.record_commits("w-1", "agent/7-x", "nope", 1).unwrap());
    assert!(store
        .record_commits("w-1", "agent/7-x", &"2".repeat(40), 1)
        .unwrap());
    assert!(store
        .record_commits("w-1", "agent/7-x", &"3".repeat(40), 1)
        .unwrap());
    assert!(!store
        .record_commits("w-1", "agent/8-y", &"4".repeat(40), 1)
        .unwrap());
    let (branch, head, runs): (String, String, i64) = store
        .lock()
        .query_row(
            "SELECT branch, head_sha, writer_runs FROM work_items WHERE id = 'w-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((branch.as_str(), head), ("agent/7-x", "3".repeat(40)));
    assert_eq!(runs, 2);
}
