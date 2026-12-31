use super::*;
use notchling_engine::machines::process::ProcessRunner;

const TEST: &str = "repro_issue_9";
const CONFIG: &str = "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n[source.vendored-sources]\ndirectory = \"vendor\"\n";
const NOTES: &str = "   Vendoring a v1.0.0 to vendor/a\nTo use vendored sources, add this to your .cargo/config.toml for this project:\n\n";
const COPY: &str = "directory = \"vendor\"";
const FAILED: &str = "test repro_issue_9 ... FAILED\n\nfailures:\n\n---- repro_issue_9 stdout ----\n\nthread 'repro_issue_9' (12) panicked at tests/repro_issue_9.rs:3:5:\nassertion `left == right` failed\n  left: 2\n right: 3\nnote: run with\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\n";

#[derive(Debug)]
struct Saw {
    argv: Vec<String>,
    config: Option<String>,
    marks: Option<PathBuf>,
    kept: bool,
}

type Seen = Arc<Mutex<Vec<Saw>>>;

fn tiny() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"tiny\"\nversion = \"0.1.0\"\n",
        ),
        ("src/lib.rs", "pub fn two() -> u8 {\n    2\n}\n"),
        (
            "rust-toolchain.toml",
            include_str!("../../../../rust-toolchain.toml"),
        ),
        (
            "tests/repro_issue_9.rs",
            "#[test]\nfn repro_issue_9() {\n    assert_eq!(tiny::two(), 3);\n}\n",
        ),
    ] {
        let at = dir.path().join("project").join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    dir
}

fn runs(dir: &Path, pids: Pids) -> GitRun {
    let scratch = dir.canonicalize().unwrap().join("scratch");
    GitRun::new(Arc::new(ProcessRunner), scratch, Vec::new(), pids)
}

fn directory(at: &str) -> String {
    format!("directory = \"{at}\"")
}

fn made_up(dir: &Path, prints: &'static str) -> (GitRun, Seen) {
    let seen = Seen::default();
    let (kept, scratch) = (seen.clone(), dir.canonicalize().unwrap().join("scratch"));
    let mut run = runs(dir, Pids::of(Vec::new)).sandboxed(true);
    run.step = Box::new(move |set, plan, _, _, _| {
        let argv = set.steps[0].run.clone();
        let fetches = set.name == REPRO_FETCH;
        let mut output = if fetches { NOTES } else { FAILED }.to_string();
        if fetches && !argv.iter().any(|a| a == "--quiet") {
            let prints = prints.replace(COPY, &directory(argv.last().unwrap()));
            match plan.stdout.as_deref() {
                Some(mut apart) => apart.write_all(prints.as_bytes()).unwrap(),
                None => output.push_str(&prints),
            }
        }
        kept.lock().unwrap().push(Saw {
            argv,
            config: std::fs::read_to_string(plan.temp.join(".cargo/config.toml")).ok(),
            marks: plan.marks.clone(),
            kept: scratch.join("marks.json").is_file(),
        });
        StepResult {
            id: "s".into(),
            layer: None,
            verdict: if fetches {
                Verdict::Pass
            } else {
                Verdict::Fail
            },
            exit: Some(if fetches { 0 } else { 101 }),
            ms: 1,
            output,
            output_cut: false,
        }
    });
    (run, seen)
}

fn tried(run: &GitRun, dir: &Path) -> TestRun {
    let project = dir.canonicalize().unwrap().join("project");
    let limit = Duration::from_secs(180);
    run.run(&project, TEST, limit, &CancelToken::new())
}

#[cfg(unix)]
#[test]
fn what_cargo_vendor_prints_is_where_the_test_finds_its_packages() {
    let dir = tiny();
    let (run, seen) = made_up(dir.path(), CONFIG);
    let ran = tried(&run, dir.path());
    let seen = seen.lock().unwrap();
    assert!(matches!(ran, TestRun::Failed { .. }), "{ran:?} {seen:?}");
    assert_eq!(seen[0].argv[..2], ["cargo", "vendor"]);
    assert_eq!(seen[1].argv[..2], ["cargo", "test"]);
    let made = directory(seen[0].argv.last().unwrap());
    assert_eq!(seen[1].config, Some(CONFIG.replace(COPY, &made)));
}

