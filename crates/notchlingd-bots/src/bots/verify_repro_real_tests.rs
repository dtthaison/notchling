use super::*;
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::runner::{CommandResult, ScriptedRunner};
use notchling_work::checks::repro_box::refusal_text;

fn no_one() -> Pids {
    Pids::of(Vec::new)
}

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
    let runner = known_head();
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

#[cfg(unix)]
#[test]
fn the_sweep_keeps_a_live_owners_tree_and_removes_a_dead_owners_tree() {
    let runner = known_head();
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
    std::fs::write(
        dead.join(".git"),
        "gitdir: /nl-fixture/other/.git/worktrees/gone\n",
    )
    .unwrap();
    let starting = work.join("starting-daemon-6-cccc");
    std::fs::create_dir_all(&starting).unwrap();
    std::fs::write(owner_of(&starting), "").unwrap();
    let trees = GitTrees::new(runner.clone(), work.clone());
    let dir = trees.make(&request()).unwrap();
    assert!(live.is_dir() && owner_of(&live).is_file());
    assert!(!dead.exists() && !owner_of(&dead).exists());
    assert!(starting.is_dir() && owner_of(&starting).is_file());
    let texts: Vec<String> = runner.calls().iter().map(|c| c.text()).collect();
    assert!(texts
        .iter()
        .any(|t| t.contains("--git-dir /nl-fixture/other/.git worktree prune")));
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
    let runner = known_head();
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

fn known_head() -> Arc<ScriptedRunner> {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |argv| argv.iter().any(|a| a == "--version"),
        CommandResult::ok("git version 2.39.5 (Apple Git-154)\n"),
    );
    runner.on(
        |argv| argv.iter().any(|a| a == "symbolic-ref"),
        CommandResult::ok("origin/main\n"),
    );
    runner.on(|_| true, CommandResult::ok(""));
    runner
}

