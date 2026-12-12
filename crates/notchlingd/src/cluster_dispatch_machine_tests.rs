use super::{remote_record, run_recorded, tag_machine, Recording};
use crate::limits_ops_tests::TempDir;
use notchling_engine::delegate::record::{self, Delegation, End};
use notchling_local_api::{ops, ClientError};
use serde_json::{json, Value};
use std::path::Path;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_remote_run_is_recorded_with_its_machine_and_a_followup_is_not() {
    let args = strings(&["agy", "--folder", "/srv/w", "--", "Look at it"]);
    let record = remote_record(
        "m1",
        "d-1",
        &args,
        ("parent", "/here"),
        (Path::new("/here"), None),
        (10.0, 7),
    )
    .expect("record");
    assert_eq!(record.machine.as_deref(), Some("m1"));
    assert_eq!(record.parent_session, "parent");
    assert_eq!(record.tool, "agy");
    assert_eq!(record.pid, 7);
    assert_eq!(record.dispatch.as_deref(), Some("d-1"));
    assert_eq!(record.file_name(), "agy-remote-d-1.json");
    let followup = strings(&["followup", "job-1", "--", "more"]);
    assert!(remote_record(
        "m1",
        "d-1",
        &followup,
        ("parent", "/here"),
        (Path::new("/here"), None),
        (10.0, 7),
    )
    .is_none());
}

#[test]
fn json_output_of_a_remote_run_carries_the_machine() {
    let tagged = tag_machine("{\"reply\":\"ok\"}\n", "m1", true);
    let value: serde_json::Value = serde_json::from_str(&tagged).unwrap();
    assert_eq!(value["machine"], "m1");
    assert_eq!(value["reply"], "ok");
    assert_eq!(tag_machine("plain", "m1", true), "plain");
    assert_eq!(tag_machine("{\"a\":1}", "m1", false), "{\"a\":1}");
}

fn status() -> Value {
    json!({
        "me": "aaaaaaaaaaaaaaaa",
        "members": [
            {"id": "aaaaaaaaaaaaaaaa", "name": "mac", "state": "active"},
            {"id": "bbbbbbbbbbbbbbbb", "name": "m1", "state": "active"},
        ],
    })
}

fn wired(
    machine: &str,
    parent: Option<&str>,
    reply: Result<Value, ClientError>,
) -> (i32, Vec<Delegation>) {
    let tmp = TempDir::new("remote-record");
    let dir = tmp.path("delegations");
    let recording = parent.map(|parent| Recording {
        dir: dir.clone(),
        parent: parent.into(),
        parent_cwd: "/here".into(),
        pid: std::process::id(),
    });
    let mut reply = Some(reply);
    let mut call = |op: &str, _: Value| -> Result<Value, ClientError> {
        match op {
            ops::CLUSTER_STATUS => Ok(status()),
            _ => reply.take().expect("one dispatch"),
        }
    };
    let rest = strings(&["agy", "--folder", "/srv/w", "--json", "--", "Look at it"]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_recorded(
        machine,
        &rest,
        (Path::new("/here"), None),
        &mut call,
        (&mut out, &mut err),
        recording.as_ref(),
    );
    (code, record::read_all(&dir))
}

fn done(exit: i64, out: &Value) -> Result<Value, ClientError> {
    Ok(json!({"job": "j", "state": "done", "exit": exit, "out": format!("{out}\n"), "err": ""}))
}

#[test]
fn a_finished_remote_run_leaves_one_ended_record_with_the_real_name_and_what_the_reply_said() {
    let outcome = json!({
        "tool": "agy", "ok": true, "reply": "fine",
        "account": "them@example.com", "model": "gemini-4-carbon", "effort": "high",
    });
    let (code, records) = wired("M1", Some("parent"), done(0, &outcome));
    assert_eq!(code, 0);
    assert_eq!(records.len(), 1);
    let one = &records[0];
    assert_eq!(one.machine.as_deref(), Some("m1"));
    assert_eq!(one.account.as_deref(), Some("them@example.com"));
    assert_eq!(one.model.as_deref(), Some("gemini-4-carbon"));
    assert_eq!(one.effort.as_deref(), Some("high"));
    assert_eq!(one.outcome, Some(End::Ok));
    assert!(one.file_name().starts_with("agy-remote-d-"));
}

#[test]
fn a_remote_run_that_failed_is_failed_and_one_that_may_still_run_is_stopped() {
    let outcome = json!({"tool": "agy", "ok": false, "error": "boom"});
    let (code, failed) = wired("m1", Some("parent"), done(1, &outcome));
    assert_eq!(code, 1);
    assert_eq!(failed[0].outcome, Some(End::Failed));

    let running = Ok(json!({"job": "j", "state": "running"}));
    let (_, unknown) = wired("m1", Some("parent"), running);
    assert_eq!(unknown[0].outcome, Some(End::Stopped));

    let broken = Err(ClientError::Timeout);
    let (_, lost) = wired("m1", Some("parent"), broken);
    assert_eq!(lost[0].outcome, Some(End::Stopped));
}

#[test]
fn nothing_is_recorded_without_a_parent_session_or_for_a_node_that_is_not_there() {
    let outcome = json!({"tool": "agy", "ok": true});
    let (code, none) = wired("m1", None, done(0, &outcome));
    assert_eq!(code, 0);
    assert!(none.is_empty());

    let (code, typo) = wired("nosuch", Some("parent"), done(0, &outcome));
    assert_ne!(code, 0);
    assert!(typo.is_empty());
}