#[test]
fn packages_from_a_folder_that_vendor_did_not_make_are_refused() {
    for prints in [
        "[source.vendored-sources]\ndirectory = \"elsewhere\"\n",
        "[source.vendored-sources]\ndirectory = \"vendor/a\"\n",
        "[source.vendored-sources]\ndirectory-more = \"vendor\"\n",
        "[source.vendored-sources]\ndirectory = \"vendor\"\ndirectory = \"elsewhere\"\n",
    ] {
        let dir = tiny();
        let (run, seen) = made_up(dir.path(), prints);
        assert_eq!(tried(&run, dir.path()), TestRun::Broken, "{prints}");
        assert_eq!(seen.lock().unwrap().len(), 1, "{prints}");
    }
}

#[test]
fn a_test_that_fails_while_it_sets_up_reproduces_nothing() {
    for source in [
        "fn set_up() {\n\n    assert!(ready());\n}\n\n#[test]\nfn repro_issue_9() {\n    set_up();\n}\n",
        "#[test]\nfn repro_issue_9() { let got: Option<u8> = None; got\n   .unwrap();\n}\n",
        "",
    ] {
        let dir = tiny();
        let test = dir.path().join("project/tests/repro_issue_9.rs");
        std::fs::write(test, source).unwrap();
        let (run, _) = made_up(dir.path(), "");
        assert_eq!(tried(&run, dir.path()), TestRun::Broken, "{source}");
    }
}

#[test]
fn the_folders_of_a_daemon_that_is_gone_are_removed_at_the_next_start() {
    let dir = tiny();
    let (run, _) = made_up(dir.path(), "");
    let (root, project) = (run.scratch.clone(), dir.path().join("project"));
    make_marks(&root).unwrap();
    for folder in ["run-old/vendor/a", "run-older", "keep"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("lib.rs"), "x").unwrap();
    }
    std::fs::write(root.join("run-file"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&project, root.join("run-link")).unwrap();
    run.sweep();
    let there = |name: &str| root.join(name).symlink_metadata().is_ok();
    assert!(!there("run-old") && !there("run-older"));
    assert!(there("keep") && there("run-file") && there("marks.json"));
    assert!(project.join("Cargo.toml").is_file());

    std::fs::create_dir_all(root.join("run-now")).unwrap();
    run.sweep();
    assert!(there("run-now"), "only the first start clears");
}

#[test]
fn a_project_without_dependencies_needs_no_vendored_config_and_goes_on() {
    let dir = tiny();
    let (run, seen) = made_up(dir.path(), "");
    let ran = tried(&run, dir.path());
    let seen = seen.lock().unwrap();
    assert!(matches!(ran, TestRun::Failed { .. }), "{ran:?} {seen:?}");
    assert_eq!((seen.len(), &seen[1].config), (2, &None));
}

#[test]
fn anything_but_a_source_config_from_cargo_vendor_ends_the_reproduction() {
    for prints in ["odd\n", "[source.vendored-sources]\nlinker = \"x\"\n"] {
        let dir = tiny();
        let (run, seen) = made_up(dir.path(), prints);
        assert_eq!(tried(&run, dir.path()), TestRun::Broken, "{prints}");
        assert_eq!(seen.lock().unwrap().len(), 1, "{prints}");
    }
}

fn with_a_registry(lines: &str) -> String {
    let own = "[source.\"registry+https://example.invalid/index\"]";
    CONFIG.replacen("\n\n", &format!("\n\n{own}\n{lines}\n\n"), 1)
}

