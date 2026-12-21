use super::check_names::Unverifiable;
use super::checkout_git::*;
use notchling_engine::sessions::testutil::TempDir;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

fn state(git: &FakeGit) -> Result<(), Unverifiable> {
    checkout_state(git, Path::new("/nowhere"), "main")
}

#[test]
fn a_clean_checkout_of_the_pushed_default_branch_passes() {
    assert_eq!(state(&FakeGit::clean("main")), Ok(()));
}

#[test]
fn staged_or_unstaged_changes_to_watched_files_are_unverifiable() {
    let git = FakeGit {
        status: Some("M  .github/workflows/ci.yml\n".to_string()),
        ..FakeGit::clean("main")
    };
    assert_eq!(
        state(&git),
        Err(Unverifiable::LocalChanges {
            file: ".github/workflows/ci.yml".into()
        })
    );
}

#[test]
fn another_branch_or_a_detached_head_is_unverifiable() {
    let topic = FakeGit::clean("topic");
    assert_eq!(
        state(&topic),
        Err(Unverifiable::NotDefaultBranch {
            branch: "topic".into(),
            default: "main".into()
        })
    );
    let detached = FakeGit {
        branch: None,
        ..FakeGit::clean("main")
    };
    assert_eq!(
        state(&detached),
        Err(Unverifiable::NotDefaultBranch {
            branch: "HEAD".into(),
            default: "main".into()
        })
    );
}

#[test]
fn an_unpushed_commit_or_a_missing_remote_branch_is_unverifiable() {
    let ahead = FakeGit {
        head: Some("ffff0000\n".to_string()),
        ..FakeGit::clean("main")
    };
    assert_eq!(
        state(&ahead),
        Err(Unverifiable::NotPushed {
            default: "main".into()
        })
    );
    let no_remote = FakeGit {
        remote: None,
        ..FakeGit::clean("main")
    };
    assert_eq!(
        state(&no_remote),
        Err(Unverifiable::NoRemoteBranch {
            default: "main".into()
        })
    );
}

#[test]
fn a_git_error_is_unverifiable() {
    let broken = FakeGit {
        status: None,
        ..FakeGit::clean("main")
    };
    assert_eq!(state(&broken), Err(Unverifiable::GitFailed));
}

#[cfg(unix)]
#[test]
fn a_git_that_never_answers_is_stopped_at_the_deadline() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("checkout-git-slow");
    let script = dir.write("slow-git", "#!/bin/sh\nexec sleep 30\n");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let git = RealGit {
        deadline: Duration::from_millis(300),
        program: script,
    };
    let start = std::time::Instant::now();
    let state = checkout_state(&git, dir.root(), "main");
    let took = start.elapsed();
    assert_eq!(state, Err(Unverifiable::GitFailed));
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn status_reads_a_folder_once_per_ten_seconds() {
    let git = FakeGit::clean("main");
    let cache = StateCache::new();
    let root = Path::new("/nowhere");
    let first = cache.look(&git, root, "main", 100);
    assert_eq!(first.state, Ok(()));
    assert_eq!(
        first.remote_at.as_deref(),
        Some("2026-12-17T10:00:00+00:00")
    );
    let calls = git.calls.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(cache.look(&git, root, "main", 109), first);
    assert_eq!(git.calls.load(std::sync::atomic::Ordering::SeqCst), calls);
    cache.look(&git, root, "main", 110);
    assert!(git.calls.load(std::sync::atomic::Ordering::SeqCst) > calls);
    let before = git.calls.load(std::sync::atomic::Ordering::SeqCst);
    cache.look(&git, root, "trunk", 110);
    assert!(git.calls.load(std::sync::atomic::Ordering::SeqCst) > before);
}

fn git(folder: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn a_real_repository_and_its_worktree_are_read_with_git() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let dir = TempDir::new("checkout-git-real");
    let main = dir.root().join("main");
    std::fs::create_dir_all(main.join(".github").join("workflows")).expect("folder");
    std::fs::write(
        main.join(".github").join("workflows").join("ci.yml"),
        "on: pull_request\n",
    )
    .expect("workflow");
    assert!(git(&main, &["init", "-q"]));
    assert!(git(&main, &["symbolic-ref", "HEAD", "refs/heads/main"]));
    assert!(git(&main, &["add", "."]));
    assert!(git(&main, &["commit", "-q", "-m", "one"]));
    let real = RealGit::default();
    assert_eq!(
        checkout_state(&real, &main, "main"),
        Err(Unverifiable::NoRemoteBranch {
            default: "main".into()
        })
    );
    assert!(git(
        &main,
        &["update-ref", "refs/remotes/origin/main", "HEAD"]
    ));
    assert_eq!(checkout_state(&real, &main, "main"), Ok(()));
    std::fs::write(
        main.join(".github").join("workflows").join("ci.yml"),
        "on: push\n",
    )
    .expect("edit");
    assert!(git(&main, &["add", "."]));
    assert_eq!(
        checkout_state(&real, &main, "main"),
        Err(Unverifiable::LocalChanges {
            file: ".github/workflows/ci.yml".into()
        })
    );
    assert!(git(&main, &["commit", "-q", "-m", "two"]));
    assert_eq!(
        checkout_state(&real, &main, "main"),
        Err(Unverifiable::NotPushed {
            default: "main".into()
        })
    );
    assert!(git(
        &main,
        &["update-ref", "refs/remotes/origin/main", "HEAD"]
    ));
    assert!(git(&main, &["checkout", "-q", "-b", "dev"]));
    let tree = dir.root().join("tree");
    let tree_text = tree.display().to_string();
    assert!(git(&main, &["worktree", "add", "-q", &tree_text, "main"]));
    assert!(tree.join(".git").is_file());
    assert_eq!(checkout_state(&real, &tree, "main"), Ok(()));
    assert_eq!(
        checkout_state(&real, &main, "main"),
        Err(Unverifiable::NotDefaultBranch {
            branch: "dev".into(),
            default: "main".into()
        })
    );
}
