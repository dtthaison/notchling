use super::*;
use crate::bots_checks::tests::fixture_commit;
use crate::bots_checks::GitBundler;
use crate::cluster_workspace_testkit::{git_in, Isolated};
use notchling_work::bots::outputs::OutputQuery;
use std::os::unix::fs::PermissionsExt;

struct Open(MacSandbox);

impl Sandbox for Open {
    fn ready(&self) -> bool {
        true
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        self.0.start(run, false, stop)
    }
}

struct Tiny {
    here: Arc<MacChecks>,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    home: PathBuf,
    repo: PathBuf,
    base: String,
    root: PathBuf,
    dir: PathBuf,
}

const LIB: &str = "#[test]\nfn it() {\n    BODY\n}\n";

fn wrapper(bin: &Path, name: &str) {
    let real = Path::new(env!("CARGO")).with_file_name(name);
    let file = bin.join(name);
    std::fs::write(
        &file,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn tiny(tag: &str, confined: bool) -> Tiny {
    let dir = std::fs::canonicalize(temp(tag)).unwrap();
    let home = dir.join("home");
    let bin = home.join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(home.join(".rustup")).unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/key"), "a fixture").unwrap();
    for name in ["cargo", "rustc", "rustdoc"] {
        wrapper(&bin, name);
    }
    let repo = dir.join("repo");
    let init = ["init", "-q", "-b", "main", repo.to_str().unwrap()];
    git_in(&home, None, &init);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(repo.join("tools")).unwrap();
    let files = [
        (
            "Cargo.toml",
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"tiny\"\nversion = \"0.1.0\"\n",
        ),
        (
            "tools/check.sh",
            "set -e\ncargo test --offline --locked --lib\n",
        ),
    ];
    for (name, text) in files {
        std::fs::write(repo.join(name), text).unwrap();
    }
    std::fs::write(repo.join("src/lib.rs"), LIB.replace("BODY", "")).unwrap();
    git_in(&home, Some(&repo), &["add", "-A"]);
    let base = fixture_commit(&home, &repo, None);
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .insert_item(&WorkItem::new("w1", "p", "bug", "t", 1))
        .unwrap();
    let outputs = Arc::new(OutputStore::new(&dir.join("data")));
    let root = dir.join("here");
    let sandbox = MacSandbox::new(home.clone(), dir.join("data"), root.clone());
    let here = MacChecks::new(HereParts {
        store: store.clone(),
        outputs: outputs.clone(),
        bundler: Arc::new(GitBundler::new(
            Arc::new(Isolated::new(home.clone())),
            dir.join("work"),
        )),
        sandbox: if confined {
            Arc::new(sandbox)
        } else {
            Arc::new(Open(sandbox))
        },
        room: Arc::new(FakeRoom::default()),
        root: root.clone(),
        home: home.clone(),
        now: Arc::new(|| 1_000),
    });
    Tiny {
        here,
        store,
        outputs,
        home,
        repo,
        base,
        root,
        dir,
    }
}

impl Tiny {
    fn check(&self, attempt: u32, body: &str, limit_s: u64) -> (CheckResult, String) {
        std::fs::write(self.repo.join("src/lib.rs"), LIB.replace("BODY", body)).unwrap();
        git_in(&self.home, Some(&self.repo), &["add", "-A"]);
        let head = fixture_commit(&self.home, &self.repo, Some(&self.base));
        let mut wanted = of("w1", &format!("job-{attempt}"), vec![CheckKind::Full]);
        wanted.clone = self.repo.clone();
        wanted.attempt = attempt;
        wanted.manifest.sha = head;
        wanted.manifest.base = self.base.clone();
        wanted.manifest.timeout_s = limit_s;
        let out = self.here.check(wanted).unwrap();
        let ChecksResult::Completed {
            result, outputs, ..
        } = out
        else {
            panic!("{out:?}")
        };
        let query = OutputQuery {
            item: Some("w1".into()),
            limit: 50,
            ..OutputQuery::default()
        };
        let rows = self.store.outputs(&query).unwrap();
        let row = rows.iter().find(|row| row.id() == outputs[0]).unwrap();
        let log = self.outputs.read(&row.sha).unwrap();
        assert!(!self
            .root
            .join("jobs")
            .join(format!("job-{attempt}"))
            .exists());
        (
            result.steps[0].result,
            String::from_utf8_lossy(&log).into_owned(),
        )
    }
}

#[test]
fn a_real_run_tells_a_good_commit_from_a_bad_one() {
    let r = tiny("here-open", false);
    let (result, log) = r.check(1, "", 120);
    assert_eq!(result, CheckResult::Pass, "{log}");
    let (result, log) = r.check(2, "panic!(\"broken here\");", 120);
    assert_eq!(result, CheckResult::Fail, "{log}");
    assert!(log.contains("broken here"), "{log}");
}

#[test]
fn a_run_that_never_ends_is_stopped_with_all_it_started() {
    let r = tiny("here-endless", sandbox_available());
    let (result, log) = r.check(1, "loop { std::thread::yield_now(); }", 8);
    assert_eq!(result, CheckResult::Timeout, "{log}");
    assert_eq!(end_leftovers(&r.root), 0);
}

#[test]
fn in_the_sandbox_a_commit_reaches_neither_the_network_nor_the_home_nor_other_folders() {
    if !sandbox_available() {
        return;
    }
    let r = tiny("here-fenced", true);
    let (result, log) = r.check(1, "", 120);
    assert_eq!(result, CheckResult::Pass, "{log}");
    let (result, log) = r.check(2, "panic!(\"broken here\");", 120);
    assert_eq!(result, CheckResult::Fail, "{log}");
    assert!(log.contains("broken here"), "{log}");

    let denied = "std::io::ErrorKind::PermissionDenied";
    let (result, log) = r.check(
        3,
        &format!(
            "let e = std::net::TcpStream::connect((\"127.0.0.1\", 9)).unwrap_err();\n    assert_eq!(e.kind(), {denied});"
        ),
        120,
    );
    assert_eq!(result, CheckResult::Pass, "{log}");

    let outside = r.dir.join("outside");
    let (result, log) = r.check(
        4,
        &format!(
            "let e = std::fs::write({outside:?}, \"x\").unwrap_err();\n    assert_eq!(e.kind(), {denied});"
        ),
        120,
    );
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert!(!outside.exists());

    let key = r.home.join(".ssh/key");
    let (result, log) = r.check(
        5,
        &format!(
            "let e = std::fs::read({key:?}).unwrap_err();\n    assert_eq!(e.kind(), {denied});"
        ),
        120,
    );
    assert_eq!(result, CheckResult::Pass, "{log}");
}