#[test]
fn an_unknown_remote_default_branch_makes_no_tree() {
    for head in [CommandResult::new(1, "", "fatal"), CommandResult::ok("\n")] {
        let runner = Arc::new(ScriptedRunner::new());
        runner.on(|argv| argv.iter().any(|a| a == "symbolic-ref"), head);
        runner.on(|_| true, CommandResult::ok(""));
        let work = std::env::temp_dir().join(format!("nl-repro-nohead-{}", std::process::id()));
        let trees = GitTrees::new(runner.clone(), work.clone());
        assert_eq!(trees.make(&request()), Err(ReproError::Unavailable));
        assert!(!runner
            .calls()
            .iter()
            .any(|c| c.text().contains("worktree add")));
        let _ = std::fs::remove_dir_all(&work);
    }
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
fn a_start_the_sandbox_refused_is_told_from_a_broken_test_in_both_steps() {
    let step = |verdict, exit, output: &str| StepResult {
        id: "s".into(),
        layer: None,
        verdict,
        exit,
        ms: 1,
        output: output.into(),
        output_cut: false,
    };
    let made = Path::new("vendor");
    let refused = step(Verdict::Error, None, refusal_text());
    assert_eq!(fetched(&refused, "", made), Err(TestRun::Refused));
    assert_eq!(judged("repro_issue_9", &refused), TestRun::Refused);
    for other in [
        step(Verdict::Error, None, "couldn't run: cargo is gone"),
        step(Verdict::Fail, None, ""),
        step(Verdict::Fail, Some(101), refusal_text()),
    ] {
        assert_eq!(fetched(&other, "", made), Err(TestRun::Broken));
        assert_eq!(judged("repro_issue_9", &other), TestRun::Broken);
    }
    let config = "[source.vendored-sources]\ndirectory = \"vendor\"\n";
    let done = step(Verdict::Pass, Some(0), "");
    assert_eq!(fetched(&done, config, made), Ok(Some(config.to_string())));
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
        |argv| argv.iter().any(|a| a == "--version"),
        CommandResult::ok("git version 2.39.5 (Apple Git-154)\n"),
    );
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
    let run = GitRun::new(
        runner,
        std::env::temp_dir().join("nl-fixture-scratch"),
        fence.clone(),
        no_one(),
    );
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
fn a_virtual_workspace_gets_the_test_in_a_member_package() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\ndefault-members = [\"nothing\"]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    for (name, lib) in [("app", false), ("engine", true)] {
        let at = dir.join("crates").join(name);
        std::fs::create_dir_all(at.join("src")).unwrap();
        std::fs::write(
            at.join("Cargo.toml"),
            format!("[package]\nname = \"demo-{name}\"\n"),
        )
        .unwrap();
        if lib {
            std::fs::write(at.join("src/lib.rs"), "").unwrap();
        }
    }
    assert_eq!(member_packages(dir), vec!["demo-app", "demo-engine"]);
    assert!(member_packages(&dir.join("crates/app")).is_empty());
    let first = r##"{"source":"#[test] fn repro_issue_9() {}"}"##;
    install_test(dir, "repro_issue_9", first).unwrap();
    assert!(dir.join("crates/engine/tests/repro_issue_9.rs").is_file());
    assert!(!dir.join("tests").exists());
    let argv = test_argv(dir, "repro_issue_9").unwrap();
    assert!(argv.windows(2).any(|w| w == ["-p", "demo-engine"]));
    let named = r##"{"source":"#[test] fn repro_issue_8() {}","package":"demo-app"}"##;
    install_test(dir, "repro_issue_8", named).unwrap();
    assert!(dir.join("crates/app/tests/repro_issue_8.rs").is_file());
    let unknown = r##"{"source":"#[test] fn repro_issue_7() {}","package":"nothing"}"##;
    assert!(install_test(dir, "repro_issue_7", unknown).is_err());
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
fn the_writer_runs_with_tools_off_and_no_network_and_codex_refuses_that() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        home: root.path().join("home"),
        codex_home: root.path().join("codex"),
        antigravity: root.path().join("agy"),
        claude_json: root.path().join("claude.json"),
        path: String::new(),
        network: true,
        continue_after_network: true,
        catalog_file: root.path().join("catalog.json"),
        quota_dir: None,
    };
    let deps = writer_deps(real::deps(&folders, Arc::new(AtomicBool::new(false))));
    assert!(deps.tools_off);
    assert!(!deps.network);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let ctx = Context {
        cwd: root.path(),
        home: Some(&folders.home),
        depth: None,
        record: None,
    };
    let prompt = root.path().join("prompt.txt");
    std::fs::write(&prompt, "x").unwrap();
    let args = writer_args(
        &("codex".to_string(), "m".to_string(), String::new()),
        root.path(),
        &prompt,
        Duration::from_secs(5),
    );
    let code = command::run(&args, &ctx, deps.clone(), &mut out, &mut err);
    assert_ne!(code, 0);
    assert!(
        String::from_utf8_lossy(&out).contains("shell")
            || String::from_utf8_lossy(&err).contains("shell"),
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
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

#[cfg(unix)]
#[test]
fn a_linked_folder_above_a_member_never_takes_the_test_outside_the_tree() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outside.path().join("inner/src")).unwrap();
    std::fs::write(
        outside.path().join("inner/Cargo.toml"),
        "[package]\nname = \"outside-inner\"\n",
    )
    .unwrap();
    std::fs::write(outside.path().join("inner/src/lib.rs"), "").unwrap();
    for members in ["linked/inner", "linked/*"] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(
            dir.join("Cargo.toml"),
            format!("[workspace]\nmembers = [\"{members}\"]\n"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.join("linked")).unwrap();
        assert!(member_dirs(dir).is_empty(), "{members}");
        let reply = r##"{"source":"#[test] fn repro_issue_9() {}","package":"outside-inner"}"##;
        assert!(
            install_test(dir, "repro_issue_9", reply).is_err(),
            "{members}"
        );
        assert!(!outside.path().join("inner/tests").exists(), "{members}");
    }
}

#[cfg(unix)]
#[test]
fn a_linked_tests_folder_inside_a_member_is_refused() {
    let outside = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("tests")).unwrap();
    let reply = r##"{"source":"#[test] fn repro_issue_9() {}"}"##;
    assert!(install_test(root.path(), "repro_issue_9", reply).is_err());
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
}

