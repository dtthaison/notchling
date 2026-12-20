use crate::delivery_ops::{DeliveryOps, MAX_PULLS};
use crate::op_group::OpGroup;
use notchling_engine::delivery::source::Source;
use notchling_engine::github::FakeGitHub;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const REPO: &str = include_str!("../../../engine/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../../engine/tests/fixtures/github/delivery_config.json");

const LIST: &str = r#"[
 {"number":7,"title":"Docs fix","body":null,"created_at":"2026-11-01T08:00:00Z","updated_at":"2026-11-03T08:00:00Z","merged_at":"2026-11-03T08:00:00Z","base":{"ref":"main"}},
 {"number":6,"title":"Code","body":null,"created_at":"2026-11-01T08:00:00Z","updated_at":"2026-11-02T08:00:00Z","merged_at":"2026-11-02T08:00:00Z","base":{"ref":"main"}}
]"#;
const SEVEN: &str = r#"[{"filename":"docs/a.md","status":"modified","additions":4,"deletions":1}]"#;
const SIX: &str =
    r#"[{"filename":"crates/a/src/b.rs","status":"modified","additions":4,"deletions":1}]"#;

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn delivery() -> (DeliveryOps, Tmp) {
    let dir = std::env::temp_dir().join(format!("nl-delivery-preview-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let gh = Arc::new(FakeGitHub::fake());
    let routes = [
        ("repos/octo/hello", REPO),
        ("repos/octo/hello/contents/.notchling/delivery.json", CONFIG),
        ("repos/octo/hello/pulls", LIST),
        (
            "repos/octo/hello/pulls/7",
            r#"{"title":"Docs fix","commits":1}"#,
        ),
        ("repos/octo/hello/pulls/7/files", SEVEN),
        (
            "repos/octo/hello/pulls/6",
            r#"{"title":"Code","commits":1}"#,
        ),
        ("repos/octo/hello/pulls/6/files", SIX),
    ];
    for (route, body) in routes {
        gh.transport().ok(route, body, None);
    }
    let source: Arc<dyn Source> = gh;
    let ops = DeliveryOps::build(source, dir.clone(), Arc::new(Vec::new));
    (ops, Tmp(dir))
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn args(count: Option<u64>) -> Value {
    let mut args = json!({
        "project": "octo/hello",
        "changes": [{"key": "tiers.t2", "value": "[]"}],
    });
    if let Some(count) = count {
        args["count"] = json!(count);
    }
    args
}

#[test]
fn a_preview_tiers_the_last_merged_pulls_with_the_old_and_the_new_file() {
    let (ops_group, _tmp) = delivery();
    let reply = ops_group.config_preview(&args(None)).expect("preview");
    assert_eq!(reply["count"], 2);
    assert_eq!(reply["before"], json!({"T0": 0, "T1": 0, "T2": 2}));
    assert_eq!(reply["after"], json!({"T0": 0, "T1": 2, "T2": 0}));
    assert_eq!(reply["complete"], true);
    let moved = reply["moved"].as_array().expect("moved");
    assert_eq!(moved.len(), 2);
    assert_eq!(moved[0]["number"], 7);
    assert_eq!(moved[0]["from"], "T2");
    assert_eq!(moved[0]["to"], "T1");
    assert_eq!(moved[0]["lines"], 5);
    assert_eq!(reply["project"], "octo/hello");
    assert_eq!(reply["branch"], "main");
}

#[test]
fn a_preview_changes_nothing_and_is_an_agent_read() {
    let (ops_group, _tmp) = delivery();
    let spec = ops_group.spec(ops::DELIVERY_CONFIG_PREVIEW).expect("spec");
    assert_eq!(spec.tier, Tier::Agent);
    assert!(!spec.acts);
    let reply = ops_group
        .call(&agent(), ops::DELIVERY_CONFIG_PREVIEW, &args(Some(1)))
        .expect("call");
    assert_eq!(reply["count"], 1);
}

#[test]
fn a_count_outside_the_range_is_refused() {
    let (ops_group, _tmp) = delivery();
    for count in [0, u64::from(MAX_PULLS) + 1] {
        let error = ops_group
            .config_preview(&args(Some(count)))
            .expect_err("range");
        assert!(error.message.contains("count"));
    }
}

#[test]
fn a_preview_without_changes_is_refused() {
    let (ops_group, _tmp) = delivery();
    let error = ops_group
        .config_preview(&json!({"project": "octo/hello"}))
        .expect_err("empty");
    assert!(error.message.contains("changes"));
}
