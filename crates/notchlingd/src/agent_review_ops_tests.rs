use super::*;
use crate::consent_testkit::agent_caller;
use notchling_events::{Emit, MemorySink};
use std::sync::Arc;

fn rig() -> (ReviewOps, Arc<MemorySink>) {
    let sink = Arc::new(MemorySink::new());
    let emit: Arc<dyn Emit> = sink.clone();
    let events = Events::fixed(emit, notchling_events::Salt([1; 32]));
    (ReviewOps::new(events), sink)
}

fn record(ops: &ReviewOps, args: Value) -> Result<Value, ApiError> {
    ops.call(&agent_caller(), ops::AGENT_REVIEWED, &args)
}

#[test]
fn a_reviewer_decision_becomes_an_audit_event() {
    let (review, sink) = rig();
    let reply = record(
        &review,
        json!({"session": "notchling:s1", "tool": "Bash", "verdict": "allow",
            "model": "judge-1", "reasonChars": 21}),
    )
    .unwrap();
    assert_eq!(reply["recorded"], true);
    assert_eq!(sink.names(), vec!["agent.auto_reviewed"]);
    let event = &sink.events()[0];
    assert_eq!(event.fields.names().len(), 5);
    assert!(event.fields.get("model").is_some());
}

#[test]
fn every_verdict_is_recorded_and_a_bad_one_is_refused() {
    let (review, sink) = rig();
    for verdict in ["allow", "deny", "ask"] {
        record(
            &review,
            json!({"session": "notchling:s1", "tool": "Edit", "verdict": verdict}),
        )
        .unwrap();
    }
    assert_eq!(sink.events().len(), 3);
    for bad in [
        json!({"session": "notchling:s1", "tool": "Edit", "verdict": "maybe"}),
        json!({"tool": "Edit", "verdict": "allow"}),
        json!({"session": "notchling:s1", "verdict": "allow"}),
    ] {
        assert!(record(&review, bad).is_err());
    }
    assert_eq!(sink.events().len(), 3);
}

#[test]
fn only_its_own_op_has_a_spec() {
    let (review, _) = rig();
    assert_eq!(review.spec(ops::AGENT_REVIEWED), Some(OpSpec::AGENT_READ));
    assert_eq!(review.spec(ops::AGENT_STATE), None);
}
