use crate::delivery_ops::DeliveryOps;
use notchling_engine::checks::approvals::{Approval, Approvals};
use notchling_engine::delivery::config::parse_lenient;
use notchling_engine::delivery::source::Source;
use notchling_engine::github::FakeGitHub;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const REPO: &str = include_str!("../../engine/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../engine/tests/fixtures/github/delivery_config.json");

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

fn checkout(tag: &str) -> (DeliveryOps, Tmp) {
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
    write(
        &work.join(".github").join("workflows").join("rust.yml"),
        WORKFLOW,
    );
    write(
        &work.join(".github").join("workflows").join("phone.yml"),
        PHONE,
    );
    write(&work.join(".notchling").join("delivery.json"), CONFIG);
    Approvals::new(&data)
        .put(Approval {
            project: work.display().to_string(),
            set: "fast".to_string(),
            hash: "h".to_string(),
            by: "maintainer".to_string(),
            at: "2026-12-18".to_string(),
        })
        .expect("approval");
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok("repos/octo/hello", REPO, None);
    gh.transport().ok(
        "repos/octo/hello/contents/.notchling/delivery.json",
        CONFIG,
        None,
    );
    let source: Arc<dyn Source> = gh;
    let ops = DeliveryOps::build(source, data, Arc::new(Vec::new));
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
            {"name": "rust-affected", "field": "checks.pr"},
            {"name": "phone-affected", "field": "checks.pr"},
            {"name": "repro", "field": "bugRepro.check"},
        ])
    );
}

#[test]
fn status_without_a_local_checkout_leaves_the_warning_out() {
    let (ops, _tmp) = checkout("elsewhere");
    let reply = ops
        .status(&json!({"project": "octo/other"}))
        .expect("status");
    assert!(reply["projects"][0].get("unknownChecks").is_none());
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
