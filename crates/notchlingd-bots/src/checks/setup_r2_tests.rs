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
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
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
    let tmp = TempDir::new(&format!("setup-r2-{tag}"));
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

    fn pass_runner(&self) {
        self.checks.link_setup_runner(Arc::new(|_, set| {
            let result = RunResult {
                set: set.to_string(),
                verdict: Verdict::Pass,
                ms: 10,
                sandboxed: true,
                network: false,
                steps: vec![StepResult {
                    id: "ok".to_string(),
                    layer: None,
                    verdict: Verdict::Pass,
                    exit: Some(0),
                    ms: 10,
                    output: String::new(),
                    output_cut: false,
                }],
            };
            Ok(json!({"run": {"at": "2026-12-29T00:00:00Z", "hash": "h", "result": result}}))
        }));
    }

    fn fail_runner(&self, step_id: &str) {
        let step_id = step_id.to_string();
        self.checks.link_setup_runner(Arc::new(move |_, set| {
            let result = RunResult {
                set: set.to_string(),
                verdict: Verdict::Fail,
                ms: 10,
                sandboxed: true,
                network: false,
                steps: vec![StepResult {
                    id: step_id.clone(),
                    layer: None,
                    verdict: Verdict::Fail,
                    exit: Some(1),
                    ms: 10,
                    output: "failed".to_string(),
                    output_cut: false,
                }],
            };
            Ok(json!({"run": {"at": "2026-12-29T00:00:00Z", "hash": "h", "result": result}}))
        }));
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

    fn make_pending(&self) -> String {
        self.fail_runner("vet");
        let opened = self.request(&self.project, json!({})).expect("card");
        let id = opened["request"]["id"].as_str().unwrap().to_string();
        let hash = self.consent.get_row(&id).unwrap().change["sets"][0]["hash"]
            .as_str()
            .unwrap()
            .to_string();
        let done = self.cite(&id).expect("apply");
        assert_eq!(done["pendingGate"], true);
        hash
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

fn pass_run(hash: &str) -> LastRun {
    LastRun::of(
        "2026-12-29T00:05:00Z",
        hash,
        &RunResult {
            set: "fast".to_string(),
            verdict: Verdict::Pass,
            ms: 10,
            sandboxed: true,
            network: false,
            steps: vec![],
        },
    )
}

impl Rig {
    fn git_ok(&self, dir: &Path, args: &[&str]) {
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
        assert!(out.status.success(), "git {args:?}: {:?}", out);
    }
}

#[test]
fn card_shows_package_script_text_and_truncates_at_word_boundary() {
    let r = rig(
        "script-text",
        &[(
            "package.json",
            r#"{"scripts":{"lint":"eslint --max-warnings 0 src"}}"#,
        )],
    );
    let opened = r.request(&r.project, json!({})).expect("card");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    let facts_text = serde_json::to_string(&row.facts).unwrap();
    assert!(
        facts_text.contains("eslint --max-warnings 0 src"),
        "{facts_text}"
    );
    let script_fact = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["line"] == "consent-checks-setup-script")
        .expect("script fact");
    assert_eq!(script_fact["args"]["command"], "npm run lint");
    assert_eq!(script_fact["args"]["runs"], "eslint --max-warnings 0 src");

    let long_script = format!("eslint {}", "alpha ".repeat(80));
    let r2 = rig(
        "script-long",
        &[(
            "package.json",
            &json!({"scripts": {"lint": long_script}}).to_string(),
        )],
    );
    let opened2 = r2.request(&r2.project, json!({})).expect("card");
    let id2 = opened2["request"]["id"].as_str().unwrap().to_string();
    let row2 = r2.consent.get_row(&id2).unwrap();
    let script_fact2 = row2
        .facts
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["line"] == "consent-checks-setup-script")
        .expect("script fact");
    let shown = script_fact2["args"]["runs"].as_str().unwrap();
    let more = script_fact2["args"]["more"].as_u64().unwrap();
    assert!(more > 0, "expected truncation: {script_fact2}");
    assert!(shown.ends_with("alpha"), "cut mid-word: {shown:?}");
}

