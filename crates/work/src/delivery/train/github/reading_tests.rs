use super::fake::{repo, FixedJwt, Script, A};
use super::GithubHost;
use crate::delivery::tier::Tier;
use crate::delivery::train::gates::{GatePost, Gates};
use serde_json::json;
use std::sync::Arc;

fn reading(script: &Arc<Script>, results: &[&str]) -> GithubHost {
    GithubHost::reading(script.clone(), Arc::new(FixedJwt), results)
}

fn asked(results: &[&str]) -> serde_json::Value {
    let script = Script::new();
    script.on(
        "GET",
        "/pulls/7",
        200,
        json!({"commits": 1, "head": {"sha": A}}),
    );
    script.on("GET", "/pulls/7/files?per_page=100&page=1", 200, json!([]));
    reading(&script, results)
        .changes(&repo(), 7, A)
        .expect("changes");
    script.minted().expect("minted")["permissions"].clone()
}

#[test]
fn a_reading_client_asks_for_no_write_permission_and_no_checks() {
    assert_eq!(
        asked(&[]),
        json!({"contents": "read", "pull_requests": "read", "issues": "read", "metadata": "read"})
    );
}

#[test]
fn results_are_asked_for_only_when_the_installation_has_them() {
    let checks = asked(&["checks"]);
    assert_eq!(checks["checks"], "read");
    assert!(checks["statuses"].is_null());
    let both = asked(&["checks", "statuses", "administration"]);
    assert_eq!(
        (&both["checks"], &both["statuses"]),
        (&json!("read"), &json!("read"))
    );
    assert!(both["administration"].is_null());
}

#[test]
fn a_reading_client_never_posts() {
    let script = Script::new();
    let post = GatePost {
        number: 7,
        head: A.to_string(),
        main: A.to_string(),
        branch: "main".to_string(),
        tier: Tier::T1,
        merge: true,
        summary: "s".to_string(),
    };
    assert!(reading(&script, &[]).post(&repo(), &post).is_err());
    assert!(script.calls().is_empty());
}
