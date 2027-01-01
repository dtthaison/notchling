use super::*;
use notchling_engine::machines::runner::{Call, CommandResult};
use notchling_work::bots::marks::Mark;
use notchling_work::bots::proof::{CheckStep, ResultV1};
use std::sync::Mutex;

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TEST_FILE: &str = "crates/widget/tests/repro_issue_7.rs";

struct Git {
    calls: Mutex<Vec<Vec<String>>>,
}

impl Runner for Git {
    fn run(&self, call: &Call) -> CommandResult {
        self.calls.lock().unwrap().push(call.argv.clone());
        let out = match call.argv.last().map(String::as_str) {
            Some("--version") => "git version 2.39.5 (Apple Git-154)\n",
            Some("HEAD") => SHA,
            Some("HEAD~2") => BASE,
            _ => "",
        };
        CommandResult::new(0, out, "")
    }
}

struct Dispatch {
    answer: Mutex<Option<Result<ChecksResult, BuildFailure>>>,
    asked: Mutex<Vec<CheckRequest>>,
}

impl Checks for Dispatch {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.asked.lock().unwrap().push(request);
        self.answer
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Ok(ChecksResult::NoMachine))
    }
}

struct Rig {
    pub dir: tempfile::TempDir,
    git: Arc<Git>,
    dispatch: Arc<Dispatch>,
    remote: ClusterRemote,
}

fn machine(id: &str, online: bool) -> Machine {
    Machine {
        id: id.into(),
        online,
        publisher: false,
        worker: true,
        tools: vec!["runner".into()],
        running: 0,
    }
}

fn rig(answer: Result<ChecksResult, BuildFailure>, online: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = dir.path().join("crates/widget");
    std::fs::create_dir_all(crate_dir.join("tests")).unwrap();
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"widget-core\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(TEST_FILE),
        "#[test]\nfn repro_issue_7() {\n    assert_eq!(1, 2);\n}\n",
    )
    .unwrap();
    let store = Arc::new(BotStore::open(dir.path()).unwrap());
    let mark = Mark {
        node: "m1".into(),
        kind: MarkKind::Checks,
        at_once: 1,
    };
    store.set_mark("org-a", &mark, true, 1_000).unwrap();
    let git = Arc::new(Git {
        calls: Mutex::default(),
    });
    let dispatch = Arc::new(Dispatch {
        answer: Mutex::new(Some(answer)),
        asked: Mutex::default(),
    });
    let organizations: Organizations =
        Arc::new(|project| (project == "p").then(|| "org-a".to_string()));
    let machines: Machines = Arc::new(move |organization| {
        if organization == "org-a" {
            vec![machine("m1", online), machine("m2", true)]
        } else {
            Vec::new()
        }
    });
    let remote = ClusterRemote::new(
        store,
        dispatch.clone(),
        organizations,
        machines,
        git.clone(),
    )
    .with_logs(Arc::new(|ids, name| {
        (name == "repro_main.log")
            .then(|| ids.first().cloned())
            .flatten()
    }));
    Rig {
        dir,
        git,
        dispatch,
        remote,
    }
}

fn request(project: &str) -> ReproRequest {
    ReproRequest {
        pinned: false,
        project: project.into(),
        repo: "owner/name".into(),
        root: "/nl-fixture/p".into(),
        number: 7,
        title: "t".into(),
        body: "b".into(),
        on: "m1".into(),
    }
}

fn completed(result: CheckResult, log: &str) -> Result<ChecksResult, BuildFailure> {
    Ok(ChecksResult::Completed {
        node: "m1".into(),
        result: ResultV1 {
            job: "j".into(),
            sha: SHA.into(),
            steps: vec![CheckStep {
                name: CheckKind::ReproMain.as_str().into(),
                result,
                ms: 10,
                log: "repro_main.log".into(),
                again: Vec::new(),
                excused: Vec::new(),
                missing: Vec::new(),
                part: None,
            }],
            repro: None,
        },
        outputs: vec![log.to_string()],
    })
}

const PANIC: &str = "thread 'repro_issue_7' panicked at tests/repro_issue_7.rs:3:5:\nassertion `left == right` failed\n  left: 1\n right: 2";

fn log(result: &str, test: &str, package: &str, output: &str) -> String {
    json!({"test": test, "package": package, "kind": "cargo", "step": "repro_main", "result": result, "output": output}).to_string()
}

fn files() -> Vec<String> {
    vec![TEST_FILE.to_string()]
}

