use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_gate::{project_of, GateLink};
use crate::checks_ops::ChecksOps;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, Caller, ClientKind, Tier};
use notchling_work::checks::config::CONFIG_PATH;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    project: PathBuf,
    tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str, files: &[(&str, &str)]) -> Rig {
    let tmp = TempDir::new(&format!("setup-r4-{tag}"));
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
    checks.link_inbox(inbox);
    checks.offers.set_temp_roots(Vec::new());
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        project,
        tmp,
    }
}

impl Rig {
    fn git(&self, dir: &Path, args: &[&str]) {
        let cfg = self.tmp.path("empty.gitconfig");
        if !cfg.exists() {
            std::fs::write(&cfg, "").unwrap();
        }
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", &cfg)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn set_up(&self, folder: &Path) {
        let path = folder.display().to_string();
        let config = self
            .checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": path}),
            )
            .expect("config");
        let hash = config["sets"][0]["hash"].clone();
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_APPROVE,
                &json!({"path": path, "set": "fast", "hash": hash}),
            )
            .expect("approve");
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_GATE_SET,
                &json!({"path": path, "on": true}),
            )
            .expect("gate on");
    }

    fn link_gate(&self) {
        self.checks.link_gate(GateLink {
            acting: Arc::new(|| true),
            peer: Arc::new(|_, session| session == "s1"),
        });
    }

    fn claude_gate(&self, cwd: &Path) -> Value {
        self.checks
            .gate_request(
                &hook_caller(),
                &json!({"waitMs": 0, "event": {
                    "hook_event_name": "Stop",
                    "session_id": "s1",
                    "cwd": cwd.display().to_string(),
                }}),
            )
            .expect("claude gate")
    }

    fn request(&self, path: &Path, extra: Value) -> Result<Value, ApiError> {
        let mut args = json!({"path": path.display().to_string(), "reason": "setup"});
        if let (Some(map), Some(ext)) = (args.as_object_mut(), extra.as_object()) {
            map.extend(ext.clone());
        }
        self.asks
            .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
    }

    fn unshown_count(&self, card: &Value) -> usize {
        let id = card["request"]["id"].as_str().unwrap();
        let row = self.consent.get_row(id).unwrap();
        row.facts
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["line"] == "consent-checks-setup-script-unshown")
            .count()
    }
}

fn hook_caller() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Hook,
        peer: None,
        pid: Some(42),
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

fn file_with_steps(steps: Value) -> String {
    json!({
        "version": 1,
        "sets": {
            "fast": {
                "budgetSeconds": 30,
                "steps": steps,
            }
        },
        "env": {"pass": ["PATH"]}
    })
    .to_string()
}

#[test]
fn submodule_keeps_parents_approved_gate() {
    let r = rig("submodule-gate", &[(CONFIG_PATH, FILE)]);
    let dep = r.tmp.path("dep");
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(dep.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    r.git(&dep, &["init", "-b", "main"]);
    r.git(&dep, &["add", "."]);
    r.git(&dep, &["commit", "-m", "dep"]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "super"]);
    r.git(
        &r.project,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            dep.to_str().unwrap(),
            "dep",
        ],
    );
    let sub = std::fs::canonicalize(r.project.join("dep")).unwrap();
    assert!(sub.join(".git").is_file());
    r.set_up(&r.project);
    r.link_gate();

    assert_eq!(project_of(&sub), Some(r.project.clone()));
    assert_eq!(project_of(&sub.join("src")), Some(r.project.clone()));
    let reply = r.claude_gate(&sub);
    assert_ne!(reply["gate"]["why"], "no_config", "{reply}");
}

#[test]
fn nested_repo_keeps_parents_approved_gate() {
    let r = rig("nested-gate", &[(CONFIG_PATH, FILE)]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "parent"]);
    let nested = r.project.join("vendor/dep");
    std::fs::create_dir_all(nested.join("src")).unwrap();
    std::fs::write(nested.join("README.md"), "nested\n").unwrap();
    r.git(&nested, &["init", "-b", "main"]);
    r.git(&nested, &["add", "."]);
    r.git(&nested, &["commit", "-m", "nested"]);
    let nested = std::fs::canonicalize(&nested).unwrap();
    assert!(nested.join(".git").is_dir());
    r.set_up(&r.project);
    r.link_gate();

    assert_eq!(project_of(&nested), Some(r.project.clone()));
    assert_eq!(project_of(&nested.join("src")), Some(r.project.clone()));
    let reply = r.claude_gate(&nested);
    assert_ne!(reply["gate"]["why"], "no_config", "{reply}");
    std::fs::write(
        nested.join("Cargo.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    assert!(
        r.asks.offer_tick(std::slice::from_ref(&nested)).is_empty(),
        "the parent's checks cover this folder"
    );
}