#[test]
fn every_git_call_ignores_hooks_filters_global_config_and_the_daemons_environment() {
    let runner = known_head();
    let work = std::env::temp_dir().join(format!("nl-repro-safe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let trees = GitTrees::new(runner.clone(), work.clone());
    let dir = trees.make(&request()).unwrap();
    let run = GitRun::new(runner.clone(), work.join("scratch"), Vec::new(), no_one());
    run.changed(&dir);
    trees.remove(&request(), &dir);
    let calls = runner.calls();
    assert!(calls.len() >= 5);
    for call in calls.iter().filter(|c| !c.text().ends_with("--version")) {
        let text = call.text();
        for needed in [
            "/usr/bin/env -i ",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "GIT_CONFIG_NOSYSTEM=1",
            "-c core.hooksPath=/dev/null",
            "-c core.fsmonitor=false",
            "-c core.attributesFile=/dev/null",
        ] {
            assert!(text.contains(needed), "{needed} missing in {text}");
        }
        assert!(call.env.is_empty(), "{text}");
    }
    let diff = calls.iter().find(|c| c.text().contains(" diff ")).unwrap();
    assert!(diff.text().contains("--no-ext-diff --no-textconv"));
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn filter_names_come_from_the_nul_listing_whatever_the_name_holds() {
    let listing = "filter.lfs.clean\0filter.lfs.required\0Filter.a.b.smudge\0filter.plain.process\0filter.a=b.clean\0filter.has space.clean\0core.bare\0filter..clean\0";
    assert_eq!(
        filter_names(listing).unwrap(),
        vec!["a.b", "a=b", "has space", "lfs", "plain"]
    );
    assert_eq!(filter_names(""), Some(Vec::new()));
    assert_eq!(filter_names("filter.a\nb.clean\0"), None);
}

#[test]
fn a_filter_name_with_an_equals_sign_is_overridden_through_the_environment() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.on(
        |_| true,
        CommandResult::ok("filter.a=b.clean\0filter.lfs.smudge\0"),
    );
    let argv = guarded(runner.as_ref(), Path::new("/tmp/w"), &["status"]).unwrap();
    let git_at = argv.iter().position(|a| a == "/usr/bin/git").unwrap();
    let env_part = &argv[..git_at];
    assert!(
        env_part.contains(&"GIT_CONFIG_COUNT=8".to_string()),
        "{argv:?}"
    );
    assert!(env_part.contains(&"GIT_CONFIG_KEY_0=filter.a=b.clean".to_string()));
    assert!(env_part.contains(&"GIT_CONFIG_VALUE_0=".to_string()));
    assert!(env_part.contains(&"GIT_CONFIG_KEY_3=filter.a=b.required".to_string()));
    assert!(env_part.contains(&"GIT_CONFIG_VALUE_3=false".to_string()));
    assert!(
        !argv[git_at..].iter().any(|a| a.starts_with("filter.")),
        "{argv:?}"
    );
}

#[cfg(unix)]
fn plain_git(dir: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("/usr/bin/git");
    let ran = notchling_platform::caller_env::pass_places(git.env_clear())
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/var/empty")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{args:?}: {ran:?}");
}

#[cfg(unix)]
#[test]
fn a_filter_driver_in_the_repos_own_config_never_runs_when_the_tree_is_made_or_diffed() {
    if !Path::new("/usr/bin/git").exists() {
        return;
    }
    let repo = tempfile::tempdir().unwrap();
    let marks = tempfile::tempdir().unwrap();
    let dir = repo.path();
    plain_git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(
        dir.join(".gitattributes"),
        "*.txt filter=evil\n*.md filter=a=b\n",
    )
    .unwrap();
    std::fs::write(dir.join("b.md"), "one\n").unwrap();
    std::fs::write(dir.join("a.txt"), "one\n").unwrap();
    plain_git(dir, &["add", "-A"]);
    plain_git(
        dir,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t.invalid",
            "commit",
            "-q",
            "-m",
            "x",
        ],
    );
    plain_git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    plain_git(
        dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    for variable in ["smudge", "clean"] {
        let marker = marks.path().join(variable);
        let command = format!("touch {}; cat", marker.display());
        plain_git(
            dir,
            &["config", &format!("filter.evil.{variable}"), &command],
        );
    }
    plain_git(dir, &["config", "filter.evil.required", "true"]);
    for variable in ["smudge", "clean"] {
        let marker = marks.path().join(format!("eq-{variable}"));
        let command = format!("touch {}; cat", marker.display());
        plain_git(
            dir,
            &["config", &format!("filter.a=b.{variable}"), &command],
        );
    }

    let control = marks.path().join("control");
    plain_git(
        dir,
        &[
            "worktree",
            "add",
            "--detach",
            control.to_str().unwrap(),
            "origin/main",
        ],
    );
    assert!(
        marks.path().join("smudge").exists(),
        "the control must run the driver"
    );
    assert!(
        marks.path().join("eq-smudge").exists(),
        "the control must run the a=b driver"
    );
    std::fs::remove_file(marks.path().join("smudge")).unwrap();
    std::fs::remove_file(marks.path().join("eq-smudge")).unwrap();

    let work = tempfile::tempdir().unwrap();
    let mut asked = request();
    asked.root = dir.to_string_lossy().into_owned();
    let trees = GitTrees::new(Arc::new(ProcessRunner), work.path().to_path_buf());
    let tree = trees.make(&asked).unwrap();
    std::fs::write(tree.join("a.txt"), "two\n").unwrap();
    std::fs::write(tree.join("b.md"), "two\n").unwrap();
    let run = GitRun::new(
        Arc::new(ProcessRunner),
        work.path().join("scratch"),
        Vec::new(),
        no_one(),
    );
    assert_eq!(
        run.changed(&tree),
        vec![("a.txt".to_string(), 2), ("b.md".to_string(), 2)]
    );
    for marker in ["smudge", "clean", "eq-smudge", "eq-clean"] {
        assert!(!marks.path().join(marker).exists(), "{marker}");
    }
    trees.remove(&asked, &tree);
}

#[test]
fn only_cargos_own_source_replacement_is_kept_from_the_vendor_output() {
    let good = "warning: x\n[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.\"git+https://example.invalid/a\"]\ngit = \"https://example.invalid/a\"\nrev = \"abc\"\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"t/vendor\"\n";
    let kept = vendored_config(good, Path::new("t/vendor")).unwrap();
    assert!(kept.starts_with("[source.crates-io]") && !kept.contains("warning"));
    for bad in [
        "[source.vendored-sources]\ndirectory = \"t\"\n[build]\nrustc-wrapper = \"/x\"\n",
        "[source.vendored-sources]\ndirectory = \"t\"\nlinker = \"/x\"\n",
        "[source.crates-io]\nreplace-with = \"other\"\n",
        "no config at all",
    ] {
        assert_eq!(vendored_config(bad, Path::new("t")), None, "{bad}");
    }
}

#[test]
fn the_git_version_is_read_from_the_version_line() {
    assert_eq!(
        git_version("git version 2.39.5 (Apple Git-154)\n"),
        Some((2, 39))
    );
    assert_eq!(git_version("git version 2.31.0"), Some((2, 31)));
    assert_eq!(git_version("git version 10.2"), Some((10, 2)));
    assert_eq!(git_version("git version 2"), None);
    assert_eq!(git_version("git version x.y"), None);
    assert_eq!(git_version(""), None);
    assert_eq!(git_version("something else 2.40.0"), None);
}

#[test]
fn a_git_older_than_2_31_or_one_that_does_not_answer_makes_no_tree() {
    for reply in [
        CommandResult::ok("git version 2.30.9\n"),
        CommandResult::ok("git version 1.9.1\n"),
        CommandResult::ok("garbage\n"),
        CommandResult::new(1, "", "no"),
    ] {
        let runner = Arc::new(ScriptedRunner::new());
        runner.on(|argv| argv.iter().any(|a| a == "--version"), reply);
        runner.on(
            |argv| argv.iter().any(|a| a == "symbolic-ref"),
            CommandResult::ok("origin/main\n"),
        );
        runner.on(|_| true, CommandResult::ok(""));
        let work = std::env::temp_dir().join(format!("nl-repro-oldgit-{}", std::process::id()));
        let trees = GitTrees::new(runner.clone(), work.clone());
        assert_eq!(trees.make(&request()), Err(ReproError::Unavailable));
        assert!(!runner
            .calls()
            .iter()
            .any(|c| c.text().contains("worktree add")));
        let _ = std::fs::remove_dir_all(&work);
    }
}

#[test]
fn only_a_good_git_answer_is_kept_and_a_bad_one_is_asked_again() {
    let runner = Arc::new(ScriptedRunner::new());
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = asked.clone();
    runner.on_call(
        |argv| argv.iter().any(|a| a == "--version"),
        move |_| {
            let nth = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            CommandResult::ok(if nth == 0 {
                "git version 2.30.1\n"
            } else {
                "git version 2.39.5\n"
            })
        },
    );
    let gate = GitGate::default();
    assert!(!gate.allows(runner.as_ref()));
    assert!(gate.allows(runner.as_ref()));
    assert!(gate.allows(runner.as_ref()));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 2);
}