#[test]
fn pending_gate_blocks_offers_and_clears_on_not_now_deny_off_delete_and_change() {
    let r = rig("pending-offer", &[("go.mod", "module example.com/p\n")]);
    r.checks.offers.set_temp_roots(Vec::new());
    let hash = r.make_pending();

    assert!(r
        .asks
        .offer_tick(std::slice::from_ref(&r.project))
        .is_empty());

    let off = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_GATE_REQUEST_OFF,
            &json!({"path": r.path(), "reason": "cancel pending"}),
        )
        .expect("request-off allowed while pending");
    let off_id = off["request"]["id"].as_str().unwrap().to_string();
    let off_row = r.consent.get_row(&off_id).unwrap();
    assert_eq!(off_row.change["action"], "gate_off");
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "on": false}),
        )
        .expect("gate off");
    r.checks.sets.keep_run(&r.path(), "fast", pass_run(&hash));
    assert!(!r
        .checks
        .maybe_activate_pending_gate(&r.path(), "fast", &hash));

    let r_deny = rig("pending-deny", &[("go.mod", "module example.com/d\n")]);
    let hash_d = r_deny.make_pending();
    let card = r_deny
        .request(&r_deny.project, json!({}))
        .expect("setup card");
    let card_id = card["request"]["id"].as_str().unwrap().to_string();
    assert!(r_deny.consent.deny_by_app(&card_id));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while r_deny.checks.pending_setup(&r_deny.project).is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "pending setup was not cleared after deny"
        );
        std::thread::yield_now();
    }
    r_deny
        .checks
        .sets
        .keep_run(&r_deny.path(), "fast", pass_run(&hash_d));
    assert!(!r_deny
        .checks
        .maybe_activate_pending_gate(&r_deny.path(), "fast", &hash_d));

    let r_not_now = rig("pending-notnow", &[("go.mod", "module example.com/n\n")]);
    let hash_n = r_not_now.make_pending();
    r_not_now
        .asks
        .offer_not_now(&r_not_now.project, &hash_n, "item");
    r_not_now
        .checks
        .sets
        .keep_run(&r_not_now.path(), "fast", pass_run(&hash_n));
    assert!(!r_not_now
        .checks
        .maybe_activate_pending_gate(&r_not_now.path(), "fast", &hash_n));

    let r_del = rig("pending-del", &[("go.mod", "module example.com/x\n")]);
    let hash_x = r_del.make_pending();
    std::fs::remove_file(r_del.project.join(CONFIG_PATH)).unwrap();
    r_del
        .checks
        .sets
        .keep_run(&r_del.path(), "fast", pass_run(&hash_x));
    assert!(!r_del
        .checks
        .maybe_activate_pending_gate(&r_del.path(), "fast", &hash_x));

    let r_chg = rig("pending-chg", &[("go.mod", "module example.com/c\n")]);
    let hash_c = r_chg.make_pending();
    std::fs::write(
        r_chg.project.join(CONFIG_PATH),
        r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["go","version"]}]}},"env":{"pass":["PATH"]}}"#,
    )
    .unwrap();
    r_chg
        .checks
        .sets
        .keep_run(&r_chg.path(), "fast", pass_run(&hash_c));
    assert!(!r_chg
        .checks
        .maybe_activate_pending_gate(&r_chg.path(), "fast", &hash_c));
}

