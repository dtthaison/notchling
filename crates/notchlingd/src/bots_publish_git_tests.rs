use super::*;
use notchling_engine::github::write::AppClient;
use notchling_engine::github::write_fake::{FakeWrite, FAKE_JWT};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

const BRANCH: &str = "agent/7-fix-it";

struct World {
    dir: TempDir,
    base: String,
    head: String,
    token: Arc<Token>,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("utf8")
        .trim()
        .to_string()
}

fn world(change: &str) -> World {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let src = root.join("src");
    fs::create_dir(&src).expect("src");
    git(&src, &["init", "-q", "-b", "main"]);
    fs::write(src.join("a.txt"), "a").expect("a");
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "base"]);
    let base = git(&src, &["rev-parse", "HEAD"]);
    let path = src.join(change);
    fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    fs::write(path, "b").expect("b");
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "head"]);
    let head = git(&src, &["rev-parse", "HEAD"]);
    git(root, &["clone", "-q", "--bare", "src", "clone.git"]);
    git(root, &["init", "-q", "--bare", "remote.git"]);
    let write = Arc::new(FakeWrite::new("owner/name"));
    let app = AppClient::new(write);
    let repo = Repo::parse("owner/name").expect("repo");
    let token = app
        .token::<Failure>(
            &repo,
            Duration::ZERO,
            || Ok(Zeroizing::new(FAKE_JWT.to_string())),
            || Ok(()),
        )
        .expect("token");
    World {
        dir,
        base,
        head,
        token,
    }
}

impl World {
    fn remote(&self) -> String {
        format!("file://{}", self.dir.path().join("remote.git").display())
    }

    fn clone_path(&self) -> PathBuf {
        self.dir
            .path()
            .join("clone.git")
            .canonicalize()
            .expect("clone")
    }

    fn push(&self, branch: &str, sha: &str) -> Result<(), Failure> {
        let scratch = Scratch::at(self.dir.path(), self.remote(), "file", "sha1")?;
        scratch.with_objects(&self.clone_path())?;
        let head = Head {
            issue: 7,
            branch,
            base: &self.base,
            sha,
        };
        scratch.push(&head, &self.token, &|| Ok(()))
    }

    fn remote_refs(&self) -> String {
        git(
            &self.dir.path().join("remote.git"),
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        )
    }
}

#[test]
fn the_exact_sha_is_pushed_to_the_agent_branch_only() {
    let w = world("b.txt");
    w.push(BRANCH, &w.head).expect("pushed");
    assert_eq!(w.remote_refs(), format!("refs/heads/{BRANCH} {}", w.head));
    w.push(BRANCH, &w.head).expect("the same sha is done");
}

#[test]
fn a_probe_commit_adds_one_file_under_changes_and_is_the_same_each_time() {
    let w = world("b.txt");
    let source = format!("file://{}", w.dir.path().join("clone.git").display());
    let make = || {
        let scratch = Scratch::at(w.dir.path(), source.clone(), "file", "sha1").expect("scratch");
        let base = scratch.fetch_base("main").expect("base");
        assert_eq!(base, w.head);
        let sha = scratch.probe_commit(&base, 7).expect("commit");
        let files = scratch
            .local(&["ls-tree", "-r", "--name-only", &sha])
            .expect("tree");
        let parent = scratch
            .local_sha(&["rev-parse", &format!("{sha}^")])
            .expect("parent");
        (sha, String::from_utf8(files).expect("utf8"), parent, base)
    };
    let (sha, files, parent, base) = make();
    assert_eq!(parent, base);
    assert_eq!(files, "a.txt\nb.txt\nchanges/probe-7.txt\n");
    assert_eq!(make().0, sha);
    let scratch = Scratch::at(w.dir.path(), source.clone(), "file", "sha1").expect("scratch");
    assert_eq!(
        scratch.probe_commit("nothex", 7),
        Err(Failure::Refused("bad_publish_target"))
    );
    assert_eq!(
        scratch.probe_commit(&base, 0),
        Err(Failure::Refused("bad_publish_target"))
    );
}

#[test]
fn a_moved_remote_branch_is_refused_and_left_alone() {
    let w = world("b.txt");
    let other = git(&w.dir.path().join("src"), &["rev-parse", "HEAD~1"]);
    w.push(BRANCH, &other).expect_err("base is not a head");
    git(
        &w.dir.path().join("remote.git"),
        &[
            "fetch",
            "-q",
            "../clone.git",
            &format!("{}:refs/heads/{BRANCH}", w.base),
        ],
    );
    assert_eq!(
        w.push(BRANCH, &w.head),
        Err(Failure::Refused("branch_moved"))
    );
    assert_eq!(w.remote_refs(), format!("refs/heads/{BRANCH} {}", w.base));
}

