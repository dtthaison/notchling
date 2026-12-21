use super::*;
use crate::consent_testkit::agent_caller;
use notchling_events::field::FieldValue;
use notchling_events::{Emit, MemorySink};
use notchling_local_api::{bind_identity, AgentIdentity};
use std::sync::Arc;

fn identity(session: Option<&str>, verified: bool) -> AgentIdentity {
    let mut who = AgentIdentity::shell();
    who.verified = verified;
    who.session = session.map(str::to_string);
    who
}

fn rig() -> (ReviewOps, Arc<MemorySink>) {
    let sink = Arc::new(MemorySink::new());
    let emit: Arc<dyn Emit> = sink.clone();
    let events = Events::fixed(emit, notchling_events::Salt([1; 32]));
    (ReviewOps::new(events), sink)
}

fn record(ops: &ReviewOps, args: Value) -> Result<Value, ApiError> {
    let _bound = bind_identity(Some(identity(Some("notchling:s1"), true)));
    ops.call(&agent_caller(), ops::AGENT_REVIEWED, &args)
}

fn record_as(who: Option<AgentIdentity>, ops: &ReviewOps, args: Value) -> Result<Value, ApiError> {
    let _bound = bind_identity(who);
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
    assert_eq!(event.fields.names().len(), 6);
    assert!(event.fields.get("model").is_some());
    assert_eq!(event.fields.get("unreached"), Some(&FieldValue::Null));
}

#[test]
fn a_fallback_review_names_the_model_the_read_role_wanted() {
    let (review, sink) = rig();
    record(
        &review,
        json!({"session": "notchling:s1", "tool": "Bash", "verdict": "ask",
            "model": "session-model", "unreached": "claude-sonnet-5-5"}),
    )
    .unwrap();
    record(
        &review,
        json!({"session": "notchling:s1", "tool": "Bash", "verdict": "ask",
            "model": "claude-sonnet-5-5"}),
    )
    .unwrap();
    let events = sink.events();
    let unreached = events[0].fields.get("unreached");
    assert_ne!(unreached, Some(&FieldValue::Null));
    assert!(unreached.is_some());
    assert_eq!(unreached, events[1].fields.get("model"));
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
    assert_eq!(review.spec(ops::AGENT_REVIEWED), Some(OpSpec::AGENT_ACTS));
    assert_eq!(review.spec(ops::AGENT_STATE), None);
}

#[test]
fn a_review_of_another_session_or_from_an_unknown_caller_writes_nothing() {
    let (review, sink) = rig();
    let args = json!({"session": "notchling:s2", "tool": "Bash", "verdict": "allow"});
    for who in [
        None,
        Some(identity(None, false)),
        Some(identity(Some("notchling:s1"), false)),
        Some(identity(Some("notchling:s1"), true)),
    ] {
        let e = record_as(who, &review, args.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
    }
    assert!(sink.events().is_empty());
}

#[test]
fn a_review_is_recorded_under_the_callers_own_session_named_either_way() {
    let (review, sink) = rig();
    for named in ["notchling:s1", "s1"] {
        let args = json!({"session": named, "tool": "Bash", "verdict": "deny"});
        record_as(Some(identity(Some("notchling:s1"), true)), &review, args).unwrap();
    }
    let events = sink.events();
    assert_eq!(events.len(), 2);
    let first = events[0].fields.get("session");
    assert!(first.is_some());
    assert_eq!(first, events[1].fields.get("session"));
}

#[test]
fn the_review_op_is_a_write_op_in_the_acts_list() {
    let acts = crate::op_kinds::FAMILIES
        .iter()
        .any(|f| f.acts.contains(&ops::AGENT_REVIEWED));
    let reads = crate::op_kinds::FAMILIES
        .iter()
        .any(|f| f.reads.contains(&ops::AGENT_REVIEWED));
    assert!(acts && !reads);
}