#[test]
fn rewriting_deleted_file_shows_approves_and_runs_all_sets_and_refuses_bad_file() {
    let r = rig("rewrite-all", &[("go.mod", "module example.com/r\n")]);
    r.pass_runner();
    let first = r.request(&r.project, json!({})).expect("first card");
    let first_id = first["request"]["id"].as_str().unwrap().to_string();
    r.cite(&first_id).expect("first apply");
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "on": false}),
        )
        .expect("gate off");
    std::fs::remove_file(r.project.join(CONFIG_PATH)).unwrap();

    let second = r.request(&r.project, json!({})).expect("second card");
    let second_id = second["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&second_id).unwrap();
    assert!(
        !row.change["sets"].as_array().unwrap().is_empty(),
        "must show all sets when writing file: {}",
        row.change
    );
    assert!(
        row.facts
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["line"] == "consent-checks-approve"),
        "must show approve fact: {}",
        row.facts
    );
    let done = r.cite(&second_id).expect("second apply");
    let steps: Vec<&str> = done["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["step"].as_str())
        .collect();
    assert!(steps.contains(&"approve"), "{steps:?}");
    assert!(steps.contains(&"run"), "{steps:?}");

    let r_nightly = rig("refuse-nightly", &[("README.md", "hi\n")]);
    let nightly_file = r#"{"version":1,"sets":{"fast":{"budgetSeconds":30,"steps":[{"id":"ok","run":["true"]}]},"nightly":{"budgetSeconds":30,"steps":[{"id":"n","run":["true"]}]}}}"#;
    let err = r_nightly
        .request(&r_nightly.project, json!({"file": nightly_file}))
        .expect_err("nightly refused");
    assert_eq!(reason(&err), "nightly_not_allowed");
    assert!(err.message.contains("--file"), "{}", err.message);

    let r_bad = rig("refuse-unreadable", &[("README.md", "hi\n")]);
    let bad_parse_file = r#"{"version":1,"sets":{"fast":{"budgetSeconds":30,"steps":[{"id":"ok","run":["true"]}]},"broken":{"steps":"not-a-list"}}}"#;
    let err = r_bad
        .request(&r_bad.project, json!({"file": bad_parse_file}))
        .expect_err("invalid file refused");
    assert_eq!(reason(&err), "invalid_file");
    assert!(err.message.contains("--file"), "{}", err.message);

    #[cfg(unix)]
    {
        let target = r_bad.tmp.path("target.sh");
        std::fs::write(&target, "#!/bin/sh\ntrue\n").unwrap();
        std::fs::create_dir_all(r_bad.project.join("scripts")).unwrap();
        std::os::unix::fs::symlink(&target, r_bad.project.join("scripts/bad.sh")).unwrap();
        let bad_set_file = r#"{"version":1,"sets":{"fast":{"budgetSeconds":30,"steps":[{"id":"ok","run":["true"]}]},"broken":{"budgetSeconds":30,"steps":[{"id":"b","run":["scripts/bad.sh"]}]}}}"#;
        let err = r_bad
            .request(&r_bad.project, json!({"file": bad_set_file}))
            .expect_err("unreadable set refused");
        assert_eq!(reason(&err), "invalid_set", "{}", err.message);
        assert!(err.message.contains("broken"), "{}", err.message);
    }
}