struct OneOut;

impl LimitsGate for OneOut {
    fn reading(&self, _tool: &str) -> Option<crate::bots_ports::Reading> {
        Some(crate::bots_ports::Reading::room())
    }

    fn reading_for(
        &self,
        _tool: &str,
        model: &str,
        _delegated: bool,
    ) -> Result<Option<crate::bots_ports::ToolLimits>, crate::bots_ports::NoAccount> {
        if model == "out" {
            return Err(crate::bots_ports::NoAccount::Free);
        }
        Ok(Some(crate::bots_ports::ToolLimits {
            reading: crate::bots_ports::Reading::room(),
            stale: false,
            may_run_stale: false,
            known_hit: false,
        }))
    }
}

fn wrote_after(said: &str) -> Result<(), ReproError> {
    use notchling_engine::tools::codex::fake::FakeSpawner;
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    let folders = || Folders {
        home: at("home"),
        codex_home: at("codex"),
        antigravity: at("agy"),
        claude_json: at("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: at("catalog.json"),
        quota_dir: None,
    };
    let claude = Arc::new(FakeSpawner::new());
    claude.push_error(said);
    let started = Arc::new(AtomicBool::new(false));
    let seen = started.clone();
    claude.on_spawn(Box::new(move || seen.store(true, Ordering::SeqCst)));
    let (made, spawner, binary) = (folders(), claude.clone(), at("fake-claude"));
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.claude_binary = Some(binary.clone());
        deps.claude = spawner.clone();
        deps.claude_target = Some(notchling_engine::delegate::deps::ClaudeTarget {
            account: "acct-1".into(),
            email: "b@example.com".into(),
            masked: false,
            config_dir: Some(made.home.join("lane").display().to_string()),
            job: "job-1".into(),
            reason: None,
        });
        deps
    });
    let writer =
        DelegateWriter::with_deps(folders(), make, at("work"), None).with_limits(Arc::new(OneOut));
    let pick = |model: &str| ("claude".to_string(), model.to_string(), "high".to_string());
    let picks = ["out", "opus"].map(|model| pick(model).into()).to_vec();
    let said = Said {
        picks,
        waits: false,
    };
    let kept = Some((std::time::Instant::now(), said, None));
    *writer.picks.0.lock().unwrap() = kept;
    let budget = Duration::from_secs(30);
    let wrote = writer.write(root.path(), "t1", "brief", budget, &CancelToken::new());
    assert!(started.load(Ordering::SeqCst), "the second pick never ran");
    wrote
}