#[test]
fn a_change_under_github_is_refused_before_anything_is_sent() {
    for path in [
        ".github/workflows/ci.yml",
        ".GitHub/CODEOWNERS",
        ".github/dependabot.yml",
    ] {
        let w = world(path);
        assert_eq!(
            w.push(BRANCH, &w.head),
            Err(Failure::Refused("protected_path")),
            "{path}"
        );
        assert_eq!(w.remote_refs(), "");
    }
}

#[test]
fn only_an_agent_branch_with_its_issue_number_is_pushed() {
    let w = world("b.txt");
    for branch in [
        "main",
        "agent/8-fix",
        "agent/7-Fix",
        "refs/heads/agent/7-x",
        "agent/7-",
        "agent/0-x",
    ] {
        assert_eq!(
            w.push(branch, &w.head),
            Err(Failure::Refused("bad_publish_target")),
            "{branch}"
        );
    }
    assert_eq!(w.remote_refs(), "");
}

#[test]
fn a_hook_in_the_clone_never_runs() {
    let w = world("b.txt");
    let hooks = w.dir.path().join("clone.git/hooks");
    fs::create_dir_all(&hooks).expect("hooks");
    let marker = w.dir.path().join("hook-ran");
    for name in [
        "pre-push",
        "reference-transaction",
        "pre-auto-gc",
        "post-update",
    ] {
        let path = hooks.join(name);
        fs::write(&path, format!("#!/bin/sh\ntouch {}\n", marker.display())).expect("hook");
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    fs::write(
        w.dir.path().join("clone.git/config"),
        "[core]\n\thooksPath = hooks\n\tfsmonitor = touch\n",
    )
    .expect("config");
    w.push(BRANCH, &w.head).expect("pushed");
    assert!(!marker.exists());
}

#[test]
fn borrowed_or_odd_object_stores_are_refused() {
    let w = world("b.txt");
    let info = w.dir.path().join("clone.git/objects/info");
    fs::create_dir_all(&info).expect("info");
    fs::write(info.join("alternates"), "/tmp\n").expect("alternates");
    assert_eq!(
        w.push(BRANCH, &w.head),
        Err(Failure::Refused("publish_objects"))
    );
    fs::remove_file(info.join("alternates")).expect("rm");
    std::os::unix::fs::symlink("/tmp", w.dir.path().join("clone.git/objects/link")).expect("link");
    assert_eq!(
        w.push(BRANCH, &w.head),
        Err(Failure::Refused("publish_objects"))
    );
}

#[test]
fn an_unchecked_or_unrelated_sha_is_refused() {
    let w = world("b.txt");
    let missing = "c".repeat(40);
    assert!(w.push(BRANCH, &missing).is_err());
    let scratch = Scratch::at(w.dir.path(), w.remote(), "file", "sha1").expect("scratch");
    scratch.with_objects(&w.clone_path()).expect("objects");
    let head = Head {
        issue: 7,
        branch: BRANCH,
        base: &w.head,
        sha: &w.base,
    };
    assert_eq!(
        scratch.inspect(&head),
        Err(Failure::Refused("unchecked_base"))
    );
}

#[test]
fn the_token_is_only_in_the_environment_never_in_the_arguments() {
    let w = world("b.txt");
    let scratch = Scratch::at(
        w.dir.path(),
        "https://github.com/owner/name.git".into(),
        "https",
        "sha1",
    )
    .expect("scratch");
    let command = scratch.command(&["push", "--no-verify", "origin", "x:y"], Some(&w.token));
    let basic = w.token.basic();
    for arg in command.get_args() {
        let arg = arg.to_string_lossy();
        assert!(!w.token.appears_in(&arg), "{arg}");
        assert!(arg != "--force" && arg != "-f");
    }
    let envs: Vec<_> = command
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string())))
        .collect();
    assert!(envs
        .iter()
        .any(|(k, v)| k.starts_with("GIT_CONFIG_VALUE_") && v.contains(basic.as_str())));
    assert!(envs
        .iter()
        .any(|(k, v)| k == "GIT_CONFIG_GLOBAL" && v == "/dev/null"));
    assert!(command.get_args().any(|a| a == "core.hooksPath=/dev/null"));
    let bare = scratch.command(&["ls-remote"], None);
    assert!(!bare
        .get_envs()
        .any(|(k, _)| k.to_string_lossy().starts_with("GIT_CONFIG_KEY_")));
}

#[test]
fn the_fork_point_is_found_from_the_remote_base() {
    let w = world("b.txt");
    git(
        &w.dir.path().join("src"),
        &[
            "push",
            "-q",
            "../remote.git",
            &format!("{}:refs/heads/main", w.base),
        ],
    );
    let scratch = Scratch::at(w.dir.path(), w.remote(), "file", "sha1").expect("scratch");
    scratch.with_objects(&w.clone_path()).expect("objects");
    assert_eq!(scratch.fork_point("main", &w.head).expect("fork"), w.base);
    assert!(scratch.fork_point("../x", &w.head).is_err());
}