#[test]
fn setup_from_worktree_without_uncommitted_file_says_to_commit() {
    let r = rig("wt-commit", &[("README.md", "hi\n")]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "init"]);

    let wt = r.tmp.path("wt");
    r.git(
        &r.project,
        &["worktree", "add", "-b", "wt", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(&wt).unwrap();
    let wt_src = wt.join("src");
    std::fs::create_dir_all(&wt_src).unwrap();

    std::fs::create_dir_all(r.project.join(".notchling")).unwrap();
    std::fs::write(r.project.join(CONFIG_PATH), FILE).unwrap();
    r.set_up(&r.project);

    for target in [&wt, &wt_src] {
        let err = r.request(target, json!({})).expect_err("must not say ok");
        assert_eq!(reason(&err), "worktree_missing_file", "{}", err.message);
        assert!(
            err.message.contains(".notchling/checks.json"),
            "{}",
            err.message
        );
        assert!(
            err.message.to_ascii_lowercase().contains("commit"),
            "{}",
            err.message
        );
    }
}

#[test]
fn file_card_marks_unshown_for_unknown_missing_oversized_and_pm_variants() {
    let pkg = json!({
        "scripts": {
            "lint": "cross-env CI=1 npm run fix",
            "fix": "eslint --fix .",
            "safe": "eslint .",
            "build/css": "eslint ."
        }
    })
    .to_string();
    let check_unshown = |tag: &str, pkg_json: &str, file: String, want: usize| {
        let r = rig(tag, &[("package.json", pkg_json)]);
        let card = r
            .request(&r.project, json!({"file": file}))
            .unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        assert_eq!(r.unshown_count(&card), want, "{tag}");
        (r, card)
    };

    check_unshown(
        "unshown-cross",
        &pkg,
        file_with_steps(json!([{"id": "l", "run": ["npm", "run", "lint"]}])),
        1,
    );
    check_unshown(
        "unshown-safe",
        &pkg,
        file_with_steps(json!([{"id": "s", "run": ["npm", "run", "safe"]}])),
        0,
    );
    check_unshown(
        "unshown-missing",
        &pkg,
        file_with_steps(json!([{"id": "m", "run": ["npm", "run", "missing"]}])),
        1,
    );
    let (r_slash, slash) = check_unshown(
        "unshown-slash",
        &pkg,
        file_with_steps(json!([{"id": "b", "run": ["npm", "run", "build/css"]}])),
        1,
    );
    let slash_id = slash["request"]["id"].as_str().unwrap();
    let slash_row = r_slash.consent.get_row(slash_id).unwrap();
    assert!(
        slash_row
            .facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["line"] == "consent-checks-setup-script"
                && f["args"]["command"] == "npm run build/css"
                && f["args"]["runs"] == "eslint ."),
        "{}",
        slash_row.facts
    );

    for (id, argv) in [
        ("npm-s", json!(["npm", "-s", "run", "fix"])),
        ("yarn-s", json!(["yarn", "-s", "fix"])),
        ("pnpm-r", json!(["pnpm", "-r", "fix"])),
        ("bun-fix", json!(["bun", "fix"])),
        ("conc", json!(["concurrently", "npm:fix"])),
        ("exec-runs", json!(["pnpm", "exec", "run-s", "fix"])),
        ("npx-runs", json!(["npx", "run-s", "fix"])),
        ("node-run", json!(["node", "--run", "fix"])),
    ] {
        check_unshown(
            id,
            &pkg,
            file_with_steps(json!([{"id": id, "run": argv}])),
            1,
        );
    }

    check_unshown(
        "unshown-exempt",
        &pkg,
        file_with_steps(json!([
            {"id": "exec", "run": ["pnpm", "exec", "eslint", "."]},
            {"id": "dlx", "run": ["pnpm", "dlx", "prettier", "--check", "."]},
            {"id": "bun", "run": ["bun", "test"]}
        ])),
        0,
    );

    let two_sets = json!({
        "version": 1,
        "sets": {
            "fast": {"budgetSeconds": 30, "steps": [{"id": "a", "run": ["npm", "run", "lint"]}]},
            "full": {"budgetSeconds": 30, "steps": [{"id": "b", "run": ["npm", "run", "missing"]}]}
        },
        "env": {"pass": ["PATH"]}
    })
    .to_string();
    check_unshown("unshown-multi", &pkg, two_sets, 1);

    let big_pkg = format!(
        r#"{{"scripts":{{"safe":"eslint ."}},"pad":"{}"}}"#,
        "x".repeat(70_000)
    );
    check_unshown(
        "unshown-big",
        &big_pkg,
        file_with_steps(json!([{"id": "s", "run": ["npm", "run", "safe"]}])),
        1,
    );
}
