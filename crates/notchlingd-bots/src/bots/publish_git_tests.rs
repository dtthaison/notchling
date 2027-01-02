use super::*;
use notchling_work::github::write::AppClient;
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT};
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
    let mut command = Command::new("/usr/bin/git");
    let out = caller_env::pass_places(command.env_clear())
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
        self.push_over(branch, sha, &[])
    }

    fn push_over(&self, branch: &str, sha: &str, own: &[String]) -> Result<(), Failure> {
        let scratch = Scratch::at(self.dir.path(), self.remote(), "file", "sha1")?;
        scratch.with_objects(&self.clone_path())?;
        let head = Head {
            issue: 7,
            branch,
            base: &self.base,
            sha,
            own,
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
        let base = scratch.fetch_base("main", &w.token).expect("base");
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
fn a_push_uses_the_app_default_branch_and_replays_after_clone_cleanup() {
    use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
    use crate::bots_publish::RealPublish;
    use crate::bots_publish_probe::{tests::FakeKeys, ProbePort};
    use crate::switches::SwitchFlag;
    use notchling_work::bots::{BotStore, Detail, State};

    let w = world("b.txt");
    git(
        &w.dir.path().join("src"),
        &[
            "push",
            "-q",
            "../remote.git",
            &format!("{}:refs/heads/release/trunk", w.base),
        ],
    );
    let write = Arc::new(FakeWrite::new("owner/name").with_default_branch("release/trunk"));
    let publisher = RealPublish::new(
        Arc::new(BotStore::in_memory_for_tests()),
        AppClient::new(write.clone()),
        Arc::new(FakeKeys),
        [
            SwitchFlag::in_memory("bots", "", true),
            SwitchFlag::in_memory("vault", "", true),
        ],
        w.dir.path().to_path_buf(),
        Arc::new(|| 1_800_000_000_000),
    )
    .with_remote(w.remote());
    let clone = w.clone_path();
    let request = |sha: &str| PublishRequest {
        item: BuildItem {
            organization: "o".into(),
            project: "p".into(),
            item: "w1".into(),
            run: None,
        },
        repo: "owner/name".into(),
        state: State::Building,
        attempt: 1,
        step: Detail::Writing,
        ordinal: None,
        action: PublishAction::Push {
            branch: BRANCH.into(),
            clone: clone.clone(),
            sha: sha.into(),
        },
    };
    let first = publisher.publish(request(&w.head)).unwrap();
    assert_eq!(first.sha.as_deref(), Some(w.head.as_str()));
    assert!(write
        .calls()
        .iter()
        .any(|(method, path)| method == "GET" && path == "/repos/owner/name"));
    fs::remove_dir_all(&clone).unwrap();
    let calls = write.calls();
    let replay = publisher.publish(request(&w.head)).unwrap();
    assert_eq!(replay.sha, first.sha);
    assert_eq!(
        publisher.publish(request(&w.base)).unwrap_err().reason,
        "publish_key_reused"
    );
    assert_eq!(write.calls(), calls);

    let probe = publisher
        .probe_push(
            &BuildItem {
                organization: "o".into(),
                project: "p".into(),
                item: "probe-8".into(),
                run: None,
            },
            "owner/name",
            8,
            1,
        )
        .unwrap();
    assert_eq!(probe.base, w.base);
    assert!(w
        .remote_refs()
        .contains(&format!("refs/heads/{} {}", probe.branch, probe.sha)));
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
fn a_second_push_replaces_only_a_commit_the_bot_pushed_itself() {
    let w = world("b.txt");
    w.push(BRANCH, &w.head).expect("first");
    let clone = w.clone_path();
    let tree = git(&clone, &["rev-parse", &format!("{}^{{tree}}", w.head)]);
    let next =
        |parent: &str, said: &str| git(&clone, &["commit-tree", &tree, "-p", parent, "-m", said]);
    let second = next(&w.head, "second");
    assert_eq!(
        w.push(BRANCH, &second),
        Err(Failure::Refused("branch_moved"))
    );
    w.push_over(BRANCH, &second, std::slice::from_ref(&w.head))
        .expect("over its own commit");
    assert_eq!(w.remote_refs(), format!("refs/heads/{BRANCH} {second}"));

    let theirs = next(&second, "by hand");
    let spec = format!("{theirs}:refs/heads/{BRANCH}");
    git(&clone, &["push", "-q", &w.remote(), &spec]);
    let third = next(&second, "third");
    assert_eq!(
        w.push_over(BRANCH, &third, &[w.head.clone(), second]),
        Err(Failure::Refused("branch_moved"))
    );
    assert_eq!(w.remote_refs(), format!("refs/heads/{BRANCH} {theirs}"));
}

#[test]
fn a_remote_that_does_not_answer_is_told_apart_from_a_refused_push() {
    let w = world("b.txt");
    let remote = w.dir.path().join("remote.git");
    fs::create_dir_all(remote.join("hooks")).expect("hooks");
    let hook = remote.join("hooks/pre-receive");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").expect("hook");
    git(&remote, &["config", "core.hooksPath", "hooks"]);
    let mut mode = fs::metadata(&hook).expect("hook").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    fs::set_permissions(&hook, mode).expect("mode");
    assert_eq!(w.push(BRANCH, &w.head), Err(Failure::Failed("publish_git")));
    fs::rename(&remote, w.dir.path().join("away.git")).expect("moved");
    assert_eq!(w.push(BRANCH, &w.head), Err(Failure::Failed("git_offline")));
}

#[test]
fn what_git_says_names_the_cause() {
    let http = |code: u16| {
        format!(
            "fatal: unable to access 'https://github.com/o/r.git/': \
             The requested URL returned error: {code}"
        )
    };
    for (said, reason) in [
        (http(401), "git_denied"),
        (http(403), "git_denied"),
        (
            format!("remote: Permission to o/r.git denied to a[bot].\n{}", http(403)),
            "git_denied",
        ),
        (
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled".into(),
            "git_denied",
        ),
        (http(301), "git_no_repo"),
        (http(404), "git_no_repo"),
        (
            "remote: Repository not found.\nfatal: repository 'https://github.com/o/r.git/' not found".into(),
            "git_no_repo",
        ),
        (http(429), "git_offline"),
        (http(503), "git_offline"),
        (
            "fatal: unable to access 'https://github.com/o/r.git/': Could not resolve host: github.com".into(),
            "git_offline",
        ),
        (
            "fatal: the remote end hung up unexpectedly".into(),
            "git_offline",
        ),
        (
            " ! [remote rejected] x -> agent/7-timed out (hook declined)\nerror: failed to push some refs to 'r'".into(),
            "publish_git",
        ),
        (String::new(), "publish_git"),
    ] {
        assert_eq!(cause_of(&said), Failure::Failed(reason), "{said}");
    }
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

#[cfg(unix)]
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
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/tmp", w.dir.path().join("clone.git/objects/link"))
            .expect("link");
        assert_eq!(
            w.push(BRANCH, &w.head),
            Err(Failure::Refused("publish_objects"))
        );
    }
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
        own: &[],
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
    let known =
        |value: &std::ffi::OsString| caller_env::DEVELOPER_FOLDERS.iter().any(|f| value == f);
    for (name, wanted) in [
        ("TMPDIR", std::env::var_os("TMPDIR")),
        (
            caller_env::DEVELOPER_DIR,
            std::env::var_os(caller_env::DEVELOPER_DIR).filter(known),
        ),
    ] {
        let passed = bare.get_envs().find(|(k, _)| *k == name);
        let passed = passed.and_then(|(_, v)| v.map(|v| v.to_owned()));
        assert_eq!(passed, wanted, "{name}");
    }
}

#[test]
fn fetch_uses_the_installation_header_only_in_git_config_environment() {
    let w = world("b.txt");
    let remote = "https://github.com/owner/name.git";
    let scratch = Scratch::at(w.dir.path(), remote.into(), "https", "sha1").unwrap();
    let command = scratch.fetch_command("release/trunk", &w.token).unwrap();
    assert!(command.get_args().any(|arg| arg == "fetch"));
    assert!(command.get_args().any(|arg| arg == remote));
    assert!(command
        .get_args()
        .all(|arg| !w.token.appears_in(&arg.to_string_lossy())));
    let header = format!("Authorization: Basic {}", w.token.basic().as_str());
    for (key, value) in [
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "http.https://github.com/.extraHeader"),
        ("GIT_CONFIG_VALUE_0", header.as_str()),
    ] {
        assert!(command
            .get_envs()
            .any(|(k, v)| k == key && v.is_some_and(|v| v == value)));
    }
}

#[test]
fn the_probe_commit_uses_localized_file_text() {
    let w = world("b.txt");
    let scratch = Scratch::at(w.dir.path(), w.remote(), "file", "sha1").unwrap();
    scratch.with_objects(&w.clone_path()).unwrap();
    let sha = scratch.probe_commit(&w.base, 7).unwrap();
    let file = scratch
        .local(&["show", &format!("{sha}:changes/probe-7.txt")])
        .unwrap();
    assert_eq!(
        file,
        format!("{}\n", word("bots-publish-probe-file")).as_bytes()
    );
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
    assert_eq!(
        scratch.fork_point("main", &w.head, &w.token).expect("fork"),
        w.base
    );
    assert!(scratch.fork_point("../x", &w.head, &w.token).is_err());
}

#[path = "publish_hold_tests.rs"]
mod hold;
