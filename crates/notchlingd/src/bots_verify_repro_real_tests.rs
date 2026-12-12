use super::*;
use notchling_engine::machines::runner::{CommandResult, ScriptedRunner};

fn request() -> ReproRequest {
    ReproRequest {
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
        .any(|t| t.contains("-C /nl-fixture/root worktree add --detach") && t.ends_with("HEAD")));
    assert!(texts.last().unwrap().contains("worktree remove --force"));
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
    assert_eq!(classify(Verdict::Pass, ""), TestRun::Passed);
    assert_eq!(classify(Verdict::Timeout, ""), TestRun::TimedOut);
    assert_eq!(
        classify(Verdict::Fail, "test repro_issue_9 ... FAILED"),
        TestRun::Failed {
            tail: "test repro_issue_9 ... FAILED".into()
        }
    );
    assert_eq!(
        classify(Verdict::Fail, "error[E0425]: cannot find value"),
        TestRun::Broken
    );
    assert_eq!(classify(Verdict::Fail, "running 0 tests"), TestRun::Broken);
    assert_eq!(classify(Verdict::Error, ""), TestRun::Broken);
}

#[test]
fn only_cargo_projects_have_a_test_command_and_it_never_fetches() {
    let dir = std::env::temp_dir().join(format!("nl-repro-cargo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(test_argv(&dir, "repro_issue_9"), None);
    std::fs::write(dir.join("Cargo.toml"), "[package]\n").unwrap();
    let argv = test_argv(&dir, "repro_issue_9").unwrap();
    assert_eq!(argv, vec!["cargo", "test", "--offline", "repro_issue_9"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_writer_writes_only_in_the_tree() {
    let pick = ("codex".to_string(), "m".to_string(), "high".to_string());
    let args = writer_args(
        &pick,
        Path::new("/nl-fixture/tree"),
        Path::new("/nl-fixture/p.txt"),
    );
    let text = args.join(" ");
    assert!(text.starts_with("codex --model m --effort high --write --folder /nl-fixture/tree"));
    assert!(text.ends_with("--prompt-file /nl-fixture/p.txt"));
}
