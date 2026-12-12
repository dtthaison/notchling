use super::*;
use notchling_engine::machines::runner::{CommandResult, ScriptedRunner};

fn request() -> ReproRequest {
    ReproRequest {
        pinned: false,
        project: "my project".into(),
        repo: "owner/name".into(),
        root: "/nl-fixture/root".into(),
        number: 9,
        title: "t".into(),
        body: "b".into(),
        on: "mac".into(),
    }
}

#[test]
fn the_tree_is_a_detached_worktree_of_the_projects_folder_and_goes_away_after() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::ok(""));
    let work = std::env::temp_dir().join(format!("nl-repro-trees-{}", std::process::id()));
    let trees = GitTrees::new(runner.clone(), work.clone());
    let dir = trees.make(&request()).unwrap();
    assert!(dir.starts_with(&work));
    assert!(dir.to_string_lossy().contains("my-project-9-"));
    trees.remove(&request(), &dir);
    let texts: Vec<String> = runner.calls().iter().map(|c| c.text()).collect();
    assert!(texts
        .iter()
        .any(|t| t.contains("-C /nl-fixture/root worktree add --detach")
            && t.ends_with("origin/main")));
    assert!(texts.last().unwrap().contains("worktree remove --force"));
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn the_sweep_keeps_a_live_owners_tree_and_removes_a_dead_owners_tree() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::ok(""));
    let work = std::env::temp_dir().join(format!("nl-repro-owners-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let live = work.join("other-daemon-4-aaaa");
    let dead = work.join("gone-daemon-5-bbbb");
    std::fs::create_dir_all(&live).unwrap();
    std::fs::create_dir_all(&dead).unwrap();
    std::fs::write(
        owner_of(&live),
        std::os::unix::process::parent_id().to_string(),
    )
    .unwrap();
    std::fs::write(owner_of(&dead), "2147483000").unwrap();
    let trees = GitTrees::new(runner, work.clone());
    let dir = trees.make(&request()).unwrap();
    assert!(live.is_dir() && owner_of(&live).is_file());
    assert!(!dead.exists() && !owner_of(&dead).exists());
    assert_eq!(
        std::fs::read_to_string(owner_of(&dir)).unwrap(),
        std::process::id().to_string()
    );
    trees.remove(&request(), &dir);
    assert!(!dir.exists() && !owner_of(&dir).exists());
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn two_projects_whose_names_clean_to_the_same_text_get_their_own_trees() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::ok(""));
    let work = std::env::temp_dir().join(format!("nl-repro-unique-{}", std::process::id()));
    let trees = GitTrees::new(runner, work.clone());
    let mut dotted = request();
    dotted.project = "my.project".into();
    let first = trees.make(&request()).unwrap();
    let second = trees.make(&dotted).unwrap();
    let third = trees.make(&request()).unwrap();
    assert!(first != second && first != third && second != third);
    assert!(first.is_dir() && second.is_dir() && third.is_dir());
    for dir in [&first, &second, &third] {
        trees.remove(&request(), dir);
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn a_worktree_git_refuses_is_unavailable() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::new(128, "", "fatal"));
    let work = std::env::temp_dir().join(format!("nl-repro-refused-{}", std::process::id()));
    let trees = GitTrees::new(runner, work.clone());
    assert_eq!(trees.make(&request()), Err(ReproError::Unavailable));
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn numstat_counts_added_and_removed_lines_and_binary_files_count_as_too_many() {
    let got = numstat("3\t1\ttests/a.rs\n-\t-\ttests/blob.bin\n\n");
    assert_eq!(got[0], ("tests/a.rs".to_string(), 4));
    assert!(got[1].1 > 400);
}

#[test]
fn a_failing_test_reproduces_but_a_compile_error_or_no_test_is_broken() {
    let test = "repro_issue_9";
    assert_eq!(
        classify(test, Verdict::Timeout, None, ""),
        TestRun::TimedOut
    );
    for output in [
        "running 0 tests",
        "assertion failed",
        "test repro_issue_9 ... FAILED",
        "test other ... FAILED",
    ] {
        assert_eq!(
            classify(test, Verdict::Fail, Some(101), output),
            TestRun::Broken
        );
    }
    let output =
        "test repro_issue_9 ... FAILED\nprivate text\ntest result: FAILED. 0 passed; 1 failed";
    assert_eq!(
        classify(test, Verdict::Fail, Some(101), output),
        TestRun::Failed {
            tail: super::super::failure_evidence(test, output)
        }
    );
    assert_eq!(
        classify(
            test,
            Verdict::Pass,
            Some(0),
            "test repro_issue_9 ... ok\ntest result: ok. 1 passed; 0 failed"
        ),
        TestRun::Passed
    );
}

#[test]
fn only_cargo_projects_have_a_test_command_and_it_never_fetches() {
    let dir = std::env::temp_dir().join(format!("nl-repro-cargo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(test_argv(&dir, "repro_issue_9"), None);
    std::fs::write(dir.join("Cargo.toml"), "[package]\n").unwrap();
    let argv = test_argv(&dir, "repro_issue_9").unwrap();
    assert_eq!(
        argv,
        vec![
            "cargo",
            "test",
            "--offline",
            "--locked",
            "--test",
            "repro_issue_9",
            "--",
            "--exact",
            "repro_issue_9"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_tree_starts_from_the_remote_default_branch_after_a_prune_and_a_sweep() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |argv| argv.iter().any(|a| a == "symbolic-ref"),
        CommandResult::ok("origin/trunk\n"),
    );
    runner.on(|_| true, CommandResult::ok(""));
    let work = std::env::temp_dir().join(format!("nl-repro-base-{}", std::process::id()));
    let stale = work.join("old-project-3-1");
    std::fs::create_dir_all(&stale).unwrap();
    let trees = GitTrees::new(runner.clone(), work.clone());
    let dir = trees.make(&request()).unwrap();
    assert!(!stale.exists());
    let texts: Vec<String> = runner.calls().iter().map(|c| c.text()).collect();
    let prune = texts
        .iter()
        .position(|t| t.ends_with("worktree prune"))
        .unwrap();
    let add = texts
        .iter()
        .position(|t| t.contains("worktree add --detach") && t.ends_with("origin/trunk"))
        .unwrap();
    assert!(prune < add);
    trees.remove(&request(), &dir);
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn a_test_never_runs_without_a_sandbox_and_reads_are_fenced() {
    let fence = fence_for(Path::new("/nl-fixture/home"), Path::new("/nl-fixture/data"));
    for kept in [".claude", ".codex", ".gemini", ".ssh", "Library"] {
        assert!(fence.contains(&Path::new("/nl-fixture/home").join(kept)));
    }
    assert!(fence.contains(&PathBuf::from("/nl-fixture/data")));
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(|_| true, CommandResult::ok(""));
    let run = GitRun::new(runner, PathBuf::from("/nl-fixture/scratch"), fence.clone());
    let plan = run.plan(
        Path::new("/nl-fixture/tree"),
        PathBuf::from("/nl-fixture/t"),
        PathBuf::from("/nl-fixture/h"),
    );
    assert_eq!(plan.deny, fence);
    let bare = run.sandboxed(false);
    assert_eq!(
        bare.run(
            Path::new("/nl-fixture/tree"),
            "repro_issue_9",
            Duration::from_secs(5),
            &CancelToken::new()
        ),
        TestRun::NoSandbox
    );
}

#[test]
fn only_one_new_named_test_can_be_installed() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let valid = r##"{"source":"#[test] fn repro_issue_9() {}"}"##;
    for bad in [
        "cargo test",
        r##"{"source":"#[test] fn repro_issue_9() {}","command":"build"}"##,
        r##"{"source":"#[test] fn other() {}"}"##,
    ] {
        assert!(install_test(dir, "repro_issue_9", bad).is_err());
    }
    install_test(dir, "repro_issue_9", valid).unwrap();
    assert!(install_test(dir, "repro_issue_9", valid).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/repro_issue_9.rs")).unwrap(),
        "#[test] fn repro_issue_9() {}"
    );
}

#[cfg(unix)]
#[test]
fn the_writer_cannot_follow_a_tests_link() {
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(root.path(), root.path().join("tests")).unwrap();
    assert!(install_test(
        root.path(),
        "repro_issue_9",
        r##"{"source":"#[test] fn repro_issue_9() {}"}"##
    )
    .is_err());
}

#[test]
fn writer_has_no_write_or_shell_capability() {
    let pick = ("agy".into(), "test".into(), "high".into());
    let args = writer_args(
        &pick,
        Path::new("empty"),
        Path::new("prompt"),
        Duration::from_secs(2),
    );
    assert!(!args.iter().any(|arg| arg == "--write"));
}

#[test]
fn scratch_is_private_and_per_invocation() {
    let base = tempfile::tempdir().unwrap();
    let one = private_run(base.path()).unwrap();
    let two = private_run(base.path()).unwrap();
    assert_ne!(one.path(), two.path());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            one.path().metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}
