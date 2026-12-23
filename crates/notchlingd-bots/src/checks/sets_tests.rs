use crate::checks_ops::ChecksOps;
use crate::delegate_checks::delegate_checks_tests::{git_ok, project, temp as scratch};
use crate::delegate_checks::full_args;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: if tier == Tier::App {
            ClientKind::App
        } else {
            ClientKind::Cli
        },
        peer: None,
        pid: None,
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-checks-sets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project/.notchling")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;

fn rig(name: &str) -> (PathBuf, Arc<ChecksOps>) {
    let dir = temp(name);
    std::fs::write(dir.join("project/.notchling/checks.json"), FILE).ok();
    let ops = ChecksOps::with_data(Arc::new(|| 0), Some(&dir.join("data")), None);
    (dir, ops)
}

fn path_of(dir: &std::path::Path) -> Value {
    json!(dir.join("project").display().to_string())
}

#[test]
fn tiers_are_agent_read_agent_acts_and_app_only_approve() {
    let (_, checks) = rig("tiers");
    assert_eq!(
        checks.spec(ops::CHECKS_CONFIG_GET),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(checks.spec(ops::CHECKS_RUN), Some(OpSpec::AGENT_ACTS));
    assert_eq!(checks.spec(ops::CHECKS_CONFIG_APPROVE), Some(OpSpec::APP));
    assert_eq!(checks.spec(ops::CHECKS_CI), Some(OpSpec::AGENT_READ));
}

const WITH_CI: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]},"ci":{"pr":{"fast":["guard"]}}}"#;

const BAD_CI: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]},"ci":{"pr":{"gone":["guard"]}}}"#;

#[test]
fn config_get_shows_each_sets_ci_names() {
    let (dir, checks) = rig("ci-get");
    std::fs::write(dir.join("project/.notchling/checks.json"), WITH_CI).unwrap();
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert_eq!(config["sets"][0]["ci"], json!({"pr": ["guard"]}));
    assert!(config.get("ciError").is_none());
}

#[test]
fn config_get_without_ci_has_no_ci_key() {
    let (dir, checks) = rig("ci-none");
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert!(config["sets"][0].get("ci").is_none());
    assert!(config.get("ciError").is_none());
}

#[test]
fn a_bad_ci_block_shows_as_ci_error_and_the_sets_still_load() {
    let (dir, checks) = rig("ci-bad");
    std::fs::write(dir.join("project/.notchling/checks.json"), BAD_CI).unwrap();
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert!(config["ciError"]
        .as_str()
        .is_some_and(|e| e.contains("gone")));
    assert!(config.get("error").is_none());
    assert_eq!(config["sets"][0]["name"], "fast");
    assert_eq!(config["sets"][0]["state"], "not_approved");
}

#[test]
fn checks_ci_reads_the_ci_block_for_an_agent() {
    let (dir, checks) = rig("ci-op");
    std::fs::write(dir.join("project/.notchling/checks.json"), WITH_CI).unwrap();
    let reply = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CI,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let row = &reply["roles"][0];
    assert_eq!(row["role"], "pr");
    assert_eq!(row["set"], "fast");
    assert_eq!(row["names"], json!(["guard"]));
    assert_eq!(row["state"], "not_approved");
    assert_eq!(row["delivery"], false);
}

#[test]
fn checks_ci_needs_a_path() {
    let (_, checks) = rig("ci-path");
    let err = checks
        .call(&caller(Tier::Agent), ops::CHECKS_CI, &json!({}))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

#[test]
fn an_unapproved_set_never_runs() {
    let (dir, checks) = rig("unapproved");
    let err = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NeedsApproval);
    assert_eq!(err.data.unwrap()["reason"], "not_approved");
}

#[cfg(target_os = "macos")]
#[test]
fn approve_then_run_then_a_change_needs_a_new_approval() {
    let (dir, checks) = rig("approve");
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let set = &config["sets"][0];
    assert_eq!(set["state"], "not_approved");
    let hash = set["hash"].as_str().unwrap_or_default().to_string();

    let stale = checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": "0".repeat(64)}),
        )
        .unwrap_err();
    assert_eq!(stale.data.unwrap()["reason"], "stale");

    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();

    let ran = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert_eq!(ran["run"]["result"]["verdict"], "pass");
    assert_eq!(
        ran["run"]["result"]["steps"][0]["output"]
            .as_str()
            .map(str::trim),
        Some("hi")
    );

    let again = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert_eq!(again["sets"][0]["state"], "approved");
    assert_eq!(again["sets"][0]["lastRun"]["verdict"], "pass");

    std::fs::write(
        dir.join("project/.notchling/checks.json"),
        FILE.replace("\"hi\"", "\"ho\""),
    )
    .ok();
    let err = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap_err();
    assert_eq!(err.data.unwrap()["reason"], "hash_changed");
}

#[test]
fn approval_is_kept_outside_the_repository() {
    let (dir, checks) = rig("outside");
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"].clone();
    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();
    assert!(dir.join("data/checks/approvals.json").exists());
    let other = ChecksOps::with_data(Arc::new(|| 0), Some(&dir.join("other-mac")), None);
    let config = other
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert_eq!(config["sets"][0]["state"], "not_approved");
}

