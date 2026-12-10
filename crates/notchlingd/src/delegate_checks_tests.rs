use super::*;

fn reply(verdict: &str) -> Value {
    json!({"run": {"result": {
        "set": "full",
        "verdict": verdict,
        "ms": 3000,
        "sandboxed": true,
        "network": false,
        "steps": [{"id": "unit", "verdict": verdict, "ms": 3000, "exit": 1,
                   "output": "test result: FAILED. 2 failed\n", "outputCut": false}]
    }}})
}

#[test]
fn a_passing_or_skipped_set_is_green() {
    assert_eq!(ended_of(&reply("pass")), Some(Ended::Green));
    assert_eq!(ended_of(&reply("skipped")), Some(Ended::Green));
}

#[test]
fn a_failing_set_carries_its_summary() {
    let Some(Ended::Failed(summary)) = ended_of(&reply("fail")) else {
        panic!("not failed");
    };
    assert!(summary.starts_with("Checks failed: unit"), "{summary}");
}

#[test]
fn no_result_or_no_checks_file_is_no_answer() {
    assert_eq!(ended_of(&json!({})), None);
    let dir = std::env::temp_dir().join(format!("nl-delegate-checks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    assert_eq!(run_full(&dir.join("no.sock"), &dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}