#[test]
fn a_marked_online_machine_of_the_organization_is_used() {
    let r = rig(completed(CheckResult::Fail, "boom"), true);
    assert_eq!(r.remote.place("m1", &request("p")), Place::Machine);
}

#[test]
fn a_marked_machine_that_is_offline_falls_back() {
    let r = rig(completed(CheckResult::Fail, "boom"), false);
    assert_eq!(r.remote.place("m1", &request("p")), Place::Offline);
}

#[test]
fn a_machine_not_marked_in_the_projects_organization_is_refused() {
    let r = rig(completed(CheckResult::Fail, "boom"), true);
    assert_eq!(r.remote.place("m2", &request("p")), Place::Outside);
    assert_eq!(r.remote.place("m1", &request("other")), Place::Outside);
    assert!(r.dispatch.asked.lock().unwrap().is_empty());
}

#[test]
fn the_test_commit_goes_through_the_cluster_dispatch_as_a_repro_main_check() {
    let output = format!("running 1 test\n---- repro_issue_7 stdout ----\n{PANIC}\nnote: run with RUST_BACKTRACE=1\n");
    let r = rig(
        completed(
            CheckResult::Fail,
            &log("fail", "repro_issue_7", "widget-core", &output),
        ),
        true,
    );
    let got = r.remote.run(
        "m1",
        r.dir.path(),
        &request("p"),
        &files(),
        &CancelToken::new(),
    );
    assert_eq!(
        got,
        Some((
            TestRun::Failed {
                tail: super::super::failure_evidence(&test_name(request("p").number), &output)
            },
            "m1".to_string()
        ))
    );
    let asked = r.dispatch.asked.lock().unwrap();
    let sent = &asked[0];
    assert_eq!(sent.item.organization, "org-a");
    assert_eq!(sent.clone, r.dir.path());
    assert_eq!(sent.manifest.kinds, vec![CheckKind::ReproMain]);
    assert_eq!(sent.only.as_deref(), Some("m1"));
    assert_eq!(
        (sent.manifest.sha.as_str(), sent.manifest.base.as_str()),
        (SHA, BASE)
    );
    let test = sent.manifest.test.as_ref().unwrap();
    assert_eq!(
        (test.package.as_str(), test.filter.as_str()),
        ("widget-core", "repro_issue_7")
    );
    assert_eq!(sent.manifest.validate_first(), Ok(()));
    let calls: Vec<Vec<String>> = r
        .git
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| {
            !call.contains(&"config".to_string()) && !call.contains(&"--version".to_string())
        })
        .cloned()
        .collect();
    assert!(calls[0].ends_with(&["add".to_string(), "--".to_string(), TEST_FILE.to_string()]));
    assert!(calls[1].contains(&"commit".to_string()));
}

#[test]
fn results_map_to_test_runs_and_a_lost_machine_falls_back() {
    let pass = rig(
        completed(
            CheckResult::Pass,
            &log("pass", "repro_issue_7", "widget-core", ""),
        ),
        true,
    );
    let ran = pass.remote.run(
        "m1",
        pass.dir.path(),
        &request("p"),
        &files(),
        &CancelToken::new(),
    );
    assert_eq!(ran.map(|(outcome, _)| outcome), Some(TestRun::Passed));
    for lost in [ChecksResult::Lost, ChecksResult::NoMachine] {
        let r = rig(Ok(lost), true);
        let ran = r.remote.run(
            "m1",
            r.dir.path(),
            &request("p"),
            &files(),
            &CancelToken::new(),
        );
        assert_eq!(ran, None);
    }
    let broken = rig(
        Err(BuildFailure {
            reason: "check_failed",
        }),
        true,
    );
    let ran = broken.remote.run(
        "m1",
        broken.dir.path(),
        &request("p"),
        &files(),
        &CancelToken::new(),
    );
    assert_eq!(ran, Some((TestRun::Broken, "m1".to_string())));
}

#[test]
fn a_test_outside_any_cargo_package_stays_on_this_mac() {
    let r = rig(completed(CheckResult::Fail, "boom"), true);
    let ran = r.remote.run(
        "m1",
        r.dir.path(),
        &request("p"),
        &["tests/loose_test.py".to_string()],
        &CancelToken::new(),
    );
    assert_eq!(ran, None);
    assert!(r.dispatch.asked.lock().unwrap().is_empty());
}

