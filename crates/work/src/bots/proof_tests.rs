use super::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::fmt::Debug;

fn round_trip<T: DeserializeOwned + Serialize + Debug>(value: Value) {
    let decoded = serde_json::from_value::<T>(value.clone()).expect("wire shape");
    assert_eq!(serde_json::to_value(decoded).expect("encoded"), value);
}

#[test]
fn check_and_result_use_the_runner_shapes() {
    round_trip::<CheckV1>(json!({
        "job": "j", "sha": "head", "base": "base", "kinds": ["repro_main", "full"],
        "test": {"kind": "cargo", "package": "package", "filter": "filter"},
        "timeoutS": 30, "lock": {"cargo": "hash", "pub": null}
    }));
    round_trip::<ResultV1>(json!({
        "job": "j", "sha": "head", "steps": [{"name": "cargo", "result": "pass", "ms": 100, "log": "cargo.log"}],
        "repro": {"main": "fail", "branch": "pass"}
    }));
}

#[test]
fn progress_and_proof_use_the_work_shapes() {
    round_trip::<ProgressV1>(json!({
        "state": "building", "detail": "checking_repro", "attempt": 2, "writerRuns": 2,
        "stepUps": 0, "fixRounds": 1, "reviewRounds": 0, "ciRounds": 0, "checkMs": 150,
        "units": 2.5, "checks": {"passed": 1, "failed": 0, "running": 1}
    }));
    round_trip::<ProofV1>(json!({
        "item": "w", "issue": 1, "spec": {"sha256": "spec"}, "base": "base", "head": "head",
        "commits": [{"sha": "test", "role": "test"}, {"sha": "head", "role": "review_fix"}],
        "checks": [{"kind": "full", "node": "worker", "result": "pass", "ms": 100, "log": "o-1"}],
        "zone": {"result": "pass", "protected": []}, "scope": {"files": 3, "lines": 50},
        "review": {"head": "head", "model": "reviewer", "verdict": "merge", "rounds": 2,
                   "findings": {"must": 1, "should": 0}},
        "writer": {"tool": "writer", "model": "model", "effort": "high", "runs": 3, "stepUp": true},
        "cost": {"units": 2.5, "tokens": 500}, "outputs": ["o-1"]
    }));
}
