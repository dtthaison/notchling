use super::*;
use notchling_work::bots::{Outcome, Run};
use notchling_work::github::write_fake::FAKE_TOKEN;

#[test]
fn runs_default_and_cap_their_limit() {
    let r = rig("runs", true);
    r.install("review-only", "p");
    let out = r.agent(ops::BOTS_RUNS, json!({"limit": 100000})).unwrap();
    assert_eq!(out["runs"], json!([]));
    assert_eq!(
        r.agent(ops::BOTS_RUNS, json!({"project": "ghost"}))
            .map(|_| ())
            .err(),
        None
    );
}

#[test]
fn a_failed_run_lists_its_reason_without_a_token_or_a_path() {
    let r = rig("run-reason", true);
    for id in ["r1", "r2"] {
        let run = Run {
            id: id.into(),
            item: None,
            trigger: None,
            machine: "m".into(),
            tool: "agy".into(),
            model: String::new(),
            idem_key: id.into(),
            started: 1,
            ended: None,
            outcome: None,
        };
        r.store.start_run(&run).unwrap();
        r.store.end_run(id, 2, Outcome::Failed).unwrap();
    }
    let told = format!("GitHub refused {FAKE_TOKEN}, see /Users/x/log");
    r.store.set_run_note("r2", &told).unwrap();
    let out = r.agent(ops::BOTS_RUNS, json!({})).unwrap();
    assert_eq!(out["runs"][0]["note"], "GitHub refused … see …");
    assert_eq!(out["runs"][1]["note"], Value::Null);
}
