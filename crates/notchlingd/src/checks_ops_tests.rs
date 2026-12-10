use super::*;
use notchling_local_api::{ClientKind, ErrorCode, Tier};

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures/checks")
        .join(name)
        .join("repo")
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn ops_at(ms: i64) -> Arc<ChecksOps> {
    ChecksOps::new(Arc::new(move || ms))
}

#[test]
fn both_ops_are_agent_reads() {
    let checks = ops_at(0);
    for op in [ops::CHECKS_SCAN, ops::CHECKS_SCORECARD] {
        let spec = checks.spec(op).map(|s| (s.tier, s.acts));
        assert_eq!(spec, Some((Tier::Agent, false)), "{op}");
    }
    assert!(checks.spec("checks.gate.request").is_none());
}

#[test]
fn scan_returns_and_keeps_the_scorecard() {
    let checks = ops_at(1_765_270_800_000);
    let path = fixture("rust");
    let reply = checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": path}))
        .unwrap_or_default();
    assert_eq!(reply["scorecard"]["project"], json!(path));
    assert_eq!(reply["scorecard"]["stacks"], json!(["rust"]));
    assert_eq!(reply["scorecard"]["layers"][0]["id"], json!("L1-shape"));
    assert!(reply["scorecard"]["scannedAt"]
        .as_str()
        .is_some_and(|t| t.starts_with("2025-12-09")));
    let all = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .unwrap_or_default();
    assert_eq!(all["scorecards"].as_array().map(Vec::len), Some(1));
    assert_eq!(all["scorecards"][0], reply["scorecard"]);
}

#[test]
fn scorecard_scans_a_project_it_has_not_seen() {
    let checks = ops_at(0);
    let reply = checks
        .call(
            &agent(),
            ops::CHECKS_SCORECARD,
            &json!({"path": fixture("go")}),
        )
        .unwrap_or_default();
    assert_eq!(reply["scorecards"][0]["stacks"], json!(["go"]));
}

#[test]
fn a_relative_or_missing_path_is_refused() {
    let checks = ops_at(0);
    for args in [
        json!({}),
        json!({"path": "relative/dir"}),
        json!({"path": "/no/such/folder/for/checks"}),
        json!({"path": 3}),
    ] {
        let code = checks
            .call(&agent(), ops::CHECKS_SCAN, &args)
            .err()
            .map(|e| e.code);
        assert_eq!(code, Some(ErrorCode::BadRequest), "{args}");
    }
}

#[test]
fn the_same_folder_scans_the_same_way_twice() {
    let checks = ops_at(5);
    let args = json!({"path": fixture("monorepo")});
    let a = checks
        .call(&agent(), ops::CHECKS_SCAN, &args)
        .unwrap_or_default();
    let b = checks
        .call(&agent(), ops::CHECKS_SCAN, &args)
        .unwrap_or_default();
    assert_eq!(a, b);
}