#[test]
fn a_bad_file_is_reported_not_run() {
    let (dir, checks) = rig("bad");
    std::fs::write(
        dir.join("project/.notchling/checks.json"),
        r#"{"version":1,"sets":{"fast":{"steps":[{"id":"a","run":"make test"}]}}}"#,
    )
    .ok();
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert!(config["error"]
        .as_str()
        .unwrap_or_default()
        .contains("shell string"));
    let err = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap_err();
    assert_eq!(err.data.unwrap()["reason"], "bad_config");
}

#[cfg(target_os = "macos")]
#[test]
fn a_script_swapped_by_an_earlier_step_is_refused() {
    let (dir, checks) = rig("swap");
    std::fs::create_dir_all(dir.join("project/tools")).ok();
    std::fs::write(dir.join("project/tools/b.sh"), "echo good\n").ok();
    std::fs::write(dir.join("project/evil.sh"), "echo evil\n").ok();
    std::fs::write(
        dir.join("project/.notchling/checks.json"),
        r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[
            {"id":"swap","run":["/bin/cp","evil.sh","tools/b.sh"]},
            {"id":"run","run":["/bin/sh","tools/b.sh"]}]}},"env":{"pass":["PATH"]}}"#,
    )
    .ok();
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"].clone();
    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();
    let ran = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let steps = &ran["run"]["result"]["steps"];
    assert_eq!(steps[0]["verdict"], "pass", "{steps}");
    assert_eq!(steps[1]["verdict"], "error", "{steps}");
    assert!(!steps[1]["output"]
        .as_str()
        .unwrap_or_default()
        .contains("evil"));
}

#[test]
fn without_a_sandbox_nothing_runs_and_the_reason_says_so() {
    let (dir, checks) = rig("nosandbox");
    let marker = dir.join("project/ran").display().to_string();
    std::fs::write(
        dir.join("project/.notchling/checks.json"),
        format!(
            r#"{{"version":1,"sets":{{"fast":{{"steps":[{{"id":"t","run":["/usr/bin/touch",{marker:?}]}}]}}}}}}"#
        ),
    )
    .ok();
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"].clone();
    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();
    checks
        .sets
        .sandbox
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let err = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(err.data.unwrap()["reason"], "no_sandbox");
    assert!(!dir.join("project/ran").exists());
    assert_eq!(
        crate::contract::exit_of_reason("no_sandbox"),
        Some(crate::contract::REFUSED)
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn off_macos_an_approved_set_is_refused_with_no_sandbox() {
    let (dir, checks) = rig("offmac");
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"].clone();
    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();
    let err = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(err.data.unwrap()["reason"], "no_sandbox");
}

#[test]
fn for_layout_denies_the_data_folder_the_socket_and_home_secrets() {
    let dir = temp("layout");
    let layout = crate::layout::Layout {
        claude_dir: dir.join("claude"),
        data_dir: dir.join("data"),
        socket: dir.join("data/notchling.sock"),
        socket_given: true,
        fixture: true,
    };
    let checks = ChecksOps::for_layout(&layout);
    let deny = &checks.sets.deny;
    assert!(deny.contains(&layout.data_dir));
    assert!(deny.contains(&layout.socket));
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    for rel in [
        ".ssh",
        ".aws",
        ".netrc",
        ".config/gh",
        ".gnupg",
        ".docker/config.json",
        ".kube",
        ".claude.json",
        ".claude",
        ".codex",
        ".gemini",
        "Library/Keychains",
    ] {
        assert!(deny.contains(&home.join(rel)), "{rel}");
    }
}

fn kept(hash: &str) -> notchling_work::checks::last_runs::LastRun {
    notchling_work::checks::last_runs::LastRun {
        at: "2026-12-10T10:00:00Z".into(),
        hash: hash.into(),
        verdict: "pass".into(),
        ms: 12,
        sandboxed: true,
        steps: vec![],
    }
}

fn block_saving(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("data/checks")).ok();
    std::fs::write(dir.join("data/checks/runs"), b"not a folder").ok();
}

#[test]
fn a_run_that_could_not_be_saved_is_still_shown_and_the_failure_is_named() {
    let (dir, checks) = rig("unsaved");
    block_saving(&dir);
    let project = dir.join("project").display().to_string();
    let failed = checks.sets.keep_run(&project, "fast", kept("h1"));
    assert!(failed.is_some());
    assert_eq!(checks.sets.last_run(&project, "fast"), Some(kept("h1")));
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert_eq!(config["sets"][0]["lastRun"]["hash"], "h1");
}

#[test]
fn a_saved_run_replaces_the_one_held_after_a_failed_save() {
    let (dir, checks) = rig("resaved");
    block_saving(&dir);
    let project = dir.join("project").display().to_string();
    assert!(checks.sets.keep_run(&project, "fast", kept("h1")).is_some());
    std::fs::remove_file(dir.join("data/checks/runs")).ok();
    assert!(checks.sets.keep_run(&project, "fast", kept("h2")).is_none());
    assert_eq!(
        checks.sets.last_run(&project, "fast").map(|r| r.hash),
        Some("h2".to_string())
    );
}

#[test]
fn a_run_reply_names_a_failed_save() {
    if !sandboxed() {
        return;
    }
    let (dir, checks) = rig("reply-unsaved");
    block_saving(&dir);
    let config = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": path_of(&dir), "set": "fast", "hash": hash}),
        )
        .unwrap();
    let ran = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_RUN,
            &json!({"path": path_of(&dir)}),
        )
        .unwrap();
    assert!(ran["saveError"].as_str().is_some_and(|e| !e.is_empty()));
}