#[test]
fn setup_and_offers_resolve_subfolder_and_worktree_to_main_checkout() {
    let r = rig("repo", &[("go.mod", "module example.com/repo\n")]);
    r.checks.offers.set_temp_roots(Vec::new());
    r.git_ok(&r.project, &["init", "-b", "main"]);
    r.git_ok(&r.project, &["add", "."]);
    r.git_ok(&r.project, &["commit", "-m", "init"]);

    let sub = r.project.join("apps/web");
    std::fs::create_dir_all(&sub).unwrap();
    let opened = r.request(&sub, json!({})).expect("card from subfolder");
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["project"], json!(r.path()));
    assert_eq!(row.facts[0]["args"]["project"], json!(r.path()));
    r.consent.deny_by_app(&id);

    let wt = r.tmp.path("wt");
    r.git_ok(
        &r.project,
        &["worktree", "add", "-b", "wt", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(&wt).unwrap_or(wt);
    let first = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(first.len(), 1);
    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");
    let wt_offers = r.asks.offer_tick(std::slice::from_ref(&wt));
    assert!(
        wt_offers.is_empty(),
        "worktree must share Not Now with main checkout: wt={} project={} offers={wt_offers:?} book={:?}",
        wt.display(),
        r.project.display(),
        r.checks.offers.book()
    );
    let r_wt = rig("repo-wt", &[("go.mod", "module example.com/repo-wt\n")]);
    r_wt.checks.offers.set_temp_roots(Vec::new());
    r_wt.git_ok(&r_wt.project, &["init", "-b", "main"]);
    r_wt.git_ok(&r_wt.project, &["add", "."]);
    r_wt.git_ok(&r_wt.project, &["commit", "-m", "init"]);
    let wt2 = r_wt.tmp.path("wt2");
    r_wt.git_ok(
        &r_wt.project,
        &["worktree", "add", "-b", "wt2", wt2.to_str().unwrap()],
    );
    let wt2 = std::fs::canonicalize(&wt2).unwrap_or(wt2);
    let wt_opened = r_wt.request(&wt2, json!({})).expect("card from worktree");
    let wt_id = wt_opened["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r_wt.consent.get_row(&wt_id).unwrap().change["project"],
        json!(r_wt.path())
    );
    assert_eq!(
        r_wt.consent.get_row(&wt_id).unwrap().facts[0]["args"]["project"],
        json!(r_wt.path())
    );

    let subrepo = r.project.join("packages/own");
    std::fs::create_dir_all(&subrepo).unwrap();
    std::fs::write(subrepo.join("go.mod"), "module example.com/own\n").unwrap();
    r.git_ok(&subrepo, &["init", "-b", "main"]);
    let subrepo = std::fs::canonicalize(&subrepo).unwrap_or(subrepo);
    let sub_opened = r.request(&subrepo, json!({})).expect("own subrepo card");
    let sub_id = sub_opened["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.consent.get_row(&sub_id).unwrap().change["project"],
        json!(subrepo.display().to_string())
    );
}

#[test]
fn offer_ignores_dependency_edits_with_same_commands_and_reoffers_when_commands_change() {
    let r = rig(
        "offer-draft-hash",
        &[(
            "package.json",
            r#"{"scripts":{"lint":"eslint ."},"dependencies":{"a":"1.0.0"}}"#,
        )],
    );
    r.checks.offers.set_temp_roots(Vec::new());
    let first = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(first.len(), 1);
    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");

    std::fs::write(
        r.project.join("package.json"),
        r#"{"scripts":{"lint":"eslint ."},"dependencies":{"a":"1.0.0","b":"2.0.0"}}"#,
    )
    .unwrap();
    assert!(
        r.asks
            .offer_tick(std::slice::from_ref(&r.project))
            .is_empty(),
        "same drafted commands should keep Not Now"
    );

    std::fs::write(
        r.project.join("package.json"),
        r#"{"scripts":{"lint":"eslint .","typecheck":"tsc --noEmit"},"dependencies":{"a":"1.0.0","b":"2.0.0"}}"#,
    )
    .unwrap();
    let second = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(second.len(), 1, "new drafted command should re-offer");
    assert_ne!(first[0], second[0]);
}

#[test]
fn pending_gate_rolls_back_and_stays_pending_when_hook_install_fails() {
    let r = rig("pending-hook-fail", &[("go.mod", "module example.com/h\n")]);
    let claude = r.home.join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    let settings = claude.join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    r.checks.link_claude_settings(settings);
    let fail = Arc::new(AtomicBool::new(true));
    let flag = fail.clone();
    r.checks.link_install_hook(Arc::new(move || {
        if flag.load(Ordering::SeqCst) {
            Ok(json!({"applied": false, "message": "install switch is off"}))
        } else {
            Ok(json!({"applied": true}))
        }
    }));

    let hash = r.make_pending();
    r.checks.sets.keep_run(&r.path(), "fast", pass_run(&hash));
    assert!(!r
        .checks
        .maybe_activate_pending_gate(&r.path(), "fast", &hash));
    assert!(
        !r.checks.gate_settings_of(&r.path()).unwrap().on,
        "gate must be restored when hook install fails"
    );

    fail.store(false, Ordering::SeqCst);
    assert!(
        r.checks
            .maybe_activate_pending_gate(&r.path(), "fast", &hash),
        "pending record must remain so retry activates gate"
    );
    assert!(r.checks.gate_settings_of(&r.path()).unwrap().on);
    let _ = State::Open;
}