#[test]
fn the_package_name_comes_from_the_package_table() {
    let text = "[workspace]\nname = \"no\"\n[package]\nedition = \"2021\"\nname = \"yes\"\n";
    assert_eq!(package_name(text), Some("yes".into()));
    assert_eq!(package_name("[workspace]\nmembers = []\n"), None);
}

#[test]
fn a_remote_result_counts_only_with_its_own_tests_log() {
    let good = log("fail", "repro_issue_7", "widget-core", PANIC);
    let evidence = evidence_of("repro_issue_7", "widget-core", "fail", &good).unwrap();
    let kept = super::super::failure_evidence("repro_issue_7", &evidence);
    assert!(kept.contains("left == right"), "{kept}");
    assert!(notchling_work::bots::verify_trust::failed_in_assertion(
        &kept
    ));
    for (result, log) in [
        (
            CheckResult::Fail,
            "test repro_issue_7 ... FAILED".to_string(),
        ),
        (
            CheckResult::Fail,
            log("fail", "repro_issue_8", "widget-core", PANIC),
        ),
        (
            CheckResult::Fail,
            log("fail", "repro_issue_7", "other", PANIC),
        ),
        (
            CheckResult::Fail,
            log("pass", "repro_issue_7", "widget-core", PANIC),
        ),
        (
            CheckResult::Pass,
            log("fail", "repro_issue_7", "widget-core", ""),
        ),
    ] {
        let r = rig(completed(result, &log), true);
        let ran = r.remote.run(
            "m1",
            r.dir.path(),
            &request("p"),
            &files(),
            &CancelToken::new(),
        );
        assert_eq!(ran, Some((TestRun::Broken, "m1".to_string())));
    }
}

#[test]
fn a_remote_test_that_fails_while_it_sets_up_reproduces_nothing() {
    let failed = log("fail", "repro_issue_7", "widget-core", PANIC);
    let r = rig(completed(CheckResult::Fail, &failed), true);
    let source = "fn set_up() {\n\n    assert!(ready());\n}\n\n#[test]\nfn repro_issue_7() {\n    set_up();\n}\n";
    std::fs::write(r.dir.path().join(TEST_FILE), source).unwrap();
    let ran = r.remote.run(
        "m1",
        r.dir.path(),
        &request("p"),
        &files(),
        &CancelToken::new(),
    );
    assert_eq!(ran, Some((TestRun::Broken, "m1".to_string())));
}

#[test]
fn printed_text_before_the_tests_own_panic_is_not_evidence() {
    let output = format!("assertion failed: fake\nleft: 1 right: 2\n{PANIC}");
    let kept = super::super::failure_evidence("repro_issue_7", &output);
    assert!(!kept.contains("fake"));
    let member = PANIC.replace("tests/", "crates/widget/tests/");
    assert!(super::super::failure_evidence("repro_issue_7", &member).contains("left == right"));
    let elsewhere = PANIC.replace("tests/", "src/");
    assert!(!super::super::failure_evidence("repro_issue_7", &elsewhere).contains("left == right"));
    let printed_only = super::super::failure_evidence("repro_issue_7", "assertion failed: fake");
    assert!(!notchling_work::bots::verify_trust::failed_in_assertion(
        &printed_only
    ));
}

#[test]
fn a_panic_line_with_the_id_of_its_thread_is_evidence_too() {
    let with = |id: &str| {
        let output = PANIC.replacen("' panicked", &format!("' {id}panicked"), 1);
        super::super::failure_evidence("repro_issue_7", &output)
    };
    assert!(with("(121223534) ").contains("left == right"));
    for odd in ["() ", "(12a) ", "(1)", "(1) and ", "1 "] {
        assert!(!with(odd).contains("left == right"), "{odd}");
    }
}

#[test]
fn a_marked_machine_without_a_verified_sandbox_is_refused() {
    let marks = [Mark {
        node: "m1".into(),
        kind: MarkKind::Checks,
        at_once: 1,
    }];
    let member = |sandbox: u64| json!([["id", "m1"], ["sandbox", sandbox]]);
    let status = |sandbox: u64| {
        let fields: serde_json::Map<String, Value> = member(sandbox)
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| (pair[0].as_str().unwrap().to_string(), pair[1].clone()))
            .collect();
        let mut status = serde_json::Map::new();
        status.insert("members".into(), Value::Array(vec![Value::Object(fields)]));
        Value::Object(status)
    };
    assert_eq!(machine_refusal(&status(0), &marks, "m1"), Some(REMOTE_OFF));
    assert_eq!(machine_refusal(&status(1), &marks, "m1"), None);
}
