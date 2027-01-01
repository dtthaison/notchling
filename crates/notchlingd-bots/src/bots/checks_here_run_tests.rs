use super::*;
use crate::bots_checks::tests::fixture_commit;
use crate::bots_checks::GitBundler;
use crate::cluster_workspace_testkit::{git_in, Isolated};
use notchling_work::bots::outputs::OutputQuery;
use std::os::unix::fs::PermissionsExt;

pub(super) struct Tiny {
    here: Arc<MacChecks>,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    pub(super) home: PathBuf,
    pub(super) repo: PathBuf,
    pub(super) base: String,
    root: PathBuf,
}

const LIB: &str = "#[test]\nfn it() {\n    BODY\n}\n";
const SCRIPT: &str =
    "cargo test --offline --locked --workspace --no-fail-fast --lib -- --show-output 2>&1 \
    | tee -a \"$NOTCHLING_CHECK_PROGRAMS\"
[ \"${PIPESTATUS[0]}\" -eq 0 ] && exit 0
printf '%s\\t%s\\n' '-p far --lib' port >> \"$NOTCHLING_CHECK_FAILED\"
exit 3
";

const NARROW: &str = "cargo test --offline --locked --workspace --no-fail-fast --lib \
    --config \"$NOTCHLING_CHECK_TESTS\" -- --show-output 2>&1 | tee -a \"$NOTCHLING_CHECK_PROGRAMS\"\n\
    exit \"${PIPESTATUS[0]}\"\n";
const SCOPE: &str = include_str!("../../../../tools/ci/scope.py");

fn own_programs() -> Pids {
    Pids::started_here(Vec::new())
}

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

fn package(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
}

fn locked(name: &str, needs: &str) -> String {
    format!("\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n{needs}")
}

pub(super) fn tiny(tag: &str) -> Tiny {
    let dir = std::fs::canonicalize(temp(tag)).unwrap();
    let home = dir.join("home");
    let bin = home.join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/key"), "a fixture").unwrap();
    let tools = Path::new(env!("CARGO")).ancestors().nth(2).unwrap();
    std::os::unix::fs::symlink(tools, home.join(".rustup")).unwrap();
    for name in ["cargo", "rustc", "rustdoc"] {
        wrapper(&bin, name);
    }
    let repo = dir.join("repo");
    let init = ["init", "-q", "-b", "main", repo.to_str().unwrap()];
    git_in(&home, None, &init);
    let lock = [
        "version = 4\n".to_string(),
        locked("far", ""),
        locked("near", ""),
        locked("tiny", "dependencies = [\n \"near\",\n]\n"),
    ]
    .concat();
    let files = [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n".to_string(),
        ),
        ("Cargo.lock", lock),
        ("tools/check.sh", SCRIPT.to_string()),
        ("crates/far/Cargo.toml", package("far")),
        (
            "crates/far/src/lib.rs",
            "#[test]\nfn place() {\n    println!(\"PLACE {}\", env!(\"CARGO_MANIFEST_DIR\"));\n}\n"
                .to_string(),
        ),
        ("crates/near/Cargo.toml", package("near")),
        ("crates/near/src/lib.rs", "pub fn near() {}\n".to_string()),
        (
            "crates/tiny/Cargo.toml",
            format!(
                "{}[dependencies]\nnear = {{ path = \"../near\" }}\n",
                package("tiny")
            ),
        ),
        (
            "crates/tiny/src/lib.rs",
            LIB.replace("BODY", "near::near();"),
        ),
    ];
    for (name, text) in files {
        let file = repo.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    git_in(&home, Some(&repo), &["add", "-A"]);
    let base = fixture_commit(&home, &repo, None);
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .insert_item(&WorkItem::new("w1", "p", "bug", "t", 1))
        .unwrap();
    let outputs = Arc::new(OutputStore::new(&dir.join("data")));
    let root = home.join("Library/Caches/Notchling/checks-1");
    let here = MacChecks::new(HereParts {
        store: store.clone(),
        outputs: outputs.clone(),
        bundler: Arc::new(GitBundler::new(
            Arc::new(Isolated::new(home.clone())),
            dir.join("work"),
        )),
        sandbox: Arc::new(MacSandbox::new(
            home.clone(),
            dir.join("data"),
            root.clone(),
            own_programs(),
        )),
        room: Arc::new(FakeRoom::default()),
        root: root.clone(),
        short: short_root(),
        home: home.clone(),
        now: Arc::new(crate::acting_ops::now_ms),
    });
    Tiny {
        here,
        store,
        outputs,
        home,
        repo,
        base,
        root,
    }
}

impl Tiny {
    fn save(&self, name: &str, text: &str) {
        std::fs::write(self.repo.join(name), text).unwrap();
        git_in(&self.home, Some(&self.repo), &["add", "-A"]);
    }

    fn start(&self, attempt: u32, body: &str, limit_s: u64) -> Result<ChecksResult, BuildFailure> {
        self.save("crates/tiny/src/lib.rs", &LIB.replace("BODY", body));
        let head = fixture_commit(&self.home, &self.repo, Some(&self.base));
        let mut wanted = of("w1", &format!("job-{attempt}"), vec![CheckKind::Full]);
        wanted.clone = self.repo.clone();
        wanted.attempt = attempt;
        wanted.manifest.sha = head;
        wanted.manifest.base = self.base.clone();
        wanted.manifest.timeout_s = limit_s;
        self.here.check(wanted)
    }

    fn check(&self, attempt: u32, body: &str) -> (CheckResult, Vec<String>, String) {
        let out = self.start(attempt, body, 120).unwrap();
        let ChecksResult::Completed {
            result, outputs, ..
        } = out
        else {
            panic!("{out:?}")
        };
        let rows = self.store.outputs(&of_item()).unwrap();
        let row = rows.iter().find(|row| row.id() == outputs[0]).unwrap();
        let log = self.outputs.read(&row.sha).unwrap();
        assert_eq!(
            std::fs::read_dir(self.root.join("jobs")).unwrap().count(),
            0
        );
        (
            result.steps[0].result,
            result.steps[0].excused.clone(),
            String::from_utf8_lossy(&log).into_owned(),
        )
    }
}

fn of_item() -> OutputQuery {
    OutputQuery {
        item: Some("w1".into()),
        limit: 50,
        ..OutputQuery::default()
    }
}

fn builds(log: &str, name: &str) -> bool {
    log.contains(&format!("Compiling {name} v"))
}

#[test]
fn a_second_attempt_builds_only_what_changed_and_knows_its_own_place() {
    if !sandbox_available() {
        return;
    }
    let r = tiny("here-warm-run");
    let (result, _, log) = r.check(1, "near::near(); assert!(true);");
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert!(builds(&log, "tiny") && !builds(&log, "near"), "{log}");
    assert_eq!(std::fs::read_dir(r.root.join("warm")).unwrap().count(), 1);
    let place = |log: &str| {
        let at = log.split("PLACE ").nth(1).unwrap_or_default();
        at.split_whitespace().next().unwrap_or_default().to_string()
    };
    let first = place(&log);
    assert!(first.contains("/rooms/"), "{log}");
    let (result, _, log) = r.check(2, "panic!(\"broken here\");");
    assert_eq!(result, CheckResult::Fail, "{log}");
    assert!(log.contains("broken here"), "{log}");
    assert!(builds(&log, "tiny") && !builds(&log, "near"), "{log}");
    assert_ne!(place(&log), first);
}

#[test]
fn a_run_that_never_ends_is_stopped_with_a_program_that_left_its_group() {
    if !sandbox_available() {
        return;
    }
    let r = tiny("here-endless");
    let leaves = "use POSIX; setsid() > 0 or exit 1; exec '/usr/bin/tail', '-f', '/dev/null'";
    let body = format!(
        "use std::io::Write;
    let left = std::process::Command::new(\"/usr/bin/perl\").args([\"-e\", {leaves:?}]).spawn().unwrap();
    writeln!(std::io::stderr(), \"LEFT {{}}.\", left.id()).unwrap();
    loop {{ std::thread::yield_now(); }}"
    );
    let failed = r.start(1, &body, 20 / SLOW_TIMES).unwrap_err();
    assert_eq!(failed.reason, slow_here("full"));
    let rows = r.store.outputs(&of_item()).unwrap();
    let log = r.outputs.read(&rows[0].sha).unwrap();
    let log = String::from_utf8_lossy(&log);
    let left = log.split("LEFT ").nth(1).and_then(|t| t.split('.').next());
    let left: i32 = left.and_then(|id| id.parse().ok()).expect("its id");
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while unsafe { libc::kill(left, 0) } == 0 {
        assert!(std::time::Instant::now() < until, "{left} still runs");
        std::thread::yield_now();
    }
}

#[test]
fn a_hostile_test_reaches_nothing_outside() {
    if !sandbox_available() {
        return;
    }
    let r = tiny("here-fenced");
    let mut victim = std::process::Command::new("/bin/cat")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = server.local_addr().unwrap().port();
    let away = std::fs::canonicalize(temp("here-fenced-away")).unwrap();
    std::fs::write(away.join("secret"), "a fixture").unwrap();
    let (secret, written) = (away.join("secret"), away.join("written"));
    let key = r.home.join(".ssh/key");
    let warm = r.root.join("warm");
    let planted = warm.join("planted");
    let pid = victim.id();
    let body = format!(
        "let denied = |e: std::io::Error| assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    for path in [{secret:?}, {key:?}] {{ denied(std::fs::read(path).unwrap_err()); }}
    for path in [{written:?}, {planted:?}] {{ denied(std::fs::write(path, \"x\").unwrap_err()); }}
    denied(std::fs::read_dir({warm:?}).unwrap_err());
    denied(std::net::TcpStream::connect((\"127.0.0.1\", {port})).unwrap_err());
    let kill = std::process::Command::new(\"/bin/kill\").args([\"-9\", \"{pid}\"]).status().unwrap();
    assert!(!kill.success());"
    );
    let (result, _, log) = r.check(1, &body);
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert!(victim.try_wait().unwrap().is_none());
    assert!(!written.exists());
    drop(victim.stdin.take());
    victim.wait().unwrap();
}

#[test]
fn a_test_has_a_short_folder_for_its_sockets_and_nothing_of_it_stays() {
    use std::os::unix::net::UnixListener;
    if !sandbox_available() {
        return;
    }
    let r = tiny("here-short");
    let beside = short_root().join(format!("nl-beside-{}", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    let outside = UnixListener::bind(&beside).unwrap();
    outside.set_nonblocking(true).unwrap();
    let body = format!(
        "use std::os::unix::net::{{UnixListener, UnixStream}};
    let temp = std::env::temp_dir();
    println!(\"SHORT {{}}\", temp.display());
    let server = UnixListener::bind(temp.join(\"s\")).unwrap();
    let client = UnixStream::connect(temp.join(\"s\")).unwrap();
    server.accept().unwrap();
    UnixStream::pair().unwrap();
    drop(client);
    let denied = |e: std::io::Error| assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    denied(UnixStream::connect({beside:?}).unwrap_err());
    denied(std::fs::read_dir(temp.parent().unwrap()).unwrap_err());
    std::fs::write(temp.join(\"stays\"), \"x\").unwrap();
    let locked = std::process::Command::new(\"/usr/bin/chflags\").arg(\"uchg\").arg(temp.join(\"stays\")).status();
    assert!(locked.unwrap().success());"
    );
    let ran = r.check(1, &body);
    let reached = outside.accept().is_ok();
    std::fs::remove_file(&beside).unwrap();
    let (result, _, log) = ran;
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert!(!reached);
    let short = log.split("SHORT ").nth(1).unwrap_or_default();
    let short = Path::new(short.split_whitespace().next().unwrap_or_default());
    assert!(short.starts_with(short_root()), "{log}");
    let own = short
        .ancestors()
        .find(|up| up.parent() == Some(&short_root()));
    assert!(!own.unwrap().exists(), "{own:?}");
    assert_eq!(std::fs::read_dir(r.root.join("short")).unwrap().count(), 0);
}

#[test]
fn only_the_tests_the_change_can_reach_run_and_the_result_says_so() {
    if !sandbox_available() {
        return;
    }
    let mut r = tiny("here-narrow");
    std::fs::create_dir_all(r.repo.join("tools/ci")).unwrap();
    r.save("tools/ci/scope.py", SCOPE);
    r.save("tools/check.sh", NARROW);
    r.base = fixture_commit(&r.home, &r.repo, Some(&r.base));
    let out = r.start(1, "println!(\"THIS ONE RAN\");", 120).unwrap();
    let ChecksResult::Completed { result, .. } = &out else {
        panic!("{out:?}")
    };
    let part = result.steps[0].part.as_ref().unwrap();
    assert_eq!(part.crates, ["tiny"]);
    assert!(!part.wide);
    let (_, _, log) = r.check(2, "println!(\"THIS ONE RAN\"); assert!(true);");
    assert!(log.contains("THIS ONE RAN"), "{log}");
    assert!(!log.contains("PLACE "), "{log}");
    assert!(!builds(&log, "near"), "{log}");
}

#[test]
fn a_test_that_passes_when_it_runs_again_passes_the_check_and_is_named() {
    if !sandbox_available() {
        return;
    }
    let mut r = tiny("here-again");
    let script = SCRIPT.replace("'-p far --lib' port", "'-p tiny --lib' it");
    r.save("tools/check.sh", &script);
    r.base = fixture_commit(&r.home, &r.repo, Some(&r.base));
    let body =
        "let left = std::path::PathBuf::from(std::env::var(\"HOME\").unwrap()).join(\"left\");
    std::fs::create_dir(&left).unwrap();
    std::fs::write(left.join(\"file\"), \"x\").unwrap();
    let run = |program: &str, word: &str, at: &std::path::Path| {
        let done = std::process::Command::new(program).arg(word).arg(at).status();
        assert!(done.unwrap().success());
    };
    run(\"/usr/bin/chflags\", \"uchg\", &left.join(\"file\"));
    run(\"/bin/chmod\", \"0\", &left);
    let alone = std::env::args().any(|word| word == \"--exact\");
    assert!(alone, \"not alone\");";
    let (result, excused, log) = r.check(1, body);
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert!(excused.is_empty() && log.contains("not alone"));
    assert!(
        log.ends_with("\nFailed, then passed when run again:\nit\n"),
        "{log}"
    );
    let body = "let seen = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/seen\");
    assert!(std::fs::File::create_new(seen).is_err(), \"no file yet\");";
    let (result, _, log) = r.check(2, body);
    assert_eq!(result, CheckResult::Fail, "{log}");
    assert!(
        log.ends_with("not known to fail without this change:\nit\n"),
        "{log}"
    );
}

#[test]
fn a_test_that_fails_on_the_base_too_is_excused_by_name_and_hides_nothing_else() {
    if !sandbox_available() {
        return;
    }
    let mut r = tiny("here-excused");
    r.save(
        "crates/far/src/lib.rs",
        "#[test]\nfn port() {\n    std::net::TcpListener::bind((\"127.0.0.1\", 0)).unwrap();\n}\n",
    );
    r.base = fixture_commit(&r.home, &r.repo, Some(&r.base));
    let (result, excused, log) = r.check(1, "near::near();");
    assert_eq!(result, CheckResult::Pass, "{log}");
    assert_eq!(excused, ["port"]);
    let (result, excused, log) = r.check(2, "panic!(\"broken here\");");
    assert_eq!(result, CheckResult::Fail, "{log}");
    assert!(excused.is_empty());
    assert!(log.contains("it is not clear how these ended"), "{log}");
}
