use crate::delivery_ops::DeliveryOps;
use notchling_engine::checks::approvals::{Approval, Approvals};
use notchling_engine::delivery::checkout_git::FakeGit;
use notchling_engine::delivery::config::parse_lenient;
use notchling_engine::delivery::source::Source;
use notchling_engine::github::FakeGitHub;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const REPO: &str = include_str!("../../../engine/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../../engine/tests/fixtures/github/delivery_config.json");

const WORKFLOW: &str = "on: pull_request\njobs:\n  guard:\n    runs-on: ubuntu-latest\n  rust-test:\n    runs-on: ubuntu-latest\n  rust-clippy:\n    runs-on: ubuntu-latest\n  rust-deny:\n    runs-on: ubuntu-latest\n  node-builds:\n    runs-on: ubuntu-latest\n";

const PHONE: &str = "on: pull_request\njobs:\n  phone-analyze:\n    runs-on: ubuntu-latest\n  phone-test:\n    name: phone-test\n    runs-on: macos-latest\n";

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("folder");
    }
    std::fs::write(path, text).expect("write");
}

struct Setup {
    approve: bool,
    git: FakeGit,
    local: String,
    remote: String,
    extra: &'static str,
}

impl Setup {
    fn plain() -> Self {
        Setup {
            approve: true,
            git: FakeGit::clean("main"),
            local: CONFIG.to_string(),
            remote: CONFIG.to_string(),
            extra: "",
        }
    }
}

fn checkout(tag: &str) -> (DeliveryOps, Tmp) {
    checkout_with(tag, Setup::plain())
}