#[test]
fn a_registry_other_than_crates_io_is_vendored_too() {
    for value in [
        "https://example.invalid/index",
        "sparse+https://example.invalid/index/",
        "ssh://git@example.invalid:22/a%20b.git?x=1&y='2'",
        "company-crates",
    ] {
        let lines = format!("registry = \"{value}\"\nreplace-with = \"vendored-sources\"");
        let text = with_a_registry(&lines);
        let kept = vendored_config(&text, Path::new("vendor"));
        assert_eq!(kept, Some(text.clone()), "{value}");
    }
}

#[test]
fn a_registry_that_is_no_plain_value_or_a_source_that_isnt_vendored_is_refused() {
    let plain = "\"https://example.invalid/index\"";
    let vendored = "replace-with = \"vendored-sources\"";
    for (value, rest) in [
        ("\"\"", vendored),
        ("\"https://example.invalid/a b\"", vendored),
        ("\"a\\\"b\"", vendored),
        ("\"a\", token = \"b\"", vendored),
        ("[\"a\"]", vendored),
        ("\"\"\"\na\"\"\"", vendored),
        (plain, "replace-with = \"elsewhere\""),
        (plain, "replace-with-more = \"vendored-sources\""),
        (plain, ""),
    ] {
        let text = with_a_registry(&format!("registry = {value}\n{rest}"));
        assert_eq!(vendored_config(&text, Path::new("vendor")), None, "{text}");
    }
}

#[test]
fn a_reproduction_leaves_its_marks_on_disk_for_the_next_daemon() {
    let dir = tiny();
    let (run, seen) = made_up(dir.path(), "");
    tried(&run, dir.path());
    let seen = seen.lock().unwrap();
    let root = dir.path().canonicalize().unwrap().join("scratch");
    assert!(!seen.is_empty());
    for saw in seen.iter() {
        assert_eq!(saw.marks.as_ref(), Some(&root), "{saw:?}");
        assert!(saw.kept, "{saw:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reproduction_that_outlived_its_daemon_is_ended_at_the_next_start() {
    use notchling_work::checks::runner::command;
    use std::io::BufRead;
    if !sandbox_available() {
        return;
    }
    let dir = tiny();
    let before = runs(dir.path(), Pids::of(Vec::new));
    make_marks(&before.scratch).unwrap();
    let run = before.scratch.join("run-1");
    std::fs::create_dir_all(&run).unwrap();
    let plan = before.plan(&dir.path().join("project"), run.clone(), run);
    let set = ResolvedSet {
        name: REPRO.into(),
        budget_seconds: 60,
        steps: Vec::new(),
        env_pass: Vec::new(),
        network: false,
        loopback: false,
        writes: Vec::new(),
        scripts: BTreeMap::new(),
        ci: BTreeMap::new(),
    };
    let script = "$| = 1; print \"up\\n\"; sleep 60";
    let argv = ["/usr/bin/perl", "-e", script].map(String::from);
    let mut cmd = command(&set, &argv, &plan, &[], &|_| None);
    let mut child = cmd.stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    let mut said = std::io::BufReader::new(child.stdout.take().unwrap());
    said.read_line(&mut line).unwrap();
    let pid = child.id();
    runs(dir.path(), Pids::of(move || vec![pid])).sweep();
    let ended = child.try_wait().unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(line, "up\n");
    assert!(ended.is_some(), "it still ran after the next start");
}

#[cfg(target_os = "macos")]
#[test]
fn the_real_cargo_vendors_a_crate_without_dependencies_and_its_test_runs() {
    let home = std::env::var("HOME").unwrap_or_default();
    let there = |rel: &str| Path::new(&home).join(rel).exists();
    if !sandbox_available() || !there(".cargo/bin/cargo") || !there(".rustup/toolchains") {
        return;
    }
    let dir = tiny();
    let ran = tried(&runs(dir.path(), Pids::of(Vec::new)), dir.path());
    assert!(matches!(ran, TestRun::Failed { .. }), "{ran:?}");
}