fn sandboxed() -> bool {
    notchling_work::checks::runner::sandbox_available()
}

#[cfg(unix)]
#[test]
fn only_a_jobs_own_folder_is_its_build_folder() {
    use crate::checks_sets::job_build;
    use notchling_engine::delegate::build_target::dir_in;
    use std::path::Path;
    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let (shared, repo, other) = (base.join("shared"), base.join("repo"), base.join("other"));
    let nested = repo.join("backend");
    for dir in [&shared, &repo.join(".git"), &nested, &other.join(".git")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(nested.join("Cargo.toml"), "").unwrap();
    std::fs::write(other.join("Cargo.toml"), "").unwrap();
    let text = |dir: &Path| dir.display().to_string();
    let job = text(&nested);
    assert_eq!(job_build(&shared, &repo, Some(&job)), None);
    let own = dir_in(&shared, &nested).unwrap();
    std::fs::create_dir(&own).unwrap();
    std::fs::create_dir(dir_in(&shared, &other).unwrap()).unwrap();
    assert_eq!(job_build(&shared, &repo, Some(&job)), Some(own.clone()));
    assert_eq!(job_build(&shared, &repo, None), None);
    assert_eq!(job_build(&shared, &repo, Some(&text(&other))), None);
    let linked = base.join("linked");
    std::os::unix::fs::symlink(&shared, &linked).unwrap();
    assert_eq!(job_build(&linked, &repo, Some(&job)), None);
    std::fs::remove_dir(&own).unwrap();
    std::os::unix::fs::symlink(&other, &own).unwrap();
    assert_eq!(job_build(&shared, &repo, Some(&job)), None);
}

#[test]
fn a_check_step_sees_the_review_scope_only_in_a_safe_form() {
    use crate::checks_sets::{review_env, REVIEW_NOT_BY_ENV, REVIEW_SINCE_ENV};
    let args = json!({"since": "0123abcd", "notBy": "gpt-6.3-astra"});
    assert_eq!(
        review_env(&args, REVIEW_SINCE_ENV).as_deref(),
        Some("0123abcd")
    );
    assert_eq!(
        review_env(&args, REVIEW_NOT_BY_ENV).as_deref(),
        Some("gpt-6.3-astra")
    );
    let odd = json!({"since": "HEAD; rm -rf", "notBy": "a b"});
    assert_eq!(review_env(&odd, REVIEW_SINCE_ENV), None);
    assert_eq!(review_env(&odd, REVIEW_NOT_BY_ENV), None);
    assert_eq!(review_env(&json!({}), REVIEW_SINCE_ENV), None);
}

#[test]
fn a_worktree_of_the_main_project_runs_in_place() {
    let dir = scratch("worktree");
    let main = dir.join("main");
    std::fs::create_dir_all(&main).unwrap();
    if !git_ok(&main, &["init", "-q"]) {
        return;
    }
    project(&main.join("app"));
    assert!(git_ok(&main, &["add", "."]));
    assert!(git_ok(&main, &["commit", "-q", "-m", "one"]));
    let tree = dir.join("tree");
    assert!(git_ok(
        &main,
        &["worktree", "add", "-q", &tree.display().to_string()]
    ));
    let inside = tree.join("app");
    let args = full_args(&inside);
    let ran = crate::checks_sets::worktree_of(&args, &main.join("app")).unwrap();
    assert_eq!(ran, inside);
    let elsewhere = json!({"in": dir.join("other").display().to_string()});
    assert!(crate::checks_sets::worktree_of(&elsewhere, &main.join("app")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sibling_worktree_runs_the_checks_of_a_linked_worktree_project() {
    let dir = scratch("sibling");
    let main = dir.join("main");
    std::fs::create_dir_all(&main).unwrap();
    if !git_ok(&main, &["init", "-q"]) {
        return;
    }
    project(&main.join("app"));
    assert!(git_ok(&main, &["add", "."]));
    assert!(git_ok(&main, &["commit", "-q", "-m", "one"]));
    let linked = dir.join("linked");
    let eval = dir.join("eval");
    for tree in [&linked, &eval] {
        assert!(git_ok(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &tree.display().to_string()
            ]
        ));
    }
    let args = json!({"in": eval.join("app").display().to_string()});
    let ran = crate::checks_sets::worktree_of(&args, &linked.join("app")).unwrap();
    assert_eq!(ran, eval.join("app"));
    let _ = std::fs::remove_dir_all(&dir);
}