fn checkout_with(tag: &str, setup: Setup) -> (DeliveryOps, Tmp) {
    let base = std::env::temp_dir().join(format!("nl-delivery-names-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("base");
    let base = std::fs::canonicalize(&base).expect("real base");
    let data = base.join("data");
    let work = base.join("work").join("hello");
    write(
        &work.join(".git").join("config"),
        "[remote \"origin\"]\n\turl = https://github.com/octo/hello.git\n",
    );
    write(&work.join(".git").join("HEAD"), "ref: refs/heads/main\n");
    write(
        &work.join(".github").join("workflows").join("rust.yml"),
        WORKFLOW,
    );
    write(
        &work.join(".github").join("workflows").join("phone.yml"),
        PHONE,
    );
    write(&work.join(".notchling").join("delivery.json"), &setup.local);
    if !setup.extra.is_empty() {
        write(
            &work.join(".github").join("workflows").join("extra.yml"),
            setup.extra,
        );
    }
    if setup.approve {
        Approvals::new(&data)
            .put(Approval {
                project: work.display().to_string(),
                set: "fast".to_string(),
                hash: "h".to_string(),
                by: "maintainer".to_string(),
                at: "2026-12-18".to_string(),
                from: None,
            })
            .expect("approval");
    } else {
        std::fs::create_dir_all(&data).expect("data");
    }
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok("repos/octo/hello", REPO, None);
    gh.transport().ok(
        "repos/octo/hello/contents/.notchling/delivery.json",
        &setup.remote,
        None,
    );
    let source: Arc<dyn Source> = gh;
    let ops = DeliveryOps::build(source, data, Arc::new(Vec::new)).with_git(Arc::new(setup.git));
    (ops, Tmp(base))
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[test]
fn status_lists_required_checks_no_workflow_reports() {
    let (ops, _tmp) = checkout("status");
    let reply = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    assert_eq!(
        reply["projects"][0]["unknownChecks"],
        json!([
            {"name": "rust-affected", "field": "checks.pr", "from": "delivery"},
            {"name": "phone-affected", "field": "checks.pr", "from": "delivery"},
            {"name": "repro", "field": "bugRepro.check", "from": "delivery"},
        ])
    );
}

#[test]
fn status_shows_when_the_remote_branch_was_last_fetched() {
    let (ops, _tmp) = checkout("remote-at");
    let reply = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    assert_eq!(
        reply["projects"][0]["remoteRefAt"],
        json!("2026-12-17T10:00:00+00:00")
    );
}

#[test]
fn a_refusal_names_unknown_and_unsure_checks_together() {
    let setup = Setup {
        extra: "on:\n  pull_request:\n    paths: [crates/**]\njobs:\n  rust-affected:\n    runs-on: x\n",
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("both", setup);
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [{"key": "phase", "value": "1"}],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unknown_checks");
    assert!(
        error.message.contains("phone-affected"),
        "{}",
        error.message
    );
    assert!(
        error
            .message
            .contains(".github/workflows/extra.yml reports a required check but its paths filter"),
        "{}",
        error.message
    );
    let reply = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    let row = &reply["projects"][0];
    assert_eq!(row["unsureChecks"][0]["name"], json!("rust-affected"));
    assert_eq!(row["unsureChecks"][0]["why"], json!("filtered_trigger"));
}

#[test]
fn status_without_a_known_main_checkout_says_names_cannot_be_checked() {
    let setup = Setup {
        approve: false,
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("elsewhere", setup);
    let reply = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    let row = &reply["projects"][0];
    assert!(row.get("unknownChecks").is_none(), "{row}");
    assert_eq!(row["checksUnverifiable"], json!({"why": "no_checkout"}));
}

#[test]
fn a_phase_above_0_is_refused_without_a_known_main_checkout() {
    let setup = Setup {
        approve: false,
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("no-checkout", setup);
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [
                {"key": "phase", "value": "1"},
                {"key": "checks.pr", "value": ["guard"]},
                {"key": "bugRepro.check", "value": "guard"},
            ],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unverifiable");
    assert!(
        error.message.contains("main checkout as a Checks folder"),
        "{}",
        error.message
    );
}

#[test]
fn a_phase_above_0_is_refused_while_the_checkout_is_off_the_default_branch() {
    let setup = Setup {
        git: FakeGit::clean("topic"),
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("topic", setup);
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [
                {"key": "phase", "value": "1"},
                {"key": "checks.pr", "value": ["guard"]},
                {"key": "bugRepro.check", "value": "guard"},
            ],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unverifiable");
    assert!(
        error.message.contains("Switch it to the default branch"),
        "{}",
        error.message
    );
}

#[test]
fn status_and_the_guard_check_against_the_same_default_branch() {
    let setup = Setup {
        local: CONFIG.replacen("\"branch\": \"main\"", "\"branch\": \"release\"", 1),
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("one-branch", setup);
    let before = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    assert_eq!(
        before["projects"][0]["checksUnverifiable"]["default"],
        json!("release")
    );
    ops.config_set(&json!({
        "project": "octo/hello",
        "changes": [{"key": "size.t0Lines", "value": "200"}],
    }))
    .expect("phase 0 is not checked");
    let after = ops
        .status(&json!({"project": "octo/hello"}))
        .expect("status");
    let row = &after["projects"][0];
    assert!(row.get("checksUnverifiable").is_none(), "{row}");
    assert!(row["unknownChecks"].is_array(), "{row}");
}

#[test]
fn a_staged_change_to_a_workflow_is_refused_as_unverifiable() {
    let setup = Setup {
        git: FakeGit {
            status: Some("M  .github/workflows/rust.yml\n".to_string()),
            ..FakeGit::clean("main")
        },
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("staged", setup);
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [
                {"key": "phase", "value": "1"},
                {"key": "checks.pr", "value": ["guard"]},
                {"key": "bugRepro.check", "value": "guard"},
            ],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unverifiable");
    assert!(
        error.message.contains(".github/workflows/rust.yml"),
        "{}",
        error.message
    );
}

#[test]
fn any_edit_at_phase_1_is_refused_while_a_required_check_is_unknown() {
    let setup = Setup {
        remote: CONFIG.replacen('{', "{\n  \"phase\": 1,", 1),
        ..Setup::plain()
    };
    let (ops, _tmp) = checkout_with("phase-1", setup);
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [{"key": "size.t0Lines", "value": "200"}],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unknown_checks");
    assert!(error.message.contains("rust-affected"), "{}", error.message);
    assert!(
        error.message.contains(".notchling/delivery.json"),
        "{}",
        error.message
    );
}

#[test]
fn raising_the_phase_is_refused_while_a_required_check_is_unknown() {
    let (ops, _tmp) = checkout("refused");
    let error = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [{"key": "phase", "value": "1"}],
        }))
        .expect_err("refused");
    assert_eq!(reason(&error), "unknown_checks");
    assert!(error.message.contains("rust-affected"), "{}", error.message);
    assert!(error.message.contains("repro"), "{}", error.message);
}

#[test]
fn raising_the_phase_with_reported_names_goes_through() {
    let (ops, _tmp) = checkout("allowed");
    let reply = ops
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [
                {"key": "phase", "value": "1"},
                {"key": "checks.pr", "value": ["guard", "rust-test", "phone-test"]},
                {"key": "bugRepro.check", "value": "rust-test"},
            ],
        }))
        .expect("allowed");
    let content = reply["content"].as_str().expect("content");
    let config = parse_lenient(content).expect("a valid file");
    assert_eq!(config.phase, 1);
    assert_eq!(config.bug_repro.check, "rust-test");
}

#[test]
fn other_edits_at_phase_0_are_not_checked() {
    let (ops, _tmp) = checkout("other");
    ops.config_set(&json!({
        "project": "octo/hello",
        "changes": [{"key": "size.t0Lines", "value": "200"}],
    }))
    .expect("not refused");
}
