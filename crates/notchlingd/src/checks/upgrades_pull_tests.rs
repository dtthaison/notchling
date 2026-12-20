use super::*;
#[cfg(unix)]
use std::path::PathBuf;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

#[test]
fn raw_diff_lines_become_changes_with_deletions_carrying_no_blob() {
    let raw = format!(
        ":100644 100644 {A} {B} M\0src/lib.rs\0:000000 100755 {NO_FILE} {B} A\0tools/run.sh\0:100644 000000 {A} {NO_FILE} D\0old.cfg\0"
    );
    let changes = parse_raw(raw.as_bytes()).unwrap();
    assert_eq!(
        changes,
        vec![
            RawChange {
                path: "src/lib.rs".into(),
                mode: "100644".into(),
                blob: Some(B.into()),
            },
            RawChange {
                path: "tools/run.sh".into(),
                mode: "100755".into(),
                blob: Some(B.into()),
            },
            RawChange {
                path: "old.cfg".into(),
                mode: "100644".into(),
                blob: None,
            },
        ]
    );
    assert!(parse_raw(b":100644 M\0a\0").is_err());
    assert!(parse_raw(format!(":100644 100644 {A} {B} M\0").as_bytes()).is_err());
    assert!(parse_raw(&[0xff, 0xfe]).is_err());
    assert!(parse_raw(b"").unwrap().is_empty());
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[cfg(unix)]
fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-upgrade-pull-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("keep.txt"), "keep\n").unwrap();
    std::fs::write(dir.join("gone.txt"), "gone\n").unwrap();
    std::fs::write(dir.join("edit.txt"), "before\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    let base = git(&dir, &["rev-parse", "HEAD"]);
    git(&dir, &["update-ref", "refs/remotes/origin/HEAD", &base]);
    git(&dir, &["checkout", "-q", "-b", "agent/checks-x"]);
    dir
}

#[test]
#[cfg(unix)]
fn the_branch_commits_become_files_against_the_merge_base_with_origin_head() {
    let dir = repo("changes");
    let base = git(&dir, &["rev-parse", "HEAD"]);
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    std::fs::write(dir.join("edit.txt"), "after\n").unwrap();
    std::fs::write(dir.join("deny.toml"), [0u8, 1, 2, 255]).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "one"]);
    std::fs::write(dir.join("edit.txt"), "after twice\n").unwrap();
    git(&dir, &["commit", "-q", "-am", "two"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let (found, mut files) = git_changes(&dir, &head).unwrap();
    assert_eq!(found, base);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let shown: Vec<(&str, Option<&[u8]>)> = files
        .iter()
        .map(|f| (f.path.as_str(), f.bytes.as_deref()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("deny.toml", Some(&[0u8, 1, 2, 255][..])),
            ("edit.txt", Some(&b"after twice\n"[..])),
            ("gone.txt", None),
        ]
    );
    assert!(files.iter().all(|f| f.mode == "100644"));
    assert!(git_changes(&dir, "HEAD").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn git_output_is_bounded_by_size_and_time() {
    let dir = repo("limits");
    std::fs::write(dir.join("big"), vec![0; MAX_BYTES + 1]).unwrap();
    let id = git(&dir, &["hash-object", "-w", "big"]);
    assert_eq!(
        git_bytes(&dir, &["cat-file", "blob", &id]).unwrap_err(),
        t::inbox::upgrade_pull_large()
    );
    assert_eq!(
        git_bytes_within(&dir, &["status"], std::time::Duration::ZERO).unwrap_err(),
        t::inbox::upgrade_pull_timeout()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bot_pulls_looks_up_the_configured_repository_before_opening() {
    struct Expected;
    impl Proposer for Expected {
        fn open(
            &self,
            _: Option<&str>,
            _: &Repo,
            _: &notchling_engine::delivery::edit::Edit,
        ) -> Result<Opened, Failure> {
            panic!()
        }
        fn open_tree(
            &self,
            project: Option<&str>,
            _: &Repo,
            _: &TreePull,
        ) -> Result<Opened, Failure> {
            assert_eq!(project, Some("right"));
            Err(Failure::Github("vault_off"))
        }
    }
    let pulls = BotPulls {
        make: Arc::new(|| {
            Some((
                Arc::new(Expected),
                Arc::new(|| {
                    vec![
                        ("other".into(), "o/s".into()),
                        ("right".into(), "o/r".into()),
                    ]
                }),
            ))
        }),
    };
    let tree = TreePull {
        branch: "agent/checks-x",
        parent: A,
        title: "x",
        body: "",
        files: &[],
    };
    assert_eq!(
        pulls
            .open(&Repo::parse("o/r").unwrap(), &tree)
            .unwrap_err()
            .reason(),
        "vault_off"
    );
    assert_eq!(
        pulls
            .open(&Repo::parse("o/missing").unwrap(), &tree)
            .unwrap_err()
            .reason(),
        "no_bot_project"
    );
}

#[cfg(unix)]
#[test]
fn approval_follows_the_committed_script_and_the_sets_that_inherit_it() {
    let dir = repo("sets");
    std::fs::create_dir_all(dir.join(".notchling")).unwrap();
    let path = dir.join(".notchling/checks.json");
    std::fs::write(&path,r#"{"version":1,"sets":{"fast":{"steps":[{"id":"run","run":["python3","verify.py"]}]},"full":{"extends":"fast","steps":[{"id":"other","run":["cargo","test"]}]}}}"#).unwrap();
    std::fs::write(dir.join("verify.py"), "first").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "first"]);
    let base = git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("verify.py"), "second").unwrap();
    git(&dir, &["commit", "-qam", "second"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(path, "{}").unwrap();
    let before = approval::git_config(&dir, &base).unwrap();
    let after = approval::git_config(&dir, &head).unwrap();
    assert_eq!(
        approval::changed(&before, &after).unwrap(),
        ["fast", "full"]
    );
    assert!(approval::changed(&after, &after).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
