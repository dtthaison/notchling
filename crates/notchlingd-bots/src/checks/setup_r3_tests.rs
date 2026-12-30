use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_gate::{project_of, GateLink};
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, Caller, ClientKind, Tier};
use notchling_work::checks::config::CONFIG_PATH;
use notchling_work::checks::gate::ProjectGate;
use notchling_work::checks::turn_end::{Ended, TurnTool};
use notchling_work::checks::turn_gate::{GateTool, TurnEnd, TurnVerdict};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;
const CHANGED: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["echo","bye"]}]}},"env":{"pass":["PATH"]}}"#;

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
    let tmp = TempDir::new(&format!("setup-r3-{tag}"));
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

    fn request(&self, path: &Path, extra: Value) -> Result<Value, ApiError> {
        let mut args = json!({"path": path.display().to_string(), "reason": "setup"});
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

fn hook_caller() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Hook,
        peer: None,
        pid: Some(42),
    }
}

#[test]
fn real_worktree_with_changed_checks_asks_and_does_not_inherit() {
    let r = rig("wt-changed", &[(CONFIG_PATH, FILE)]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "init"]);
    r.set_up(&r.project);

    let wt = r.tmp.path("wt");
    r.git(
        &r.project,
        &["worktree", "add", "-b", "wt", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(&wt).unwrap_or(wt);
    std::fs::write(wt.join(CONFIG_PATH), CHANGED).unwrap();

    let offers = r.asks.offer_tick(std::slice::from_ref(&wt));
    assert_eq!(offers.len(), 1, "changed worktree must offer setup");
    assert!(
        !r.checks
            .gate_settings_of(&wt.display().to_string())
            .unwrap()
            .on
    );
    let opened = r
        .request(&wt, json!({}))
        .expect("changed worktree must open its own setup card");
    let id = opened["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    assert_eq!(row.change["project"], json!(wt.display().to_string()));
}

#[test]
fn real_worktree_with_same_checks_inherits_approval_and_gate() {
    let r = rig("wt-same", &[(CONFIG_PATH, FILE)]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "init"]);
    r.set_up(&r.project);

    let wt = r.tmp.path("wt");
    r.git(
        &r.project,
        &["worktree", "add", "-b", "wt", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(&wt).unwrap_or(wt);

    assert!(r.asks.offer_tick(std::slice::from_ref(&wt)).is_empty());
    let main_gate = r
        .checks
        .gate_settings_of(&r.project.display().to_string())
        .unwrap();
    let wt_gate = r
        .checks
        .gate_settings_of(&wt.display().to_string())
        .unwrap();
    assert!(wt_gate.on, "worktree gate must be copied from main");
    assert_eq!(wt_gate.from, Some(r.project.display().to_string()));
    assert_eq!(
        ProjectGate {
            from: None,
            ..wt_gate
        },
        main_gate
    );
    let err = r
        .request(&wt, json!({}))
        .expect_err("already inherited worktree is set up");
    assert_eq!(
        err.data.as_ref().and_then(|d| d.get("reason")),
        Some(&json!("already_set_up"))
    );
}

#[test]
fn submodule_without_checks_targets_itself_not_git_modules() {
    let setup = |tag: &str| {
        let r = rig(tag, &[("README.md", "super\n")]);
        let dep = r.tmp.path("dep");
        std::fs::create_dir_all(&dep).unwrap();
        std::fs::write(dep.join("go.mod"), "module example.com/dep\n").unwrap();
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
        (r, sub)
    };

    let (r_draft, sub_draft) = setup("submodule-draft");
    let opened = r_draft
        .request(&sub_draft, json!({}))
        .expect("submodule card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r_draft.consent.get_row(&id).unwrap();
    assert_eq!(
        row.change["project"],
        json!(sub_draft.display().to_string())
    );
    assert!(!r_draft
        .project
        .join(".git/modules/dep")
        .join(CONFIG_PATH)
        .exists());

    let (r_file, sub_file) = setup("submodule-file");
    let with_file = r_file
        .request(&sub_file, json!({"file": FILE}))
        .expect("submodule file card");
    let file_id = with_file["request"]["id"].as_str().unwrap().to_string();
    let steps = match r_file.cite(&file_id) {
        Ok(done) => done["steps"].clone(),
        Err(refused) if cfg!(target_os = "macos") => panic!("{refused:?}"),
        Err(refused) => {
            let data = refused.data.expect("data");
            assert_eq!(data["reason"], "no_sandbox", "{data}");
            data["steps"].clone()
        }
    };
    assert_eq!(steps[0]["ok"], true, "{steps}");
    assert!(sub_file.join(CONFIG_PATH).is_file());
    assert!(!r_file
        .project
        .join(".git/modules/dep")
        .join(CONFIG_PATH)
        .exists());
}

#[test]
fn gate_passes_with_no_config_when_worktree_lacks_uncommitted_main_checks() {
    let r = rig("wt-uncommitted", &[("README.md", "hi\n")]);
    r.git(&r.project, &["init", "-b", "main"]);
    r.git(&r.project, &["add", "."]);
    r.git(&r.project, &["commit", "-m", "init"]);

    let wt = r.project.join(".claude/worktrees/x");
    std::fs::create_dir_all(wt.parent().unwrap()).unwrap();
    r.git(
        &r.project,
        &["worktree", "add", "-b", "x", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(&wt).unwrap();

    std::fs::create_dir_all(r.project.join(".notchling")).unwrap();
    std::fs::write(r.project.join(CONFIG_PATH), FILE).unwrap();
    r.set_up(&r.project);
    r.checks.link_gate(GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, session| session == "s1"),
    });

    assert_eq!(project_of(&r.project), Some(r.project.clone()));
    assert_eq!(project_of(&wt), None);
    assert_eq!(project_of(&wt.join("src")), None);

    let claude = r
        .checks
        .gate_request(
            &hook_caller(),
            &json!({"waitMs": 0, "event": {
                "hook_event_name": "Stop",
                "session_id": "s1",
                "cwd": wt.display().to_string(),
            }}),
        )
        .expect("claude gate");
    assert_eq!(claude["gate"]["verdict"], "pass", "{claude}");
    assert_eq!(claude["gate"]["why"], "no_config", "{claude}");

    let agent = r.checks.turn_gate(
        &TurnEnd {
            provider: GateTool::Notchling,
            session: "n1".to_string(),
            project: wt.display().to_string(),
            changed_files: Vec::new(),
            retry: false,
        },
        Duration::ZERO,
    );
    assert_eq!(agent, TurnVerdict::Pass);

    for (row, tool) in [
        ("codex:c1", TurnTool::Codex),
        ("agy:a1", TurnTool::Antigravity),
    ] {
        let reply = r.checks.turn_ended(
            &Ended {
                row: row.to_string(),
                tool,
                cwd: wt.display().to_string(),
                aborted: false,
            },
            Duration::ZERO,
        );
        assert_eq!(reply, None, "{row}");
    }
    assert!(
        !r.checks
            .gate_settings_of(&wt.display().to_string())
            .unwrap()
            .on
    );
}

#[test]
fn setup_write_card_warns_that_worktrees_need_file_committed() {
    let r = rig("wt-warning", &[("go.mod", "module example.com/w\n")]);
    let opened = r.request(&r.project, json!({})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    assert!(
        row.facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["line"] == "consent-checks-setup-worktrees"),
        "{}",
        row.facts
    );
}

#[test]
fn card_shows_pre_post_called_scripts_and_file_shorthand() {
    let pkg = json!({
        "scripts": {
            "prelint": "eslint --fix .",
            "lint": "npm run sub",
            "sub": "eslint .",
            "postlint": "echo done",
            "test": "node --test"
        }
    })
    .to_string();
    let r = rig("script-walk", &[("package.json", &pkg)]);
    let file = json!({
        "version": 1,
        "sets": {
            "fast": {
                "budgetSeconds": 30,
                "steps": [
                    {"id": "lint", "run": ["npm", "run", "lint"]},
                    {"id": "test", "run": ["npm", "test"]},
                    {"id": "fix", "run": ["npm", "run", "lint", "--", "--fix"]}
                ]
            }
        },
        "env": {"pass": ["PATH"]}
    })
    .to_string();
    let opened = r.request(&r.project, json!({"file": file})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    let scripts: Vec<(&str, &str)> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["line"] == "consent-checks-setup-script")
        .map(|f| {
            (
                f["args"]["command"].as_str().unwrap(),
                f["args"]["runs"].as_str().unwrap(),
            )
        })
        .collect();
    for want in [
        ("npm run prelint", "eslint --fix ."),
        ("npm run lint", "npm run sub"),
        ("npm run postlint", "echo done"),
        ("npm test", "node --test"),
        ("npm run lint -- --fix", "npm run sub"),
    ] {
        assert!(scripts.contains(&want), "missing {want:?} in {scripts:?}");
    }
    assert!(
        !scripts.iter().any(|(cmd, _)| *cmd == "npm run sub"),
        "should not walk called scripts: {scripts:?}"
    );
    let unshown = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["line"] == "consent-checks-setup-script-unshown")
        .count();
    assert_eq!(unshown, 1, "expected one unshown line: {}", row.facts);
}

#[test]
fn gate_request_off_from_worktree_or_subfolder_targets_its_gate() {
    let init_repo = |tag: &str| {
        let r = rig(tag, &[(CONFIG_PATH, FILE)]);
        r.git(&r.project, &["init", "-b", "main"]);
        r.git(&r.project, &["add", "."]);
        r.git(&r.project, &["commit", "-m", "init"]);
        r.set_up(&r.project);
        r
    };

    let r_sub = init_repo("off-sub");
    let sub = r_sub.project.join("apps/web");
    std::fs::create_dir_all(&sub).unwrap();
    let from_sub = r_sub
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": sub.display().to_string(), "reason": "stop"}),
        )
        .expect("request-off from subfolder");
    let sub_id = from_sub["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r_sub.consent.get_row(&sub_id).unwrap().change["project"],
        json!(r_sub.project.display().to_string())
    );

    let r_wt = init_repo("off-wt");
    let wt_shared = r_wt.tmp.path("wt-shared");
    r_wt.git(
        &r_wt.project,
        &[
            "worktree",
            "add",
            "-b",
            "shared",
            wt_shared.to_str().unwrap(),
        ],
    );
    let wt_shared = std::fs::canonicalize(&wt_shared).unwrap();
    std::fs::remove_file(wt_shared.join(CONFIG_PATH)).unwrap();
    let from_wt = r_wt
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": wt_shared.display().to_string(), "reason": "stop"}),
        )
        .expect("request-off from worktree without file");
    let wt_id = from_wt["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r_wt.consent.get_row(&wt_id).unwrap().change["project"],
        json!(r_wt.project.display().to_string())
    );

    let r_own = init_repo("off-own");
    let wt_own = r_own.tmp.path("wt-own");
    r_own.git(
        &r_own.project,
        &["worktree", "add", "-b", "own", wt_own.to_str().unwrap()],
    );
    let wt_own = std::fs::canonicalize(&wt_own).unwrap();
    std::fs::write(wt_own.join(CONFIG_PATH), CHANGED).unwrap();
    r_own.set_up(&wt_own);
    let from_own = r_own
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": wt_own.display().to_string(), "reason": "stop"}),
        )
        .expect("request-off from worktree with own file");
    let own_id = from_own["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r_own.consent.get_row(&own_id).unwrap().change["project"],
        json!(wt_own.display().to_string())
    );
}