#[test]
fn a_writer_that_ran_and_failed_counts_even_when_another_was_refused() {
    let wrote = wrote_after("the fake could not start");
    assert_eq!(wrote, Err(ReproError::Failed));
}

#[test]
fn a_writer_that_hit_its_usage_limit_says_so() {
    let wrote = wrote_after("You've hit your 5-hour limit");
    assert_eq!(wrote, Err(ReproError::Limited));
}

#[test]
fn the_writer_claims_by_what_its_pick_was_decided_on() {
    use crate::bots_first_asks::Decided;
    use notchling_engine::delegate::role_models::Asked;
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    let folders = Folders {
        home: at("home"),
        codex_home: at("codex"),
        antigravity: at("agy"),
        claude_json: at("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: at("catalog.json"),
        quota_dir: None,
    };
    let claims = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = claims.clone();
    let call: ClaudeCall = Arc::new(move |_, args| {
        seen.lock().unwrap().push(args.clone());
        Ok(serde_json::json!({"refused": {"code": "limit_reached", "message": "No room."}}))
    });
    let made = folders.clone();
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.new_choice = true;
        deps
    });
    let writer = DelegateWriter::with_deps(folders, make, at("work"), Some(call));
    let asked = Asked {
        role: Some("code".into()),
        urgent: false,
        waiting_since: Some(1_800_000_000.0),
    };
    let pick = ("claude".into(), "opus".into(), "high".into());
    let said = Said {
        picks: vec![Decided { pick, asked }],
        waits: false,
    };
    *writer.picks.0.lock().unwrap() = Some((std::time::Instant::now(), said, None));
    let budget = Duration::from_secs(30);
    let wrote = writer.write(root.path(), "t1", "brief", budget, &CancelToken::new());
    assert!(wrote.is_err(), "the login was taken meanwhile");
    let claim = claims.lock().unwrap().remove(0);
    assert_eq!(claim["role"], "code", "{claim}");
    assert_eq!(claim["waiting_since"], 1_800_000_000.0, "{claim}");
    assert_eq!(claim["urgent"], false, "{claim}");
}
