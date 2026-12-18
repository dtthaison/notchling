use super::check_names::Unverifiable;
use super::checkout_git::*;
use crate::sessions::testutil::TempDir;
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

#[test]
fn a_git_that_never_answers_is_stopped_at_the_deadline() {
    let dir = TempDir::new("checkout-git-none");
    let git = RealGit {
        deadline: Duration::from_millis(1),
    };
    let state = checkout_state(&git, &dir.root().join("missing"), "main");
    assert!(state.is_err(), "{state:?}");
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
